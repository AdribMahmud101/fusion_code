//! LSP client: owns a language-server child process and provides a shareable
//! [`LspHandle`] for requests and notifications.
//!
//! Mirrors the proven MCP client shape (`crates/mcp/client.rs`): one client
//! per server process, many `Arc`-cloned handles across sessions, request/response
//! correlation by numeric id, kill-on-drop. The transport differs (Content-Length
//! framing, `framing.rs`) and the handshake differs (`initialize` / `initialized`).

use super::framing::FramedReader;
use super::protocol::*;
use crate::config::config;
use crate::mcp::protocol::{JsonRpcNotification, JsonRpcRequest, JsonRpcResponse};
use crate::{logging, mcp::client::scrubbed_inherited_env};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, mpsc, oneshot};

/// Shareable handle to a running language server.
#[derive(Clone)]
pub struct LspHandle {
    name: String,
    request_id: Arc<AtomicU64>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<JsonRpcResponse>>>>,
    writer_tx: mpsc::Sender<Vec<u8>>,
    /// Open documents: uri -> (client-side version, last text we told the server).
    docs: Arc<Mutex<HashMap<String, OpenDoc>>>,
    timeout: Duration,
    /// How the server measures character offsets (from its `initialize` reply).
    position_encoding: PositionEncoding,
}

/// Client-side bookkeeping for one open document.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenDoc {
    version: i32,
    text: String,
}

impl LspHandle {
    /// Send a JSON-RPC request and wait for the server's response (or a
    /// JSON-RPC error / timeout).
    pub async fn request(&self, method: &str, params: Option<Value>) -> Result<Value> {
        let id = self.request_id.fetch_add(1, Ordering::SeqCst);
        let request = JsonRpcRequest::new(id, method, params.clone());

        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().await;
            pending.insert(id, tx);
        }

        let msg = serde_json::to_vec(&request)?;
        self.writer_tx
            .send(msg)
            .await
            .context("failed to send request to LSP server")?;

        let response = tokio::time::timeout(self.timeout, rx)
            .await
            .context(format!("LSP request '{method}' timed out after {}ms", self.timeout.as_millis()))?
            .context("LSP server closed the connection")?;

        if let Some(err) = &response.error {
            // ContentModified (-32801): the server detected its document
            // snapshot is stale (commonly a fresh didOpen racing its own file
            // watcher). VS Code retries these; so do we, once.
            if err.code == -32_801 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let method = method.to_string();
                let retry = async move { self.request(&method, params.clone()).await };
                return Box::pin(retry).await;
            }
            anyhow::bail!("LSP error {}: {}", err.code, err.message);
        }
        // A `null` result is a legitimate LSP answer (e.g. "no definition
        // here") — surface it as `Value::Null` rather than an error so the
        // tool formats it gracefully.
        Ok(response.result.unwrap_or(Value::Null))
    }

    /// Send a notification (no response expected).
    pub async fn notify(&self, method: &str, params: Option<Value>) -> Result<()> {
        let notification = JsonRpcNotification::new(method, params);
        let msg = serde_json::to_vec(&notification)?;
        self.writer_tx
            .send(msg)
            .await
            .context("failed to send notification to LSP server")
    }

    /// Ensure a document is open in the server (required before any
    /// `textDocument/*` request). Sends `textDocument/didOpen` at most once per
    /// uri; the file text is read by the caller.
    pub async fn open_file(&self, uri: &str, language_id: &str, text: &str) -> Result<()> {
        let open = self.docs.lock().await;
        if open.contains_key(uri) {
            return Ok(());
        }
        let params = DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.to_string(),
                language_id: language_id.to_string(),
                version: 1,
                text: text.to_string(),
            },
        };
        drop(open); // don't hold the lock across the await
        self.notify("textDocument/didOpen", Some(serde_json::to_value(params)?))
            .await?;
        self.docs.lock().await.insert(
            uri.to_string(),
            OpenDoc {
                version: 1,
                text: text.to_string(),
            },
        );
        Ok(())
    }

    /// Open a document if needed and keep the server's snapshot in sync with
    /// the file on disk: when the text changed since the last open/sync, a
    /// full-document `textDocument/didChange` with a bumped version is sent.
    /// Long-lived daemons must call this (not `open_file`) so analysis after
    /// user edits stays correct instead of answering from a stale snapshot.
    pub async fn sync_file(&self, uri: &str, language_id: &str, text: &str) -> Result<()> {
        let open = self.docs.lock().await;
        let Some(doc) = open.get(uri) else {
            drop(open);
            return self.open_file(uri, language_id, text).await;
        };
        if doc.text == text {
            return Ok(());
        }
        let next_version = doc.version + 1;
        let params = DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.to_string(),
                version: next_version,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                text: text.to_string(),
            }],
        };
        drop(open);
        self.notify("textDocument/didChange", Some(serde_json::to_value(params)?))
            .await?;
        self.docs.lock().await.insert(
            uri.to_string(),
            OpenDoc {
                version: next_version,
                text: text.to_string(),
            },
        );
        Ok(())
    }

    /// Track that a document is no longer open (and tell the server).
    pub async fn close_file(&self, uri: &str) -> Result<()> {
        let mut open = self.docs.lock().await;
        if open.remove(uri).is_none() {
            return Ok(());
        }
        drop(open);
        let params = DidCloseTextDocumentParams {
            text_document: TextDocumentIdentifier { uri: uri.to_string() },
        };
        self.notify("textDocument/didClose", Some(serde_json::to_value(params)?))
            .await
    }

    pub fn is_open(&self, uri: &str) -> bool {
        self.docs
            .try_lock()
            .map(|open| open.contains_key(uri))
            .unwrap_or(false)
    }

    /// The position encoding the server reports, used to convert character
    /// offsets between the wire and code points (what the tool counts).
    pub fn position_encoding(&self) -> PositionEncoding {
        self.position_encoding
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }
}

