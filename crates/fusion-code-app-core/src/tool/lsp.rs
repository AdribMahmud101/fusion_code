//! LSP code-intelligence tool.
//!
//! Gives the agent type-aware navigation by talking to standard language
//! servers (rust-analyzer, gopls, typescript-language-server, ...) over the
//! Language Server Protocol. Mirrors the design proven by Claude Code's LSP
//! tool: one tool with a small set of operations, 1-based user coordinates
//! converted to LSP's 0-based positions, `didOpen` before requests, a file
//! size cap, and graceful "no server for this file type" errors.
//!
//! The tool is **disabled by default**: nothing is spawned and the tool is not
//! registered until `[lsp] enabled = true` (or `FUSION_CODE_LSP_ENABLED=1`) in
//! `~/.fusion_code/config.toml`. Language servers run as external child processes
//! (pooled per daemon, idle-unloaded), so their memory never lands in the
//! fusion_code process.

use super::{Tool, ToolContext, ToolOutput};
use crate::config::config;
use anyhow::{Context, Result};
use async_trait::async_trait;
use fusion_code_base::lsp::client::{
    char_character, file_uri_to_path, language_id_for_extension, path_to_file_uri, wire_character,
};
use fusion_code_base::lsp::pool::{LspPool, LspPoolKey};
use fusion_code_base::lsp::protocol::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;

/// Maximum number of result lines a single call may produce. Keeps output
/// digestible for the model context (Claude Code uses a similar cap).
const MAX_RESULTS: usize = 200;
/// Maximum characters of source text appended to a location line.
const MAX_LINE_TEXT_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LspOperation {
    GoToDefinition,
    FindReferences,
    Hover,
    DocumentSymbol,
    WorkspaceSymbol,
    GoToImplementation,
    PrepareCallHierarchy,
    IncomingCalls,
    OutgoingCalls,
    Diagnostics,
}

#[derive(Debug, Deserialize)]
struct LspInput {
    operation: LspOperation,
    #[serde(default)]
    file_path: Option<String>,
    /// 1-based line (converted to LSP's 0-based positions on the wire).
    #[serde(default)]
    line: Option<u32>,
    /// 1-based character column (converted to LSP's 0-based positions).
    #[serde(default)]
    character: Option<u32>,
    /// Query for `workspace_symbol`.
    #[serde(default)]
    query: Option<String>,
}

pub struct LspTool;

impl Default for LspTool {
    fn default() -> Self {
        Self
    }
}

impl LspTool {
    pub fn new() -> Self {
        Self
    }
}

fn pool_storage() -> &'static OnceLock<Arc<LspPool>> {
    static POOL: OnceLock<Arc<LspPool>> = OnceLock::new();
    &POOL
}

/// The per-daemon LSP server pool. Created lazily on the first tool call so a
/// daemon that never uses LSP pays zero setup cost.
pub fn shared_lsp_pool() -> Arc<LspPool> {
    let pool = pool_storage().get_or_init(|| {
        let idle = config().lsp.idle_unload_secs;
        Arc::new(LspPool::new(Duration::from_secs(idle.max(1))))
    });
    pool.start_idle_sweeper();
    pool.clone()
}

/// Shut down every pooled language server. Called on daemon shutdown so child
/// processes are never orphaned; no-op when the pool was never created.
pub async fn shutdown_shared_lsp_pool() {
    if let Some(pool) = pool_storage().get().cloned() {
        pool.shutdown_all().await;
    }
}

#[async_trait]
impl Tool for LspTool {
    fn name(&self) -> &str {
        "lsp"
    }

