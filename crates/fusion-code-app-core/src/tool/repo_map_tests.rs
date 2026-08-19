//! Tests for the repo_map tool wrapper in fusion-code-app-core.
//!
//! The extraction/ranking logic itself is validated in `fusion-code-repo-map`; these
//! tests cover the tool boundary: schema, path resolution, execution wiring.

use super::{RepoMapTool, Tool};
use fusion_code_tool_core::ToolContext;
use serde_json::json;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn test_ctx(root: &Path) -> ToolContext {
    ToolContext {
        session_id: "test".to_string(),
        message_id: "test".to_string(),
        tool_call_id: "test".to_string(),
        working_dir: Some(root.to_path_buf()),
        stdin_request_tx: None,
        graceful_shutdown_signal: None,
        execution_mode: super::super::ToolExecutionMode::Direct,
    }
}

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

#[tokio::test]
async fn execute_builds_ranked_map_on_workspace() {
    let dir = tempdir().unwrap();
    write(dir.path(), "src/lib.rs", "use std::fmt;\n\npub fn greet() -> &'static str {\n    \"hi\"\n}\n");
    write(dir.path(), "src/other.rs", "pub struct Widget {}\n");
    let tool = RepoMapTool::new();
    let ctx = test_ctx(dir.path());
    let output = tool
        .execute(json!({ "intent": "test" }), ctx)
        .await
        .unwrap();
    assert_eq!(output.title.as_deref(), Some("repo_map"));
    assert!(output.output.contains("# Repo map (ranked symbols)"));
    assert!(output.output.contains("src/lib.rs"));
    assert!(output.output.contains("fn greet"));
    assert!(output.output.contains("struct Widget"));
    assert!(output.output.contains("1:import std::fmt"));
}

#[tokio::test]
async fn execute_honors_glob_and_focus() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.rs", "fn alpha() {}\n");
    write(dir.path(), "b.py", "def beta():\n    pass\n");
    let tool = RepoMapTool::new();
    let ctx = test_ctx(dir.path());
    let output = tool
        .execute(
            json!({ "intent": "test", "glob": "**/*.rs", "focus": "alpha" }),
            ctx,
        )
        .await
        .unwrap();
    assert!(output.output.contains("fn alpha"));
    assert!(!output.output.contains("beta"));
}

#[tokio::test]
async fn execute_resolves_relative_and_absolute_paths() {
    let dir = tempdir().unwrap();
    write(dir.path(), "sub/mod.rs", "fn inner() {}\n");
    // Relative path resolved against working_dir.
    let tool = RepoMapTool::new();
    let ctx = test_ctx(dir.path());
    let output = tool
        .execute(json!({ "intent": "test", "path": "sub" }), ctx)
        .await
        .unwrap();
    assert!(output.output.contains("fn inner"));
    // Absolute path works even with a different working_dir.
    let ctx2 = ToolContext {
        working_dir: Some(Path::new("/nonexistent").to_path_buf()),
        ..test_ctx(dir.path())
    };
    let abs = dir.path().join("sub");
    let output2 = tool
        .execute(
            json!({ "intent": "test", "path": abs.to_str().unwrap() }),
            ctx2,
        )
        .await
        .unwrap();
    assert!(output2.output.contains("fn inner"));
}

#[tokio::test]
async fn execute_errors_on_missing_directory() {
    let dir = tempdir().unwrap();
    let tool = RepoMapTool::new();
    let ctx = test_ctx(dir.path());
    let result = tool
        .execute(json!({ "intent": "test", "path": "does-not-exist" }), ctx)
        .await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("repo_map failed"));
}

#[tokio::test]
async fn execute_empty_repo_returns_header_only() {
    let dir = tempdir().unwrap();
    write(dir.path(), "notes.txt", "nothing to see\n");
    let tool = RepoMapTool::new();
    let ctx = test_ctx(dir.path());
    let output = tool
        .execute(json!({ "intent": "test" }), ctx)
        .await
        .unwrap();
    assert_eq!(output.output, "# Repo map (ranked symbols)\n");
}

#[test]
fn schema_advertises_only_public_fields() {
    let schema = RepoMapTool::new().parameters_schema();
    let props = schema["properties"].as_object().unwrap();
    assert!(props.contains_key("path"));
    assert!(props.contains_key("glob"));
    assert!(props.contains_key("focus"));
    assert!(props.contains_key("max_symbols"));
    assert!(props.contains_key("budget"));
    // Debug/internal fields must not leak into the schema.
    assert!(!props.contains_key("terms"));
    assert!(!props.contains_key("debug_plan"));
    assert_eq!(schema["type"], json!("object"));
}

#[test]
fn tool_name_and_description_are_agent_facing() {
    let tool = RepoMapTool::new();
    assert_eq!(tool.name(), "repo_map");
    assert!(tool.description().to_lowercase().contains("symbol"));
    assert!(tool.description().to_lowercase().contains("tree-sitter"));
}