/// Owns the language-server child process. Exactly one per (server, root).
pub struct LspClient {
    handle: LspHandle,
    child: Child,
}

impl LspClient {
    /// Spawn a language server and complete the `initialize` handshake.
    pub async fn connect(
        name: String,
        command: &str,
        args: &[String],
        root: Option<&Path>,
    ) -> Result<Self> {
        let timeout_ms = config().lsp.timeout_ms.max(1_000);
        let timeout = Duration::from_millis(timeout_ms);

        let root = root.filter(|dir| dir.is_dir());
        logging::info(&format!(
            "LSP: connecting to '{name}' ({command} {args:?}) root={root:?}"
        ));

        let env = scrubbed_inherited_env();

        let mut cmd = Command::new(command);
        cmd.args(args).envs(env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(dir) = root {
            cmd.current_dir(dir);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn LSP server '{name}' ({}): is it installed?", command))?;

        let stdin = child.stdin.take().context("no stdin on LSP child")?;
        let stdout = child.stdout.take().context("no stdout on LSP child")?;
        let stderr = child.stderr.take().context("no stderr on LSP child")?;

        // Pipe server stderr to the log so diagnostics are debuggable.
        let server_name = name.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            logging::debug(&format!("LSP [{server_name}] stderr: {trimmed}"));
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<JsonRpcResponse>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (writer_tx, mut writer_rx) = mpsc::channel::<Vec<u8>>(32);

        // Writer task: frames and writes outgoing messages.
        tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(msg) = writer_rx.recv().await {
                if super::framing::write_message(&mut stdin, &msg).await.is_err() {
                    break;
                }
            }
        });

        // Reader task: decodes framed messages and routes them.
        let pending_clone = Arc::clone(&pending);
        let writer_clone = writer_tx.clone();
        let reader_name = name.clone();
        let mut reader = FramedReader::new(BufReader::new(stdout));
        tokio::spawn(async move {
            loop {
                let body = match reader.read_message().await {
                    Ok(Some(body)) => body,
                    Ok(None) => {
                        logging::debug(&format!("LSP [{reader_name}]: stdout EOF"));
                        break;
                    }
                    Err(e) => {
                        logging::warn(&format!("LSP [{reader_name}] read error: {e}"));
                        break;
                    }
                };
                let Ok(value) = serde_json::from_slice::<Value>(&body) else {
                    logging::debug(&format!(
                        "LSP [{reader_name}] non-JSON output: {:?}",
                        &body[..body.len().min(200)]
                    ));
                    continue;
                };
                route_message(&value, &pending_clone, &writer_clone, &reader_name).await;
            }
            // Connection dropped: fail every in-flight request.
            let mut pending = pending_clone.lock().await;
            let failed: Vec<_> = pending.drain().collect();
            for (_, tx) in failed {
                let _ = tx.send(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id: None,
                    result: None,
                    error: Some(crate::mcp::protocol::JsonRpcError {
                        code: -32_600,
                        message: "LSP server connection closed".to_string(),
                        data: None,
                    }),
                });
            }
        });