    fn description(&self) -> &str {
        "Type-aware code navigation via language servers: definitions, references, hover, \
         symbols, diagnostics, call hierarchy."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "intent": super::intent_schema_property(),
                "operation": {
                    "type": "string",
                    "enum": [
                        "go_to_definition",
                        "find_references",
                        "hover",
                        "document_symbol",
                        "workspace_symbol",
                        "go_to_implementation",
                        "prepare_call_hierarchy",
                        "incoming_calls",
                        "outgoing_calls",
                        "diagnostics"
                    ],
                    "description": "The code-intelligence operation to perform."
                },
                "file_path": {
                    "type": "string",
                    "description": "Path to the file containing the symbol, relative to the workspace."
                },
                "line": {
                    "type": "integer",
                    "description": "1-based line of the symbol. Converted to LSP's 0-based position."
                },
                "character": {
                    "type": "integer",
                    "description": "1-based character column of the symbol. Converted to LSP's 0-based position."
                },
                "query": {
                    "type": "string",
                    "description": "Symbol name query for workspace_symbol (e.g. \"parse_config\")."
                }
            }
        })
    }

    async fn execute(&self, input: Value, ctx: ToolContext) -> Result<ToolOutput> {
        let params: LspInput = serde_json::from_value(input)?;

        if !config().lsp.enabled {
            return Ok(ToolOutput::new(
                "The lsp tool is disabled. Set `[lsp] enabled = true` (or FUSION_CODE_LSP_ENABLED=1) \
                 in ~/.fusion_code/config.toml and configure servers, e.g.\n\
                 [lsp]\n\
                 enabled = true\n\
                 [lsp.servers]\n\
                 \".rs\" = { command = \"rust-analyzer\" }",
            )
            .with_title("lsp"));
        }

        execute_lsp(params, ctx).await
    }
}

/// Everything past the enabled gate: input validation, server resolution,
/// request execution, and formatting. Split from `execute` so the validation
/// and formatting paths are unit-testable without flipping the global config.
async fn execute_lsp(params: LspInput, ctx: ToolContext) -> Result<ToolOutput> {
        // workspace_symbol works without coordinates or an open file.
        let needs_position = !matches!(
            params.operation,
            LspOperation::WorkspaceSymbol | LspOperation::Diagnostics
        );
        let file_path = params
            .file_path
            .as_deref()
            .context("file_path is required for this operation")?;

        let path = ctx.resolve_path(Path::new(file_path));
        let metadata = std::fs::metadata(&path)
            .with_context(|| format!("cannot access {}", path.display()))?;
        if !metadata.is_file() {
            anyhow::bail!("not a file: {}", path.display());
        }
        let max_kb = config().lsp.max_file_size_kb;
        if metadata.len() > max_kb * 1024 {
            return Ok(ToolOutput::new(format!(
                "File too large for LSP analysis ({} KB exceeds the {} KB limit); \
                 use grep/agentgrep instead",
                metadata.len() / 1024,
                max_kb
            ))
            .with_title("lsp"));
        }

        let (line, character) = if needs_position {
            (
                to_zero_based(params.line, "line")?,
                to_zero_based(params.character, "character")?,
            )
        } else {
            (0, 0)
        };

        let Some(working_dir) = &ctx.working_dir else {
            anyhow::bail!("lsp requires a session working directory");
        };

        // Resolve the language server for this file type.
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let entry = config().lsp.servers.get(&format!(".{ext}")).cloned();
        let Some(entry) = entry else {
            return Ok(ToolOutput::new(no_server_message(&ext)).with_title("lsp"));
        };

        let pool = shared_lsp_pool();
        let key = LspPoolKey::new(format!(".{ext}"), working_dir.clone());
        let handle = match pool.handle_for(&key, &entry).await {
            Ok(handle) => handle,
            Err(err) => {
                return Ok(ToolOutput::new(format!(
                    "LSP server for .{ext} is unavailable: {err}\n\
                     Falling back to grep/agentgrep for navigation.",
                ))
                .with_title("lsp"));
            }
        };

        let uri = path_to_file_uri(&path);
        let text = std::fs::read_to_string(&path).context("failed to read file for didOpen")?;
        let language_id = language_id_for_extension(&ext).unwrap_or(&ext);
        handle.sync_file(&uri, language_id, &text).await?;

        let position = Position {
            line,
            character: wire_character(handle.position_encoding(), text_line(&text, line), character),
        };
        let result = run_operation(&handle, params.operation, &path, &uri, &position, params.query.as_deref())
            .await?;

        let output = format_result(
            params.operation,
            &result,
            working_dir,
            &uri,
            &position,
            handle.position_encoding(),
        );

        Ok(ToolOutput::new(output).with_title("lsp"))
    }

