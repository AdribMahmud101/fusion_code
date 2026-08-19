//! Per-daemon pool of language-server child processes.
//!
//! Mirrors the MCP shared pool (`crates/mcp/pool.rs`): one server process per
//! (server key, workspace root), shared across sessions via cheap `Arc`-cloned
//! [`LspHandle`]s, with a leader/follower guard so concurrent first use spawns
//! exactly one child. Adds an idle sweep so an unused language server is shut
//! down after `config().lsp.idle_unload_secs` — this is what keeps the
//! "external-process RAM" promise honest even on long-lived daemons.

use super::client::{LspClient, LspHandle};
use crate::config::LspServerEntry;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Notify, RwLock};

/// Identifies a pooled server instance: the config key plus the workspace root
/// it was spawned against (rust-analyzer etc. index the whole project).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LspPoolKey {
    pub server_key: String,
    pub root: PathBuf,
}

impl Hash for LspPoolKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.server_key.hash(state);
        self.root.hash(state);
    }
}

impl LspPoolKey {
    pub fn new(server_key: impl Into<String>, root: PathBuf) -> Self {
        Self {
            server_key: server_key.into(),
            root,
        }
    }
}

#[derive(Clone)]
struct FailedConnectRecord {
    message: String,
}

enum ConnectAttempt {
    Connected,
    Leader(Arc<Notify>),
    Wait(Arc<Notify>),
}

/// The per-daemon LSP server pool. Owns all child processes; hands out
/// [`LspHandle`] clones. Exactly one exists per daemon (see the accessor in
/// `crates/fusion-code-app-core/src/tool/lsp.rs`).
pub struct LspPool {
    clients: Mutex<HashMap<LspPoolKey, LspClient>>,
    last_used: Mutex<HashMap<LspPoolKey, Instant>>,
    connecting: Mutex<HashMap<LspPoolKey, Arc<Notify>>>,
    last_errors: RwLock<HashMap<LspPoolKey, FailedConnectRecord>>,
    idle_unload: Duration,
    sweeper_started: AtomicBool,
}

impl LspPool {
    pub fn new(idle_unload: Duration) -> Self {
        Self {
            clients: Mutex::new(HashMap::new()),
            last_used: Mutex::new(HashMap::new()),
            connecting: Mutex::new(HashMap::new()),
            last_errors: RwLock::new(HashMap::new()),
            idle_unload,
            sweeper_started: AtomicBool::new(false),
        }
    }

    /// Get (or lazily spawn) the handle for a server, waiting out any in-flight
    /// connect for the same key.
    pub async fn handle_for(
        &self,
        key: &LspPoolKey,
        entry: &LspServerEntry,
    ) -> Result<LspHandle> {
        match self.begin_connect(key).await {
            ConnectAttempt::Connected => {}
            ConnectAttempt::Leader(notify) => {
                let result = LspClient::connect(
                    key.server_key.clone(),
                    &entry.command,
                    &entry.args,
                    Some(&key.root),
                )
                .await;
                self.finish_connect(key, notify, result).await;
            }
            ConnectAttempt::Wait(notify) => {
                notify.notified().await;
                if self.get_handle(key).await.is_none() {
                    let error = self.last_error(key).await;
                    anyhow::bail!("LSP server '{}' failed to connect: {}", key.server_key, error);
                }
            }
        }

        self.touch(key).await;
        match self.get_handle(key).await {
            Some(handle) => Ok(handle),
            None => {
                let error = self.last_error(key).await;
                anyhow::bail!("LSP server '{}' is not connected: {}", key.server_key, error)
            }
        }
    }

    /// Best-effort graceful shutdown of a single server.
    pub async fn shutdown(&self, key: &LspPoolKey) {
        {
            let mut clients = self.clients.lock().await;
            if let Some(mut client) = clients.remove(key) {
                client.shutdown().await;
            }
        }
        {
            let mut last_used = self.last_used.lock().await;
            last_used.remove(key);
        }
        {
            let mut errors = self.last_errors.write().await;
            errors.remove(key);
        }
    }

    /// Shut down every pooled server (daemon shutdown).
    pub async fn shutdown_all(&self) {
        {
            let mut clients = self.clients.lock().await;
            for (_, mut client) in clients.drain() {
                client.shutdown().await;
            }
        }
        {
            let mut last_used = self.last_used.lock().await;
            last_used.clear();
        }
        {
            let mut errors = self.last_errors.write().await;
            errors.clear();
        }
    }

    /// Keys of currently connected servers (for diagnostics).
    pub async fn connected_servers(&self) -> HashSet<String> {
        let clients = self.clients.lock().await;
        clients.keys().map(|k| k.server_key.clone()).collect()
    }