        let handle = LspHandle {
            name: name.clone(),
            request_id: Arc::new(AtomicU64::new(1)),
            pending,
            writer_tx,
            docs: Arc::new(Mutex::new(HashMap::new())),
            timeout,
            position_encoding: PositionEncoding::Utf16,
        };

        let mut client = Self { handle, child };

        // Handshake: initialize -> initialized. We advertise UTF-8 position
        // encoding (we count characters as code points); the server picks the
        // encoding from its reply, defaulting to UTF-16 per the protocol.
        let capabilities = serde_json::json!({
            "general": {
                "positionEncodings": ["utf-8"]
            },
            "textDocument": {
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                "callHierarchy": { "dynamicRegistration": false }
            }
        });
        let params = InitializeParams {
            process_id: Some(std::process::id() as i32),
            client_info: Some(ClientInfo {
                name: "fusion_code".to_string(),
                version: fusion_code_build_meta::pkg_version().to_string(),
            }),
            capabilities,
            root_uri: root.map(path_to_file_uri),
            workspace_folders: root.map(|r| {
                vec![WorkspaceFolder {
                    uri: path_to_file_uri(r),
                    name: r
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "workspace".to_string()),
                }]
            }),
        };
        let init_result = client
            .handle
            .request("initialize", Some(serde_json::to_value(params)?))
            .await
            .with_context(|| format!("LSP server '{name}' failed to initialize"))?;
        let encoding = serde_json::from_value::<InitializeResult>(init_result.clone())
            .ok()
            .and_then(|init| {
                init.capabilities
                    .get("positionEncoding")
                    .and_then(Value::as_str)
                    .map(|s| PositionEncoding::parse(Some(s)))
            })
            .unwrap_or_default();
        client.handle.position_encoding = encoding;
        logging::info(&format!(
            "LSP: connected to '{name}' (position encoding: {encoding:?})"
        ));
        client
            .handle
            .notify("initialized", None)
            .await
            .with_context(|| format!("LSP server '{name}' failed after initialize"))?;

        logging::info(&format!("LSP: connected to '{name}'"));
        Ok(client)
    }

    /// Get a shareable handle.
    pub fn handle(&self) -> LspHandle {
        self.handle.clone()
    }

    /// Whether the child process is still alive.
    pub fn is_running(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(None) => true,
            Ok(Some(_)) => false,
            Err(_) => false,
        }
    }

    /// Gracefully shut the server down (best effort), then kill the child.
    pub async fn shutdown(&mut self) {
        let _ = self
            .handle
            .request("shutdown", None)
            .await
            .map(|_| ());
        let _ = self.handle.notify("exit", None).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = self.child.kill().await;
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// Route one decoded JSON-RPC message from the server:
///
/// - **Response** (has `id`, has `result`/`error`, no `method`): resolve the
///   matching pending request. Unknown ids are dropped.
/// - **Server request** (has `id` and `method`): fusion_code is a lightweight client;
///   it never registers capabilities, so most requests are acknowledged with a
///   `null` result. `workspace/configuration` gets an empty list, which is what
///   most servers expect.
/// - **Notification** (has `method`, no `id`): logged and ignored.
///
/// Pure and unit-tested: the reader loop only decodes framing, this owns the
/// protocol semantics.
async fn route_message(
    value: &Value,
    pending: &Mutex<HashMap<u64, oneshot::Sender<JsonRpcResponse>>>,
    writer: &mpsc::Sender<Vec<u8>>,
    server_name: &str,
) {
    let id = value.get("id").cloned();
    let method = value.get("method").and_then(Value::as_str).map(String::from);
    let has_result = value.get("result").is_some();
    let has_error = value.get("error").is_some();

    if method.is_some() && id.is_some() {
        // Server-initiated request: answer or acknowledge.
        let result = match method.as_deref() {
            Some("workspace/configuration") => Some(Value::Array(Vec::new())),
            _ => None,
        };
        let response = jsonrpc_response(id, result);
        if let Ok(msg) = serde_json::to_vec(&response) {
            let _ = writer.send(msg).await;
        }
    } else if let Some(id) = id.and_then(|id| id.as_u64()) {
        if (has_result || has_error)
            && let Ok(response) = serde_json::from_value::<JsonRpcResponse>(value.clone())
        {
            let mut pending = pending.lock().await;
            if let Some(tx) = pending.remove(&id) {
                let _ = tx.send(response);
            }
        }
    } else if let Some(method) = method {
        // Notification.
        logging::debug(&format!("LSP [{server_name}] notification: {method}"));
    }
}

fn jsonrpc_response(id: Option<Value>, result: Option<Value>) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("jsonrpc".to_string(), Value::String("2.0".to_string()));
    if let Some(id) = id {
        map.insert("id".to_string(), id);
    }
    if let Some(result) = result {
        map.insert("result".to_string(), result);
    } else {
        map.insert("result".to_string(), Value::Null);
    }
    Value::Object(map)
}