/// The text of a 0-based line in a document (empty when out of range).
fn text_line(text: &str, line: u32) -> &str {
    text.lines().nth(line as usize).unwrap_or("")
}

/// Convert a user-supplied 1-based coordinate to LSP's 0-based wire format.
fn to_zero_based(value: Option<u32>, what: &str) -> Result<u32> {
    value
        .context(format!("{what} is required for this operation"))?
        .checked_sub(1)
        .context(format!("{what} must be >= 1"))
}

/// User-facing message when no language server is configured for a file type.
fn no_server_message(ext: &str) -> String {
    let configured: Vec<String> = config().lsp.servers.keys().cloned().collect();
    format!(
        "No LSP server configured for file type .{ext}. Configured servers: {}.\n\
         Add a server under [lsp.servers], e.g. [lsp.servers] \".{ext}\" = {{ command = \"<server-binary>\" }}.",
        if configured.is_empty() {
            "(none)".to_string()
        } else {
            configured.join(", ")
        }
    )
}

async fn run_operation(
    handle: &fusion_code_base::lsp::client::LspHandle,
    operation: LspOperation,
    _path: &Path,
    uri: &str,
    position: &Position,
    query: Option<&str>,
) -> Result<Value> {
    let doc = TextDocumentIdentifier { uri: uri.to_string() };
    match operation {
        LspOperation::GoToDefinition => {
            handle
                .request(
                    "textDocument/definition",
                    Some(serde_json::to_value(TextDocumentPositionParams {
                        text_document: doc,
                        position: *position,
                    })?),
                )
                .await
        }
        LspOperation::FindReferences => {
            handle
                .request(
                    "textDocument/references",
                    Some(serde_json::to_value(ReferenceParams {
                        text_document: doc,
                        position: *position,
                        context: ReferenceContext {
                            include_declaration: true,
                        },
                    })?),
                )
                .await
        }
        LspOperation::Hover => {
            handle
                .request(
                    "textDocument/hover",
                    Some(serde_json::to_value(TextDocumentPositionParams {
                        text_document: doc,
                        position: *position,
                    })?),
                )
                .await
        }
        LspOperation::DocumentSymbol => {
            handle
                .request(
                    "textDocument/documentSymbol",
                    Some(serde_json::to_value(doc)?),
                )
                .await
        }
        LspOperation::WorkspaceSymbol => {
            handle
                .request(
                    "workspace/symbol",
                    Some(serde_json::to_value(WorkspaceSymbolParams {
                        query: query.unwrap_or_default().to_string(),
                    })?),
                )
                .await
        }
        LspOperation::Diagnostics => {
            handle
                .request(
                    "textDocument/diagnostic",
                    Some(serde_json::to_value(DocumentDiagnosticParams {
                        text_document: doc,
                        previous_result_id: None,
                    })?),
                )
                .await
        }
        LspOperation::GoToImplementation => {
            handle
                .request(
                    "textDocument/implementation",
                    Some(serde_json::to_value(TextDocumentPositionParams {
                        text_document: doc,
                        position: *position,
                    })?),
                )
                .await
        }
        LspOperation::PrepareCallHierarchy => {
            handle
                .request(
                    "textDocument/prepareCallHierarchy",
                    Some(serde_json::to_value(CallHierarchyPrepareParams {
                        text_document: doc,
                        position: *position,
                    })?),
                )
                .await
        }
        LspOperation::IncomingCalls | LspOperation::OutgoingCalls => {
            // Two-step: prepare, then ask for the calls of the first item.
            let prepared = handle
                .request(
                    "textDocument/prepareCallHierarchy",
                    Some(serde_json::to_value(CallHierarchyPrepareParams {
                        text_document: doc,
                        position: *position,
                    })?),
                )
                .await?;
            let items: Vec<CallHierarchyItem> = serde_json::from_value(prepared).unwrap_or_default();
            let Some(item) = items.into_iter().next() else {
                return Ok(Value::Null);
            };
            let method = match operation {
                LspOperation::IncomingCalls => "callHierarchy/incomingCalls",
                _ => "callHierarchy/outgoingCalls",
            };
            handle
                .request(
                    method,
                    Some(serde_json::to_value(CallHierarchyParams { item })?),
                )
                .await
        }
    }
}

// === Result formatting =====================================================

