//! Minimal LSP (Language Server Protocol) types.
//!
//! Deliberately tiny: only the subset fusion_code's `lsp` tool needs. Hand-rolled so
//! we avoid pulling the full `lsp-types` dependency tree into the single binary.
//! Field names follow the LSP wire format (`camelCase`); positions on the wire
//! are 0-based, while the tool API accepts 1-based user coordinates and
//! converts them at the boundary.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How a server measures character offsets inside a line. The LSP default is
/// UTF-16 code units; we advertise UTF-8 (code points, matching how the tool
/// counts characters) and convert when a server insists on UTF-16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PositionEncoding {
    #[default]
    Utf16,
    Utf8,
    Utf32,
}

impl PositionEncoding {
    /// Parse the server's `capabilities.positionEncoding` value. Absent or
    /// unknown values fall back to the protocol default (UTF-16).
    pub fn parse(value: Option<&str>) -> Self {
        match value {
            Some("utf-8") => Self::Utf8,
            Some("utf-32") => Self::Utf32,
            _ => Self::Utf16,
        }
    }
}

/// A position inside a document. LSP positions are 0-based on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

/// A range between two positions (start is inclusive, end is exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// A location inside a document, identified by `file://` URI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub uri: String,
    pub range: Range,
}

/// A richer location linking a definition back to its origin (LSP 3.14+).
/// Servers may return these from `textDocument/definition` /
/// `textDocument/implementation` instead of plain `Location`s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationLink {
    pub origin_selection_range: Option<Range>,
    pub target_uri: String,
    pub target_range: Range,
    pub target_selection_range: Range,
}

/// The `textDocumentItem` sent in `textDocument/didOpen`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextDocumentItem {
    pub uri: String,
    pub language_id: String,
    pub version: i32,
    pub text: String,
}

/// Parameters for `textDocument/didOpen`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DidOpenTextDocumentParams {
    pub text_document: TextDocumentItem,
}

/// Parameters for `textDocument/didClose`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DidCloseTextDocumentParams {
    pub text_document: TextDocumentIdentifier,
}

/// Parameters for `textDocument/didChange` (full-sync style).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DidChangeTextDocumentParams {
    pub text_document: VersionedTextDocumentIdentifier,
    pub content_changes: Vec<TextDocumentContentChangeEvent>,
}

/// A document change. `range: null` + `text` replaces the whole document,
/// which is the only shape we send (full sync keeps the client simple and
/// is valid for both incremental and full-sync servers).
#[derive(Debug, Clone, Serialize)]
pub struct TextDocumentContentChangeEvent {
    pub text: String,
}

/// A document reference carrying its client-side version number.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionedTextDocumentIdentifier {
    pub uri: String,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextDocumentIdentifier {
    pub uri: String,
}

/// Parameters for document-position requests (`textDocument/definition`,
/// `textDocument/hover`, ...).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextDocumentPositionParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
}

/// Parameters for `textDocument/references`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
    pub context: ReferenceContext,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceContext {
    pub include_declaration: bool,
}

/// Parameters for `workspace/symbol`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSymbolParams {
    pub query: String,
}

/// Parameters for `textDocument/prepareCallHierarchy`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallHierarchyPrepareParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
}

/// Parameters for `callHierarchy/incomingCalls` / `callHierarchy/outgoingCalls`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallHierarchyParams {
    pub item: CallHierarchyItem,
}

/// A call hierarchy item, returned by `textDocument/prepareCallHierarchy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallHierarchyItem {
    pub name: String,
    pub kind: u32,
    pub uri: String,
    pub range: Range,
    pub selection_range: Range,
    pub detail: Option<String>,
}

/// Parameters for `initialize` (LSP 3.15 baseline).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub process_id: Option<i32>,
    pub client_info: Option<ClientInfo>,
    pub capabilities: Value,
    pub root_uri: Option<String>,
    pub workspace_folders: Option<Vec<WorkspaceFolder>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFolder {
    pub uri: String,
    pub name: String,
}

/// Result of the `initialize` handshake.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub capabilities: Value,
    pub server_info: Option<ServerInfo>,
}

/// Parameters for `textDocument/diagnostic` (pull diagnostics, LSP 3.17).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentDiagnosticParams {
    pub text_document: TextDocumentIdentifier,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_result_id: Option<String>,
}

/// A single diagnostic, as returned in a full pull-diagnostics report.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub range: Range,
    #[serde(default)]
    pub severity: Option<i32>,
    pub message: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub code: Option<Value>,
}

/// A `kind: "full"` pull-diagnostics report (the shape we request; if a server
/// answers with a related/unrelated report we only surface the main items).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentDiagnosticReport {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub items: Vec<Diagnostic>,
    #[serde(default)]
    pub result_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub name: String,
    pub version: Option<String>,
}

/// One element of a `textDocument/documentSymbol` result: either a
/// `SymbolInformation` (flat) or a `DocumentSymbol` (nested). We deserialize
/// both shapes leniently and flatten in the formatter.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSymbolOrInfo {
    /// SymbolInformation only.
    pub name: String,
    #[serde(default)]
    pub kind: u32,
    /// SymbolInformation only.
    pub location: Option<Location>,
    #[serde(default)]
    pub container_name: Option<String>,
    /// DocumentSymbol only.
    pub range: Option<Range>,
    #[serde(default)]
    pub selection_range: Option<Range>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub children: Option<Vec<DocumentSymbolOrInfo>>,
}

/// Result of `textDocument/hover`. `contents` is one of:
/// `string`, `{language, value}` (MarkedString), `{kind, value}` (MarkupContent),
/// or an array of strings/MarkedStrings. Kept as `Value` and normalized in the
/// formatter to avoid encoding the whole union.
#[derive(Debug, Clone, Deserialize)]
pub struct Hover {
    pub contents: Value,
    pub range: Option<Range>,
}

/// Result of `workspace/symbol` (symbolInformation list).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolInformation {
    pub name: String,
    #[serde(default)]
    pub kind: u32,
    pub location: Location,
    #[serde(default)]
    pub container_name: Option<String>,
}