    async fn get_handle(&self, key: &LspPoolKey) -> Option<LspHandle> {
        let clients = self.clients.lock().await;
        clients.get(key).map(|c| c.handle())
    }

    async fn touch(&self, key: &LspPoolKey) {
        let mut last_used = self.last_used.lock().await;
        last_used.insert(key.clone(), Instant::now());
    }

    async fn last_error(&self, key: &LspPoolKey) -> String {
        self.last_errors
            .read()
            .await
            .get(key)
            .map(|record| record.message.clone())
            .unwrap_or_else(|| "unknown error".to_string())
    }

    async fn begin_connect(&self, key: &LspPoolKey) -> ConnectAttempt {
        let mut connecting = self.connecting.lock().await;
        if let Some(notify) = connecting.get(key) {
            return ConnectAttempt::Wait(Arc::clone(notify));
        }
        if self.clients.lock().await.contains_key(key) {
            return ConnectAttempt::Connected;
        }
        let notify = Arc::new(Notify::new());
        connecting.insert(key.clone(), Arc::clone(&notify));
        ConnectAttempt::Leader(notify)
    }

    async fn finish_connect(
        &self,
        key: &LspPoolKey,
        notify: Arc<Notify>,
        result: Result<LspClient>,
    ) {
        match result {
            Ok(client) => {
                self.clients.lock().await.insert(key.clone(), client);
                self.touch(key).await;
            }
            Err(err) => {
                let message = err.to_string();
                self.last_errors.write().await.insert(
                    key.clone(),
                    FailedConnectRecord {
                        message: message.clone(),
                    },
                );
                crate::logging::warn(&format!(
                    "LSP: failed to connect '{}': {message}",
                    key.server_key
                ));
            }
        }
        {
            let mut connecting = self.connecting.lock().await;
            connecting.remove(key);
        }
        notify.notify_waiters();
    }

    /// Start the periodic idle-unload sweeper. Must be called exactly once by
    /// the daemon-level accessor, which owns the pool behind an `Arc`.
    pub fn start_idle_sweeper(self: &Arc<Self>) {
        if self.sweeper_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let pool = Arc::clone(self);
        tokio::spawn(async move {
            pool.idle_sweeper().await;
        });
    }

    /// Periodically shut down servers that have been idle past the threshold.
    /// Runs until the daemon exits (the pool lives for the daemon's lifetime).
    async fn idle_sweeper(&self) {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            interval.tick().await;
            let keys: Vec<LspPoolKey> = {
                let last_used = self.last_used.lock().await;
                last_used.keys().cloned().collect()
            };
            for key in keys {
                let idle = self
                    .last_used
                    .lock()
                    .await
                    .get(&key)
                    .copied()
                    .map(|at| at.elapsed())
                    .unwrap_or(Duration::ZERO);
                if idle >= self.idle_unload {
                    crate::logging::info(&format!(
                        "LSP: unloading idle server '{}' after {}s idle",
                        key.server_key,
                        idle.as_secs()
                    ));
                    self.shutdown(&key).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_key_distinguishes_roots() {
        let a = LspPoolKey::new("rust", PathBuf::from("/x"));
        let b = LspPoolKey::new("rust", PathBuf::from("/y"));
        let c = LspPoolKey::new("go", PathBuf::from("/x"));
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a, LspPoolKey::new("rust", PathBuf::from("/x")));
    }

    #[tokio::test]
    async fn empty_pool_reports_no_servers() {
        let pool = LspPool::new(Duration::ZERO);
        assert!(pool.connected_servers().await.is_empty());
    }

    #[tokio::test]
    async fn failed_connect_surfaces_the_reason() {
        let pool = LspPool::new(Duration::ZERO);
        let key = LspPoolKey::new(".xyz", PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        let entry = LspServerEntry {
            command: "definitely-not-a-real-lsp-binary-xyz".to_string(),
            args: Vec::new(),
        };
        let err = match pool.handle_for(&key, &entry).await {
            Err(err) => err,
            Ok(_) => panic!("spawn of a nonexistent binary must fail"),
        };
        assert!(
            err.to_string().contains("failed to spawn"),
            "the connect failure reason must surface: {err}"
        );
        // A second attempt reports the recorded error, not a generic message.
        let err = match pool.handle_for(&key, &entry).await {
            Err(err) => err,
            Ok(_) => panic!("repeat attempt must still fail"),
        };
        assert!(
            err.to_string().contains("failed to spawn"),
            "the recorded failure reason must surface on retry: {err}"
        );
    }
}