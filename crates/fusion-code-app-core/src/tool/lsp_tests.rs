use super::*;
use serde_json::json;
use std::path::PathBuf;

/// Build a minimal ToolContext rooted at a tempdir.
async fn test_ctx(root: &std::path::Path) -> ToolContext {
    let ctx = ToolContext {
        session_id: "test".to_string(),
        message_id: "test".to_string(),
        tool_call_id: "test".to_string(),
        working_dir: Some(root.to_path_buf()),
        stdin_request_tx: None,
        graceful_shutdown_signal: None,
        execution_mode: super::super::ToolExecutionMode::Direct,
    };
    tokio::task::yield_now().await;
    ctx
}

async fn write(path: &std::path::Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

// === Coordinate conversion =================================================

#[test]
fn one_based_coordinates_convert_to_zero_based() {
    assert_eq!(to_zero_based(Some(1), "line").unwrap(), 0);
    assert_eq!(to_zero_based(Some(42), "line").unwrap(), 41);
    assert_eq!(to_zero_based(Some(1), "character").unwrap(), 0);
}

#[test]
fn zero_coordinates_are_rejected() {
    let err = to_zero_based(Some(0), "line").unwrap_err();
    assert!(err.to_string().contains("line must be >= 1"), "got {err}");
}

#[test]
fn missing_coordinates_are_rejected() {
    let err = to_zero_based(None, "character").unwrap_err();
    assert!(
        err.to_string().contains("character is required"),
        "got {err}"
    );
}

// === Operation gating ======================================================

#[tokio::test]
async fn disabled_tool_returns_guidance_without_side_effects() {
    if config().lsp.enabled {
        return; // env-overridden in this process; skip
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("src/main.rs");
    write(&path, "fn main() {}\n").await;

    let tool = LspTool::new();
    let out = tool
        .execute(
            json!({
                "intent": "test",
                "operation": "go_to_definition",
                "file_path": "src/main.rs",
                "line": 1,
                "character": 5,
            }),
            test_ctx(dir.path()).await,
        )
        .await
        .unwrap();
    assert!(out.output.contains("disabled"), "got: {}", out.output);
    assert!(out.output.contains("[lsp]"));
}

/// The validation paths below run through `execute_lsp` (everything past the
/// enabled gate), so they are testable without touching the global config.

#[tokio::test]
async fn missing_file_path_is_rejected_for_positional_operations() {
    let dir = tempfile::tempdir().unwrap();
    let err = execute_lsp(
        serde_json::from_value(json!({
            "operation": "go_to_definition",
            "line": 1,
            "character": 1,
        }))
        .unwrap(),
        test_ctx(dir.path()).await,
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("file_path is required"),
        "got: {err}"
    );
}

#[tokio::test]
async fn workspace_symbol_still_requires_file_path_for_server_selection() {
    // Like Claude Code, every operation requires file_path: it determines
    // which language server serves the request (workspace/symbol is
    // server-wide, so the file type picks the server deterministically).
    let dir = tempfile::tempdir().unwrap();
    let err = execute_lsp(
        serde_json::from_value(json!({"operation": "workspace_symbol", "query": "x"})).unwrap(),
        test_ctx(dir.path()).await,
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("file_path is required"),
        "got: {err}"
    );
}

#[tokio::test]
async fn line_zero_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.rs");
    write(&path, "fn main() {}\n").await;
    let err = execute_lsp(
        serde_json::from_value(json!({
            "operation": "hover",
            "file_path": "main.rs",
            "line": 0,
            "character": 1,
        }))
        .unwrap(),
        test_ctx(dir.path()).await,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("line must be >= 1"), "got: {err}");
}

#[tokio::test]
async fn missing_file_errors() {
    let dir = tempfile::tempdir().unwrap();
    let err = execute_lsp(
        serde_json::from_value(json!({
            "operation": "document_symbol",
            "file_path": "does_not_exist.rs",
        }))
        .unwrap(),
        test_ctx(dir.path()).await,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("cannot access"), "got: {err}");
}

#[tokio::test]
async fn oversized_file_is_rejected_before_any_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("huge.rs");
    write(&path, "//\n").await;
    // Sparse 11 MB file (over the 10 MB default cap).
    std::fs::File::options()
        .append(true)
        .open(&path)
        .unwrap()
        .set_len(11 * 1024 * 1024)
        .unwrap();
    let out = execute_lsp(
        serde_json::from_value(json!({
            "operation": "document_symbol",
            "file_path": "huge.rs",
        }))
        .unwrap(),
        test_ctx(dir.path()).await,
    )
    .await
    .unwrap();
    assert!(
        out.output.contains("File too large for LSP analysis"),
        "got: {}",
        out.output
    );
}