fn format_result(
    operation: LspOperation,
    result: &Value,
    working_dir: &Path,
    origin_uri: &str,
    origin: &Position,
    encoding: fusion_code_base::lsp::protocol::PositionEncoding,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut file_count = std::collections::HashSet::new();
    let mut pushed = 0usize;

    macro_rules! push {
        ($line:expr) => {
            if pushed < MAX_RESULTS {
                lines.push($line);
                pushed += 1;
            }
        };
    }

    match operation {
        LspOperation::GoToDefinition
        | LspOperation::GoToImplementation
        | LspOperation::FindReferences => {
            for location in parse_locations(result) {
                file_count.insert(location.uri.clone());
                push!(format_location_line(&location, working_dir));
            }
            let count = file_count.len();
            let prefix = match operation {
                LspOperation::GoToDefinition => "definition",
                LspOperation::GoToImplementation => "implementation",
                _ => "reference",
            };
            let mut header = format!(
                "{pushed} {prefix}{} in {count} file{}",
                if pushed == 1 { "" } else { "s" },
                if count == 1 { "" } else { "s" }
            );
            if pushed == 0 {
                header = format!("No {prefix} found at {}:{}", origin.line + 1, origin.character + 1);
            } else if pushed >= MAX_RESULTS {
                header.push_str(" (truncated)");
            }
            lines.insert(0, header);
        }
        LspOperation::Hover => {
            lines.push(format!(
                "{}:{}",
                relative_or_absolute(origin_uri, working_dir),
                origin.line + 1
            ));
            lines.push(hover_text(result));
        }
        LspOperation::DocumentSymbol => {
            if let Ok(symbols) = serde_json::from_value::<Vec<DocumentSymbolOrInfo>>(result.clone()) {
                for symbol in symbols {
                    push_symbol(&symbol, working_dir, 0, &mut lines, &mut pushed);
                }
                if pushed == 0 {
                    lines.push("No symbols found in this document".to_string());
                } else if pushed >= MAX_RESULTS {
                    lines.push(format!("... {pushed} symbols (truncated)"));
                }
            } else {
                lines.push("Server returned no symbols".to_string());
            }
        }
        LspOperation::WorkspaceSymbol => {
            if let Ok(symbols) = serde_json::from_value::<Vec<SymbolInformation>>(result.clone()) {
                for symbol in symbols.iter().take(MAX_RESULTS) {
                    push!(format!(
                        "{} ({}) at {}",
                        symbol.name,
                        symbol_kind_label(symbol.kind),
                        format_location(&symbol.location, working_dir)
                    ));
                }
                if pushed == 0 {
                    lines.push("No matching workspace symbols".to_string());
                } else if symbols.len() >= MAX_RESULTS {
                    lines.push(format!("... {} symbols (truncated)", symbols.len()));
                }
            } else {
                lines.push("Server returned no workspace symbols".to_string());
            }
        }
        LspOperation::Diagnostics => {
            lines.push(format_diagnostics_report(result, origin_uri, working_dir, encoding));
        }
        LspOperation::PrepareCallHierarchy
        | LspOperation::IncomingCalls
        | LspOperation::OutgoingCalls => {
            if result.is_null() {
                lines.push("No call hierarchy item at this position".to_string());
            } else if let Ok(items) = serde_json::from_value::<Vec<CallHierarchyItem>>(result.clone()) {
                for item in items.iter().take(MAX_RESULTS) {
                    push!(format!(
                        "{} ({}) at {}",
                        item.name,
                        symbol_kind_label(item.kind),
                        format_item_location(item, working_dir)
                    ));
                }
                if pushed == 0 {
                    lines.push("No call hierarchy item at this position".to_string());
                }
            } else if let Ok(calls) = serde_json::from_value::<Vec<CallHierarchyCall>>(result.clone()) {
                for call in calls.iter().take(MAX_RESULTS) {
                    let (other, label) = match (&call.from, &call.to) {
                        (Some(from), _) => (from, "called by"),
                        (_, Some(to)) => (to, "calls"),
                        _ => continue,
                    };
                    let call_sites = call
                        .from_ranges
                        .iter()
                        .take(3)
                        .map(|range| {
                            format!(
                                "{}:{}",
                                relative_or_absolute(&other.uri, working_dir),
                                range.start.line + 1
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    if call_sites.is_empty() {
                        push!(format!(
                            "{label} {} at {}",
                            other.name,
                            format_item_location(other, working_dir)
                        ));
                    } else {
                        push!(format!(
                            "{label} {} at {} (call sites: {call_sites})",
                            other.name,
                            format_item_location(other, working_dir)
                        ));
                    }
                }
                if pushed == 0 {
                    lines.push("No call hierarchy results".to_string());
                }
            } else {
                lines.push("Server returned no call hierarchy data".to_string());
            }
        }
    }

    lines.join("\n")
}

/// Call hierarchy call edge (either direction).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallHierarchyCall {
    from: Option<CallHierarchyItem>,
    to: Option<CallHierarchyItem>,
    #[serde(default)]
    from_ranges: Vec<Range>,
}

fn parse_locations(result: &Value) -> Vec<Location> {
    match result {
        Value::Null => Vec::new(),
        Value::Array(items) => items.iter().filter_map(location_from_value).collect(),
        other => location_from_value(other).into_iter().collect(),
    }
}

/// Accept `Location`, `LocationLink`, or arrays thereof (the polymorphic
/// return shapes of `textDocument/definition` and `textDocument/implementation`).
fn location_from_value(value: &Value) -> Option<Location> {
    let uri = value
        .get("uri")
        .and_then(Value::as_str)
        .or_else(|| value.get("targetUri").and_then(Value::as_str))?;
    let range_value = value
        .get("range")
        .or_else(|| value.get("targetRange"))
        .or_else(|| value.get("targetSelectionRange"))?;
    let range = serde_json::from_value::<Range>(range_value.clone()).ok()?;
    Some(Location {
        uri: uri.to_string(),
        range,
    })
}

fn format_location(location: &Location, working_dir: &Path) -> String {
    format!(
        "{}:{}:{}",
        relative_or_absolute(&location.uri, working_dir),
        location.range.start.line + 1,
        location.range.start.character + 1
    )
}

/// A call-hierarchy item rendered with its selection position.
fn format_item_location(item: &CallHierarchyItem, working_dir: &Path) -> String {
    format!(
        "{}:{}:{}",
        relative_or_absolute(&item.uri, working_dir),
        item.selection_range.start.line + 1,
        item.selection_range.start.character + 1
    )
}

fn format_location_line(location: &Location, working_dir: &Path) -> String {
    let base = format_location(location, working_dir);
    // Enrich with the source text of the target line when readable.
    if let Some(path) = file_uri_to_path(&location.uri)
        && let Ok(content) = std::fs::read_to_string(&path)
    {
        let line_idx = location.range.start.line as usize;
        if let Some(line) = content.lines().nth(line_idx) {
            let text = line.trim();
            if !text.is_empty() {
                let text: String = text.chars().take(MAX_LINE_TEXT_CHARS).collect();
                return format!("{base}   {text}");
            }
        }
    }
    base
}

/// Format a pull-diagnostics report (`textDocument/diagnostic` result) as a
/// compact, greppable list: severity, code, message, and 1-based location.
fn format_diagnostics_report(
    result: &Value,
    uri: &str,
    working_dir: &Path,
    encoding: fusion_code_base::lsp::protocol::PositionEncoding,
) -> String {
    if let Ok(report) = serde_json::from_value::<DocumentDiagnosticReport>(result.clone()) {
        if report.items.is_empty() {
            return "No diagnostics: file is clean".to_string();
        }
        let file_text = file_uri_to_path(uri).and_then(|p| std::fs::read_to_string(p).ok());
        let mut lines: Vec<String> = Vec::new();
        for item in report.items.iter().take(MAX_RESULTS) {
            let line_text = file_text
                .as_deref()
                .and_then(|t| t.lines().nth(item.range.start.line as usize))
                .unwrap_or("");
            let col = char_character(encoding, line_text, item.range.start.character) + 1;
            let severity = diagnostic_severity_label(item.severity);
            let code = item
                .code
                .as_ref()
                .and_then(|c| match c {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .map(|c| format!(" {c}"))
                .unwrap_or_default();
            let source = item
                .source
                .as_deref()
                .map(|s| format!(" [{s}]"))
                .unwrap_or_default();
            lines.push(format!(
                "{severity}{code}: {} (line {}, col {col}){source}",
                item.message,
                item.range.start.line + 1,
            ));
        }
        let mut header = format!(
            "{} issue{} in {}",
            report.items.len(),
            if report.items.len() == 1 { "" } else { "s" },
            relative_or_absolute(uri, working_dir),
        );
        if report.items.len() > MAX_RESULTS {
            header.push_str(" (truncated)");
        }
        lines.insert(0, header);
        lines.join("\n")
    } else {
        "Server returned no diagnostics".to_string()
    }
}

fn diagnostic_severity_label(severity: Option<i32>) -> &'static str {
    match severity {
        Some(1) => "error",
        Some(2) => "warning",
        Some(3) => "info",
        Some(4) => "hint",
        _ => "issue",
    }
}

fn relative_or_absolute(uri: &str, working_dir: &Path) -> String {
    let Some(path) = file_uri_to_path(uri) else {
        return uri.to_string();
    };
    if let Ok(relative) = path.strip_prefix(working_dir) {
        relative.to_string_lossy().into_owned()
    } else {
        path.to_string_lossy().into_owned()
    }
}

fn push_symbol(
    symbol: &DocumentSymbolOrInfo,
    working_dir: &Path,
    depth: usize,
    lines: &mut Vec<String>,
    pushed: &mut usize,
) {
    if *pushed >= MAX_RESULTS {
        return;
    }
    let indent = "  ".repeat(depth);
    let location = symbol
        .location
        .clone()
        .or_else(|| {
            symbol.range.map(|range| Location {
                uri: String::new(), // filled below when available
                range,
            })
        });
    let where_at = match &location {
        Some(loc) if !loc.uri.is_empty() => format!(" at {}", format_location(loc, working_dir)),
        Some(loc) => format!(" at line {}", loc.range.start.line + 1),
        None => String::new(),
    };
    lines.push(format!(
        "{indent}{} ({}){where_at}",
        symbol.name,
        symbol_kind_label(symbol.kind)
    ));
    *pushed += 1;
    if let Some(children) = &symbol.children {
        for child in children {
            push_symbol(child, working_dir, depth + 1, lines, pushed);
        }
    }
}

fn hover_text(hover: &Value) -> String {
    let Ok(parsed) = serde_json::from_value::<Hover>(hover.clone()) else {
        return "(no hover content)".to_string();
    };
    let mut parts: Vec<String> = Vec::new();
    collect_hover_part(&parsed.contents, &mut parts);
    if parts.is_empty() {
        "(no hover content)".to_string()
    } else {
        let mut out = String::new();
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                out.push_str("\n---\n");
            }
            out.push_str(part);
        }
        out
    }
}

fn collect_hover_part(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => {
            for item in items {
                collect_hover_part(item, out);
            }
        }
        Value::Object(map) => {
            // MarkedString: {"language": "...", "value": "..."}
            if let Some(lang) = map.get("language").and_then(Value::as_str)
                && let Some(v) = map.get("value").and_then(Value::as_str)
            {
                out.push(format!("```{lang}\n{v}\n```"));
            } else if let Some(v) = map.get("value").and_then(Value::as_str) {
                // MarkupContent: {"kind": "markdown", "value": "..."}
                out.push(v.to_string());
            }
        }
        _ => {}
    }
}

fn symbol_kind_label(kind: u32) -> &'static str {
    match kind {
        2 => "module",
        3 => "namespace",
        4 => "package",
        5 => "class",
        6 => "method",
        7 => "property",
        8 => "field",
        9 => "constructor",
        10 => "enum",
        11 => "interface",
        12 => "function",
        13 => "variable",
        14 => "constant",
        15 => "string",
        16 => "number",
        17 => "boolean",
        18 => "array",
        19 => "object",
        20 => "key",
        22 => "enum member",
        23 => "struct",
        24 => "event",
        25 => "operator",
        26 => "type parameter",
        27 => "file",
        _ => "symbol",
    }
}

#[cfg(test)]
#[path = "lsp_tests.rs"]
mod tests;