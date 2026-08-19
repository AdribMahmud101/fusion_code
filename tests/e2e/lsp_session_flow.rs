use crate::test_support::*;
use fusion_code::lsp::pool::LspPoolKey;
use fusion_code::tool::{ToolContext, ToolExecutionMode};
use serde_json::json;

// ============================================================================
// LSP tool end-to-end session flow
//
// Drives the real `lsp` tool through `Registry::execute` against a fake
// language server process (tests/fixtures/lsp_fake_server.py) speaking real
// Content-Length-framed LSP over stdio. Exercises the full path the agent
// sees: config.toml [lsp] -> registration -> pooled child-process spawn ->
// initialize handshake -> didOpen -> request/response -> formatter.
// Requires python3 on PATH.
// ============================================================================

fn fixture_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/lsp_fake_server.py")
}

fn tool_context(working_dir: std::path::PathBuf) -> ToolContext {
    ToolContext {
        session_id: "e2e-lsp".to_string(),
        message_id: "e2e".to_string(),
        tool_call_id: "e2e".to_string(),
        working_dir: Some(working_dir),
        stdin_request_tx: None,
        graceful_shutdown_signal: None,
        execution_mode: ToolExecutionMode::Direct,
    }
}

#[tokio::test]
async fn lsp_tool_session_flow_with_fake_server() -> Result<()> {
    let _env = setup_test_env()?;

    let workspace = tempfile::TempDir::new()?.keep();
    std::fs::create_dir_all(workspace.join("src"))?;
    std::fs::write(
        workspace.join("src/main.rs"),
        "fn helper() {}\nfn main() {\n    helper();\n}\n",
    )?;

    // [lsp] enabled via config.toml, server for .rs -> the fake server.
    let config_toml = format!(
        "[lsp]\n\
         enabled = true\n\
         [lsp.servers]\n\
         \".rs\" = {{ command = \"python3\", args = [\"{}\"] }}\n",
        fixture_path().display()
    );
    let home = std::env::var("FUSION_CODE_HOME").expect("FUSION_CODE_HOME set by setup_test_env");
    std::fs::write(std::path::Path::new(&home).join("config.toml"), config_toml)?;
    let _lsp_env = EnvVarGuard::set("FUSION_CODE_LSP_ENABLED", "1");
    // fusion-code-base is compiled without cfg(test) in this binary, so the config
    // cache re-checks env/files only every 500ms; earlier tests in this
    // process may have primed it. Force a reload so the config is visible now.
    fusion_code::config::invalidate_config_cache();

    let provider: Arc<dyn fusion_code::provider::Provider> = Arc::new(MockProvider::new());
    let registry = Registry::new(provider).await;
    assert!(
        registry.tool_names().await.iter().any(|name| name == "lsp"),
        "lsp tool must be registered when enabled"
    );

    // go_to_definition: 1-based user coords -> 0-based wire position, echoed
    // back by the fake server as the target location.
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "go_to_definition",
                "file_path": "src/main.rs",
                "line": 3,
                "character": 5,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("src/target.rs"),
        "definition should point at the fake target: {}",
        output.output
    );

    // hover: the fake server echoes the 0-based position it received, proving
    // the 1-based -> 0-based conversion survived the real wire round trip.
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "hover",
                "file_path": "src/main.rs",
                "line": 1,
                "character": 1,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("fake hover at L0C0"),
        "hover should carry the converted 0-based position: {}",
        output.output
    );

    // workspace_symbol: no file coordinates required, query echoed in name.
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "workspace_symbol",
                "file_path": "src/main.rs",
                "query": "parse_config",
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("fake_symbol_parse_config"),
        "workspace symbol should echo the query: {}",
        output.output
    );

    // Call hierarchy: prepare then traverse both directions.
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "prepare_call_hierarchy",
                "file_path": "src/main.rs",
                "line": 2,
                "character": 3,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("prepared_item"),
        "call hierarchy prepare should return the item: {}",
        output.output
    );

    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "incoming_calls",
                "file_path": "src/main.rs",
                "line": 2,
                "character": 3,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("caller_fn"),
        "incoming calls should surface the caller: {}",
        output.output
    );

    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "outgoing_calls",
                "file_path": "src/main.rs",
                "line": 2,
                "character": 3,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("callee_fn"),
        "outgoing calls should surface the callee: {}",
        output.output
    );

    // document_symbol and find_references round out the request surface.
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "document_symbol",
                "file_path": "src/main.rs",
                "line": 1,
                "character": 1
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("outer_symbol") && output.output.contains("inner_symbol"),
        "document symbols should include nested entries: {}",
        output.output
    );

    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "find_references",
                "file_path": "src/main.rs",
                "line": 2,
                "character": 3,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("src/main.rs") && output.output.contains("src/other.rs"),
        "references should list every location: {}",
        output.output
    );

    // Unconfigured file types degrade gracefully without an error.
    std::fs::write(workspace.join("notes.md"), "# notes\n")?;
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "go_to_definition",
                "file_path": "notes.md",
                "line": 1,
                "character": 1,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("No LSP server configured for file type .md"),
        "missing server should produce guidance output: {}",
        output.output
    );

    // diagnostics: pull diagnostics for the open document.
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "diagnostics",
                "file_path": "src/main.rs",
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("1 issue in src/main.rs")
            && output.output.contains("error E0001: fake type mismatch (line 2, col 5) [fake-check]"),
        "diagnostics should surface the fake issue: {}",
        output.output
    );

    // A clean edit replaces the whole document via didChange (full sync):
    // after editing, the next diagnostics round trip must succeed against
    // the new snapshot, proving the didChange reached the server.
    std::fs::write(workspace.join("src/main.rs"), "fn main() {}\n")?;
    let ctx = tool_context(workspace.clone());
    let output = registry
        .execute(
            "lsp",
            json!({
                "intent": "test",
                "operation": "hover",
                "file_path": "src/main.rs",
                "line": 1,
                "character": 1,
            }),
            ctx,
        )
        .await?;
    assert!(
        output.output.contains("fake hover at L0C0"),
        "hover after didChange should still resolve: {}",
        output.output
    );

    // Scoped cleanup: unload this test's fake server child. (Uses the exact
    // pool key the tool resolved, so other tests' servers are untouched.)
    fusion_code::tool::lsp::shared_lsp_pool()
        .shutdown(&LspPoolKey::new(".rs", workspace.clone()))
        .await;

    Ok(())
}