/// Convert an absolute filesystem path to a `file://` URI for the LSP protocol.
pub fn path_to_file_uri(path: &Path) -> String {
    url::Url::from_file_path(path)
        .map(|u| u.to_string())
        .unwrap_or_else(|_| format!("file://{}", path.display()))
}

/// Convert a `file://` URI back to a filesystem path. Returns `None` for any
/// non-file scheme.
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let url = url::Url::parse(uri).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path().ok()
}

/// Convert a code-point-based character column (what the tool counts when it
/// walks `line.chars()`) into the server's wire units. UTF-8/UTF-32 count
/// characters; UTF-16 counts code units (surrogate pairs count double).
pub fn wire_character(encoding: PositionEncoding, line: &str, code_point_col: u32) -> u32 {
    match encoding {
        PositionEncoding::Utf8 | PositionEncoding::Utf32 => code_point_col,
        PositionEncoding::Utf16 => line
            .chars()
            .take(code_point_col as usize)
            .map(char::len_utf16)
            .sum::<usize>() as u32,
    }
}

/// Inverse of [`wire_character`]: convert a server-reported wire offset back
/// into a code-point column for display. Lines where the offset lands inside a
/// surrogate pair clamp to the pair's start.
pub fn char_character(encoding: PositionEncoding, line: &str, wire_col: u32) -> u32 {
    match encoding {
        PositionEncoding::Utf8 | PositionEncoding::Utf32 => wire_col,
        PositionEncoding::Utf16 => {
            let mut units = 0u32;
            let mut chars = 0u32;
            for c in line.chars() {
                let width = c.len_utf16() as u32;
                if units + width > wire_col {
                    // Offset lands inside this character (e.g. the second unit
                    // of a surrogate pair): clamp to the character's start.
                    break;
                }
                units += width;
                chars += 1;
            }
            chars
        }
    }
}

