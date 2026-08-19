//! LSP (Language Server Protocol) client for the optional `lsp` code-intelligence
//! tool.
//!
//! Design constraints (jcode is a single ~27 MB binary with local-first
//! intelligence):
//!
//! - **Zero new external dependencies.** JSON-RPC types mirror `crates/mcp`
//!   (`protocol.rs`); the Content-Length framing (`framing.rs`) is hand-rolled
//!   and deliberately not shared with MCP, which uses newline-delimited framing.
//! - **External-process RAM.** Language servers (rust-analyzer, gopls, ...) run
//!   as child processes; their memory never lands in the jcode heap.
//! - **Disabled by default.** Nothing is spawned until `[lsp] enabled = true`
//!   (or `JCODE_LSP_ENABLED=1`) and a server is configured for the file type.
//! - **Lazy + shared.** Servers are pooled per daemon, spawned on first use and
//!   shut down after `idle_unload_secs` of inactivity.

pub mod client;
pub mod framing;
pub mod pool;
pub mod protocol;