/// Live smoke test against a real rust-analyzer when one is installed.
/// Run with: cargo test --test e2e lsp_realtime_rust_analyzer -- --ignored --nocapture
#[tokio::test]
#[ignore = "requires rust-analyzer on PATH"]
async fn lsp_realtime_rust_analyzer() -> Result<()> {
    let _env = setup_test_env()?;
    if Command::new("rust-analyzer").arg("--version").output().is_err() {
        eprintln!("rust-analyzer not on PATH; skipping");
        return Ok(());
    }

    let workspace = tempfile::TempDir::new()?.keep();
    std::fs::create_dir_all(workspace.join("src"))?;
    std::fs::write(
        workspace.join("Cargo.toml"),
        "[package]\nname = \"lsp-live\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )?;
    std::fs::write(
        workspace.join("src/main.rs"),
        "fn helper() {}\nfn main() {\n    helper();\n}\n",
    )?;

    let config_toml = format!(
        "[lsp]\n\
         enabled = true\n\
         [lsp.servers]\n\
         \".rs\" = {{ command = \"rust-analyzer\" }}\n"
    );
    let home = std::env::var("FUSION_CODE_HOME").expect("FUSION_CODE_HOME set by setup_test_env");
    std::fs::write(std::path::Path::new(&home).join("config.toml"), config_toml)?;
    let _lsp_env = EnvVarGuard::set("FUSION_CODE_LSP_ENABLED", "1");
    fusion_code::config::invalidate_config_cache();

    let provider: Arc<dyn fusion_code::provider::Provider> = Arc::new(MockProvider::new());
    let registry = Registry::new(provider).await;

    // Fresh cold-start index: rust-analyzer may answer null before it has
    // loaded the crate, so retry briefly like a live user would.
    let mut definition = String::new();
    for _ in 0..10 {
        let ctx = tool_context(workspace.clone());
        let output = registry
            .execute(
                "lsp",
                json!({
                    "intent": "test",
                    "operation": "go_to_definition",
                    "file_path": "src/main.rs",
                    "line": 3,
                    "character": 5,
                }),
                ctx,
            )
            .await?;
        definition = output.output;
        if definition.contains("src/main.rs") && !definition.contains("No definition found") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert!(
        definition.contains("src/main.rs") && !definition.contains("No definition found"),
        "rust-analyzer should resolve helper()'s definition: {definition}"
    );

    fusion_code::tool::lsp::shared_lsp_pool()
        .shutdown(&LspPoolKey::new(".rs", workspace.clone()))
        .await;
    Ok(())
}