/// The LSP `languageId` for a file extension. Known mappings follow editor
/// conventions; unknown extensions fall back to the extension without its dot.
pub fn language_id_for_extension(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "go" => "go",
        "py" => "python",
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "js" => "javascript",
        "jsx" => "javascriptreact",
        "mts" => "typescript",
        "cts" => "typescript",
        "mjs" => "javascript",
        "cjs" => "javascript",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" | "hh" | "cxx" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "rb" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "vue" => "vue",
        "svelte" => "svelte",
        "html" => "html",
        "css" => "css",
        "scss" => "scss",
        "json" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" => "markdown",
        "sql" => "sql",
        "sh" => "shellscript",
        "bash" => "shellscript",
        "lua" => "lua",
        "zig" => "zig",
        "ex" | "exs" => "elixir",
        "erl" => "erlang",
        "hs" => "haskell",
        "dart" => "dart",
        "graphql" | "gql" => "graphql",
        "xml" => "xml",
        "proto" => "protobuf",
        "r" => "r",
        "tf" => "terraform",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::protocol::JsonRpcError;
    use serde_json::json;

    fn test_writer() -> (mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>) {
        mpsc::channel(16)
    }

    fn test_pending() -> Arc<Mutex<HashMap<u64, oneshot::Sender<JsonRpcResponse>>>> {
        Arc::new(Mutex::new(HashMap::new()))
    }

    /// Register a pending request and capture the response it gets resolved with.
    async fn pending_for(
        pending: &Arc<Mutex<HashMap<u64, oneshot::Sender<JsonRpcResponse>>>>,
        id: u64,
    ) -> oneshot::Receiver<JsonRpcResponse> {
        let (tx, rx) = oneshot::channel();
        pending.lock().await.insert(id, tx);
        rx
    }

    #[tokio::test]
    async fn response_resolves_matching_pending_request() {
        let pending = test_pending();
        let (writer, _rx) = test_writer();
        let rx = pending_for(&pending, 7).await;

        route_message(
            &json!({"jsonrpc":"2.0","id":7,"result":{"name":"x"}}),
            &pending,
            &writer,
            "test",
        )
        .await;

        let response = rx.await.expect("resolved");
        assert_eq!(response.result, Some(json!({"name":"x"})));
        assert!(response.error.is_none());
    }

    #[tokio::test]
    async fn error_response_resolves_pending_with_error() {
        let pending = test_pending();
        let (writer, _rx) = test_writer();
        let rx = pending_for(&pending, 3).await;

        route_message(
            &json!({"jsonrpc":"2.0","id":3,"error":{"code":-32601,"message":"method not found"}}),
            &pending,
            &writer,
            "test",
        )
        .await;

        let response = rx.await.expect("resolved");
        let err = response.error.expect("error present");
        assert_eq!(err.code, -32_601);
        assert_eq!(err.message, "method not found");
        assert!(response.result.is_none());
    }

    #[tokio::test]
    async fn response_without_pending_id_is_dropped() {
        let pending = test_pending();
        let (writer, _rx) = test_writer();
        // No pending entry for id 99.
        route_message(&json!({"jsonrpc":"2.0","id":99,"result":{}}), &pending, &writer, "test").await;
        assert!(pending.lock().await.is_empty());
    }

    #[tokio::test]
    async fn workspace_configuration_request_answered_with_empty_list() {
        let pending = test_pending();
        let (writer, mut rx) = test_writer();
        route_message(
            &json!({"jsonrpc":"2.0","id":"cfg-1","method":"workspace/configuration","params":{"items":[]}}),
            &pending,
            &writer,
            "test",
        )
        .await;

        let msg: Value = serde_json::from_slice(&rx.recv().await.expect("answered")).unwrap();
        assert_eq!(msg["id"], "cfg-1");
        assert_eq!(msg["result"], Value::Array(vec![]));
        // Server requests must never touch the pending map.
        assert!(pending.lock().await.is_empty());
    }

    #[tokio::test]
    async fn generic_server_request_acknowledged_with_null() {
        let pending = test_pending();
        let (writer, mut rx) = test_writer();
        route_message(
            &json!({"jsonrpc":"2.0","id":5,"method":"client/registerCapability","params":{}}),
            &pending,
            &writer,
            "test",
        )
        .await;

        let msg: Value = serde_json::from_slice(&rx.recv().await.expect("answered")).unwrap();
        assert_eq!(msg["id"], 5);
        assert_eq!(msg["result"], Value::Null);
    }

    #[tokio::test]
    async fn notifications_are_ignored() {
        let pending = test_pending();
        let (writer, mut rx) = test_writer();
        route_message(
            &json!({"jsonrpc":"2.0","method":"window/logMessage","params":{"type":1,"message":"hi"}}),
            &pending,
            &writer,
            "test",
        )
        .await;

        // No response written, nothing resolved.
        assert!(pending.lock().await.is_empty());
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn malformed_response_never_panics_or_resolves() {
        let pending = test_pending();
        let (writer, _rx) = test_writer();
        route_message(&json!({"id": 1}), &pending, &writer, "test").await;
        route_message(&json!({"id": "str-id", "result": 1}), &pending, &writer, "test").await;
        route_message(&Value::Null, &pending, &writer, "test").await;
        assert!(pending.lock().await.is_empty());
    }

    #[tokio::test]
    async fn request_times_out_when_server_never_answers() {
        let pending = test_pending();
        let (writer, _rx) = test_writer();
        let handle = LspHandle {
            name: "test".to_string(),
            request_id: Arc::new(AtomicU64::new(1)),
            pending,
            writer_tx: writer,
            docs: Arc::new(Mutex::new(HashMap::new())),
            position_encoding: PositionEncoding::Utf16,
            timeout: Duration::from_millis(50),
        };
        let err = handle.request("textDocument/hover", None).await.unwrap_err();
        assert!(err.to_string().contains("timed out"), "got: {err}");
    }

    #[tokio::test]
    async fn open_file_sends_did_open_exactly_once() {
        let pending = test_pending();
        let (writer, mut rx) = test_writer();
        let handle = LspHandle {
            name: "test".to_string(),
            request_id: Arc::new(AtomicU64::new(1)),
            pending,
            writer_tx: writer,
            docs: Arc::new(Mutex::new(HashMap::new())),
            position_encoding: PositionEncoding::Utf16,
            timeout: Duration::from_secs(5),
        };
        let uri = "file:///tmp/hello.rs";
        handle.open_file(uri, "rust", "fn main() {}").await.unwrap();
        handle.open_file(uri, "rust", "fn main() {}").await.unwrap();

        let msg: Value = serde_json::from_slice(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(msg["method"], "textDocument/didOpen");
        assert_eq!(msg["params"]["textDocument"]["uri"], uri);
        assert_eq!(msg["params"]["textDocument"]["languageId"], "rust");
        assert!(rx.try_recv().is_err(), "didOpen must be sent at most once");
        assert!(handle.is_open(uri));
    }

    #[tokio::test]
    async fn close_file_sends_did_close_and_tracks_state() {
        let pending = test_pending();
        let (writer, mut rx) = test_writer();
        let handle = LspHandle {
            name: "test".to_string(),
            request_id: Arc::new(AtomicU64::new(1)),
            pending,
            writer_tx: writer,
            docs: Arc::new(Mutex::new(HashMap::new())),
            position_encoding: PositionEncoding::Utf16,
            timeout: Duration::from_secs(5),
        };
        let uri = "file:///tmp/hello.rs";
        handle.open_file(uri, "rust", "fn main() {}").await.unwrap();
        let _ = rx.recv().await; // didOpen
        handle.close_file(uri).await.unwrap();
        let msg: Value = serde_json::from_slice(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(msg["method"], "textDocument/didClose");
        assert!(!handle.is_open(uri));
    }

    #[tokio::test]
    async fn null_result_resolves_as_value_null_not_error() {
        let pending = test_pending();
        let (writer, mut rx) = test_writer();
        let handle = LspHandle {
            name: "test".to_string(),
            request_id: Arc::new(AtomicU64::new(1)),
            pending,
            writer_tx: writer,
            docs: Arc::new(Mutex::new(HashMap::new())),
            position_encoding: PositionEncoding::Utf16,
            timeout: Duration::from_secs(5),
        };
        let request = {
            let handle = handle.clone();
            tokio::spawn(async move { handle.request("textDocument/definition", None).await })
        };
        // Capture the outbound request and answer it with an explicit null result.
        let outbound: Value = serde_json::from_slice(&rx.recv().await.unwrap()).unwrap();
        let id = outbound["id"].as_u64().unwrap();
        route_message(
            &json!({"jsonrpc":"2.0","id":id,"result":null}),
            &handle.pending,
            &handle.writer_tx,
            "test",
        )
        .await;
        let result = request.await.unwrap().unwrap();
        assert_eq!(result, Value::Null, "null results must not error");
    }

    #[tokio::test]
    async fn sync_file_sends_did_change_only_when_text_changed() {
        let pending = test_pending();
        let (writer, mut rx) = test_writer();
        let handle = LspHandle {
            name: "test".to_string(),
            request_id: Arc::new(AtomicU64::new(1)),
            pending,
            writer_tx: writer,
            docs: Arc::new(Mutex::new(HashMap::new())),
            position_encoding: PositionEncoding::Utf16,
            timeout: Duration::from_secs(5),
        };
        let uri = "file:///tmp/hello.rs";
        let v1 = "fn main() {}";
        handle.sync_file(uri, "rust", v1).await.unwrap();
        let msg: Value = serde_json::from_slice(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(msg["method"], "textDocument/didOpen");
        assert_eq!(msg["params"]["textDocument"]["version"], 1);

        // Same text: no didChange, still open.
        handle.sync_file(uri, "rust", v1).await.unwrap();
        assert!(rx.try_recv().is_err(), "unchanged text must not send didChange");

        // Changed text: full-text didChange with a bumped version.
        let v2 = "fn main() { println!(\"hi\"); }";
        handle.sync_file(uri, "rust", v2).await.unwrap();
        let msg: Value = serde_json::from_slice(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(msg["method"], "textDocument/didChange");
        assert_eq!(msg["params"]["textDocument"]["version"], 2);
        assert!(msg["params"]["contentChanges"][0]["range"].is_null());
        assert_eq!(msg["params"]["contentChanges"][0]["text"], v2);

        // And the next change bumps again.
        let v3 = "fn main() {} // edited";
        handle.sync_file(uri, "rust", v3).await.unwrap();
        let msg: Value = serde_json::from_slice(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(msg["method"], "textDocument/didChange");
        assert_eq!(msg["params"]["textDocument"]["version"], 3);
    }

    #[test]
    fn utf16_wire_character_conversion_handles_cjk() {
        let line = "const NAME = \"日本語\"; // héllo 👋";
        let cps: Vec<char> = line.chars().collect();
        let col_cp = cps.iter().position(|&c| c == '👋').unwrap() as u32;

        // The emoji's own offset is unchanged (units before it are all 1-wide);
        // the character AFTER it jumps by one UTF-16 unit.
        assert_eq!(wire_character(PositionEncoding::Utf16, line, col_cp), col_cp);
        assert_eq!(wire_character(PositionEncoding::Utf16, line, col_cp + 1), col_cp + 2);

        // Round-trip back to the code-point column.
        assert_eq!(char_character(PositionEncoding::Utf16, line, col_cp), col_cp);
        assert_eq!(char_character(PositionEncoding::Utf16, line, col_cp + 1), col_cp);
        assert_eq!(char_character(PositionEncoding::Utf16, line, col_cp + 2), col_cp + 1);
    }

    #[test]
    fn utf8_encoding_is_identity() {
        let line = "日本語 text";
        for col in 0..line.chars().count() as u32 {
            assert_eq!(wire_character(PositionEncoding::Utf8, line, col), col);
            assert_eq!(char_character(PositionEncoding::Utf8, line, col), col);
        }
        assert_eq!(wire_character(PositionEncoding::Utf32, line, 3), 3);
    }

    #[test]
    fn position_encoding_parse_defaults_to_utf16() {
        assert_eq!(PositionEncoding::parse(Some("utf-8")), PositionEncoding::Utf8);
        assert_eq!(PositionEncoding::parse(Some("utf-16")), PositionEncoding::Utf16);
        assert_eq!(PositionEncoding::parse(Some("utf-32")), PositionEncoding::Utf32);
        assert_eq!(PositionEncoding::parse(None), PositionEncoding::Utf16);
        assert_eq!(PositionEncoding::parse(Some("mystery")), PositionEncoding::Utf16);
    }

    #[test]
    fn uri_path_round_trip() {
        let path = Path::new("/tmp/a dir/with spaces/file.rs");
        let uri = path_to_file_uri(path);
        assert!(uri.starts_with("file://"), "got {uri}");
        assert_eq!(file_uri_to_path(&uri), Some(path.to_path_buf()));
        assert_eq!(file_uri_to_path("https://example.com/x"), None);
        assert_eq!(file_uri_to_path("not a uri"), None);
    }

    #[test]
    fn language_id_mappings() {
        assert_eq!(language_id_for_extension("rs"), Some("rust"));
        assert_eq!(language_id_for_extension("tsx"), Some("typescriptreact"));
        assert_eq!(language_id_for_extension("py"), Some("python"));
        assert_eq!(language_id_for_extension("wat"), None);
    }

    #[test]
    fn jsonrpc_response_keeps_server_id() {
        let response = jsonrpc_response(Some(json!("abc")), Some(json!([1, 2])));
        assert_eq!(response["id"], "abc");
        assert_eq!(response["result"], json!([1, 2]));
        assert_eq!(response["jsonrpc"], "2.0");
    }

    /// A convenience assertion helper re-exported for pool tests.
    pub(crate) fn assert_error_code(err: &JsonRpcError, code: i64) {
        assert_eq!(err.code, code);
    }
}