#[tokio::test]
async fn directory_path_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let err = execute_lsp(
        serde_json::from_value(json!({
            "operation": "document_symbol",
            "file_path": ".",
        }))
        .unwrap(),
        test_ctx(dir.path()).await,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("not a file"), "got: {err}");
}

#[test]
fn unknown_operation_is_rejected_by_schema() {
    let tool = LspTool::new();
    let schema = tool.parameters_schema();
    let operations: Vec<&str> = schema["properties"]["operation"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(operations.len(), 10, "must expose all ten operations");
    assert!(operations.contains(&"go_to_definition"));
    assert!(operations.contains(&"outgoing_calls"));
    assert!(operations.contains(&"diagnostics"));
    // Serde rejects anything not in the enum.
    let err = serde_json::from_value::<LspInput>(json!({"operation": "teleport"}));
    assert!(err.is_err());
}

// === Formatting ============================================================

fn workdir() -> PathBuf {
    std::env::temp_dir().join("fusion-code-lsp-test-ws")
}

#[test]
fn definition_result_renders_locations_with_header() {
    let result = json!([
        {"uri": "file:///tmp/fusion-code-lsp-test-ws/src/lib.rs", "range": {"start": {"line": 9, "character": 3}, "end": {"line": 9, "character": 10}}},
        {"targetUri": "file:///tmp/fusion-code-lsp-test-ws/src/lib.rs", "targetRange": {"start": {"line": 30, "character": 0}, "end": {"line": 30, "character": 5}}, "targetSelectionRange": {"start": {"line": 30, "character": 0}, "end": {"line": 30, "character": 5}}},
        {"uri": "file:///tmp/fusion-code-lsp-test-ws/src/other.rs", "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}}
    ]);
    let out = format_result(LspOperation::GoToDefinition, &result, &workdir(), "", &Position { line: 0, character: 0 }, PositionEncoding::Utf8);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "3 definitions in 2 files", "header: {out}");
    assert_eq!(lines[1], "src/lib.rs:10:4", "Location form: {out}");
    assert_eq!(lines[2], "src/lib.rs:31:1", "LocationLink form: {out}");
    assert_eq!(lines[3], "src/other.rs:1:1");
}

#[test]
fn definition_result_line_text_enrichment() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("main.rs");
    std::fs::write(&file, "line one\nfn the_target() {}\nline three\n").unwrap();
    let uri = path_to_file_uri(&file);
    let result = json!([
        {"uri": uri, "range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 15}}}
    ]);
    let out = format_result(LspOperation::GoToDefinition, &result, dir.path(), "", &Position { line: 0, character: 0 },
        PositionEncoding::Utf8);
    assert!(
        out.contains("main.rs:2:5   fn the_target() {}"),
        "got: {out}"
    );
}

#[test]
fn definition_with_no_results_reports_cleanly() {
    let out = format_result(
        LspOperation::GoToDefinition,
        &Value::Null,
        &workdir(),
        "file:///tmp/fusion-code-lsp-test-ws/src/main.rs",
        &Position { line: 3, character: 2 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("No definition found at 4:3"), "got: {out}");
}

#[test]
fn references_header_counts_unique_files() {
    let result = json!([
        {"uri": "file:///tmp/fusion-code-lsp-test-ws/a.rs", "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}},
        {"uri": "file:///tmp/fusion-code-lsp-test-ws/a.rs", "range": {"start": {"line": 5, "character": 0}, "end": {"line": 5, "character": 1}}},
        {"uri": "file:///tmp/fusion-code-lsp-test-ws/b.rs", "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 1}}}
    ]);
    let out = format_result(LspOperation::FindReferences, &result, &workdir(), "", &Position { line: 0, character: 0 }, PositionEncoding::Utf8);
    assert!(out.starts_with("3 references in 2 files"), "got: {out}");
}

#[test]
fn hover_string_contents_render_directly() {
    let out = format_result(
        LspOperation::Hover,
        &json!({"contents": "hello hover"}),
        &workdir(),
        "file:///tmp/fusion-code-lsp-test-ws/src/main.rs",
        &Position { line: 4, character: 1 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("src/main.rs:5"), "got: {out}");
    assert!(out.contains("hello hover"), "got: {out}");
}

#[test]
fn hover_markdown_and_marked_string_render() {
    let out = format_result(
        LspOperation::Hover,
        &json!({
            "contents": [
                {"language": "rust", "value": "pub fn foo()"},
                {"kind": "markdown", "value": "**docs** here"}
            ]
        }),
        &workdir(),
        "file:///tmp/fusion-code-lsp-test-ws/src/main.rs",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("```rust\npub fn foo()\n```"), "got: {out}");
    assert!(out.contains("**docs** here"), "got: {out}");
}

#[test]
fn document_symbol_flattens_nested_children() {
    let result = json!([
        {
            "name": "mod inner",
            "kind": 2,
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}},
            "selectionRange": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 9}},
            "children": [
                {
                    "name": "fn helper",
                    "kind": 12,
                    "range": {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 9}},
                    "selectionRange": {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 9}}
                }
            ]
        }
    ]);
    let out = format_result(LspOperation::DocumentSymbol, &result, &workdir(), "", &Position { line: 0, character: 0 }, PositionEncoding::Utf8);
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].contains("mod inner (module)"), "got: {out}");
    assert!(lines[1].contains("fn helper (function)"), "got: {out}");
    assert!(lines[1].starts_with("  "), "children must be indented: {out}");
}

#[test]
fn workspace_symbol_renders_symbols() {
    let result = json!([
        {"name": "parse_config", "kind": 12, "location": {"uri": "file:///tmp/fusion-code-lsp-test-ws/src/config.rs", "range": {"start": {"line": 7, "character": 0}, "end": {"line": 7, "character": 1}}}},
        {"name": "Config", "kind": 5, "location": {"uri": "file:///tmp/fusion-code-lsp-test-ws/src/config.rs", "range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 1}}}}
    ]);
    let out = format_result(LspOperation::WorkspaceSymbol, &result, &workdir(), "", &Position { line: 0, character: 0 }, PositionEncoding::Utf8);
    assert!(out.contains("parse_config (function) at src/config.rs:8:1"), "got: {out}");
    assert!(out.contains("Config (class) at src/config.rs:2:1"), "got: {out}");
}

#[test]
fn call_hierarchy_items_render() {
    let item = json!({"name": "run", "kind": 12, "uri": "file:///tmp/fusion-code-lsp-test-ws/src/main.rs", "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "selectionRange": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}});
    let out = format_result(
        LspOperation::PrepareCallHierarchy,
        &json!([item.clone()]),
        &workdir(),
        "",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("run (function) at src/main.rs:1:1"), "got: {out}");
}

#[test]
fn incoming_calls_render_caller() {
    let caller = json!({"name": "caller_fn", "kind": 12, "uri": "file:///tmp/fusion-code-lsp-test-ws/src/caller.rs", "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "selectionRange": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}});
    let result = json!([{"from": caller, "fromRanges": [{"start": {"line": 4, "character": 2}, "end": {"line": 4, "character": 8}}]}]);
    let out = format_result(LspOperation::IncomingCalls, &result, &workdir(), "", &Position { line: 0, character: 0 }, PositionEncoding::Utf8);
    assert!(
        out.contains("called by caller_fn at src/caller.rs:1:1"),
        "got: {out}"
    );
}

#[test]
fn outgoing_calls_render_callee() {
    let callee = json!({"name": "helper", "kind": 12, "uri": "file:///tmp/fusion-code-lsp-test-ws/src/helper.rs", "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "selectionRange": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}});
    let result = json!([{"to": callee, "fromRanges": []}]);
    let out = format_result(LspOperation::OutgoingCalls, &result, &workdir(), "", &Position { line: 0, character: 0 }, PositionEncoding::Utf8);
    assert!(out.contains("calls helper at src/helper.rs:1:1"), "got: {out}");
}

#[test]
fn call_hierarchy_with_no_item_is_clean() {
    let out = format_result(
        LspOperation::PrepareCallHierarchy,
        &Value::Null,
        &workdir(),
        "",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("No call hierarchy"), "got: {out}");
}

#[test]
fn result_list_is_truncated_to_max_results() {
    let locations: Vec<Value> = (0..300)
        .map(|i| {
            json!({"uri": format!("file:///tmp/fusion-code-lsp-test-ws/f{i}.rs"), "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}})
        })
        .collect();
    let out = format_result(LspOperation::FindReferences, &json!(locations), &workdir(), "", &Position { line: 0, character: 0 },
        PositionEncoding::Utf8);
    let line_count = out.lines().count();
    assert_eq!(line_count, MAX_RESULTS + 1, "header + capped lines: {out}");
    assert!(out.contains("(truncated)"), "got: {out}");
}

#[test]
fn paths_outside_workspace_stay_absolute() {
    let out = format_result(
        LspOperation::GoToDefinition,
        &json!([
            {"uri": "file:///tmp/elsewhere/main.rs", "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 1}}}
        ]),
        &workdir(),
        "",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("/tmp/elsewhere/main.rs:3:1"), "got: {out}");
}

#[test]
fn no_server_message_lists_configured_servers() {
    // Pure helper: assert the message shape regardless of global config.
    let msg = no_server_message("rs");
    assert!(msg.contains("file type .rs"), "got: {msg}");
    assert!(msg.contains("[lsp.servers]"), "got: {msg}");
}

// === Position wire conversion (1-based -> 0-based on the wire) =============

#[test]
fn wire_position_matches_lsp_convention() {
    // The tool converts user 1-based to LSP 0-based; LSP locations in results
    // are converted back to 1-based for display. Assert both directions.
    let position = Position { line: 0, character: 0 }; // wire value for user (1,1)
    assert_eq!(format_location(
        &Location { uri: "file:///x.rs".to_string(), range: Range { start: position, end: position } },
        Path::new("/")
    ), "x.rs:1:1");
}

// === Diagnostics formatting ================================================

#[test]
fn diagnostics_report_lists_issues_with_severity_and_location() {
    let out = format_result(
        LspOperation::Diagnostics,
        &json!({
            "kind": "full",
            "resultId": "abc",
            "items": [
                {
                    "range": {"start": {"line": 4, "character": 2}, "end": {"line": 4, "character": 18}},
                    "severity": 1,
                    "message": "mismatched types: expected `u32`, found `&str`",
                    "source": "rustc",
                    "code": "E0308"
                },
                {
                    "range": {"start": {"line": 9, "character": 0}, "end": {"line": 9, "character": 3}},
                    "severity": 2,
                    "message": "unused variable `x`",
                    "source": "rustc",
                    "code": "unused"
                }
            ]
        }),
        &workdir(),
        "file:///tmp/fusion-code-lsp-test-ws/src/main.rs",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("2 issues in src/main.rs"), "got: {out}");
    assert!(out.contains("error E0308: mismatched types: expected `u32`, found `&str` (line 5, col 3) [rustc]"), "got: {out}");
    assert!(out.contains("warning unused: unused variable `x` (line 10, col 1) [rustc]"), "got: {out}");
}

#[test]
fn diagnostics_clean_report_says_clean() {
    let out = format_result(
        LspOperation::Diagnostics,
        &json!({"kind": "full", "items": []}),
        &workdir(),
        "file:///tmp/fusion-code-lsp-test-ws/src/main.rs",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert_eq!(out, "No diagnostics: file is clean");
}

#[test]
fn diagnostics_without_code_or_severity_still_formats() {
    let out = format_result(
        LspOperation::Diagnostics,
        &json!({"kind": "full", "items": [
            {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "message": "plain note"}
        ]}),
        &workdir(),
        "file:///tmp/fusion-code-lsp-test-ws/src/main.rs",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert!(out.contains("issue: plain note (line 1, col 1)"), "got: {out}");
}

#[test]
fn diagnostics_utf16_positions_are_converted_for_display() {
    // Server uses UTF-16; the diagnostic sits after a CJK character, so the
    // wire column (2) must be shown as the 1-based code-point column (3).
    let dir = std::env::temp_dir().join(format!("fc-lsp-diag-utf16-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.rs");
    std::fs::write(&file, "日本語text\n").unwrap();
    let uri = path_to_file_uri(&file);
    let out = format_result(
        LspOperation::Diagnostics,
        &json!({"kind": "full", "items": [
            {"range": {"start": {"line": 0, "character": 2}, "end": {"line": 0, "character": 4}}, "severity": 3, "message": "info after 日本語"}
        ]}),
        &dir,
        &uri,
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf16,
    );
    assert!(out.contains("(line 1, col 3)"), "got: {out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn diagnostics_non_report_result_falls_back() {
    let out = format_result(
        LspOperation::Diagnostics,
        &Value::Null,
        &workdir(),
        "file:///tmp/fusion-code-lsp-test-ws/src/main.rs",
        &Position { line: 0, character: 0 },
        PositionEncoding::Utf8,
    );
    assert_eq!(out, "Server returned no diagnostics");
}