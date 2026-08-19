use crate::test_support::*;

// ============================================================================
// Realtime DeepInfra + repo_map integration test
//
// Runs the real fusion_code binary against the live DeepInfra API using the
// deepseek-flash default model. Requires:
//   - DEEPINFRA_API_KEY in the environment
//   - a built binary (cargo run --release --bin fusion_code)
//
// Run with: DEEPINFRA_API_KEY=... cargo test --test e2e repo_map_realtime -- --ignored --nocapture
// ============================================================================

/// The agent must be able to call the `repo_map` tool through the live
/// DeepInfra deepseek-flash provider and answer from its output.
#[tokio::test]
#[ignore = "live DeepInfra API call; run with --ignored and DEEPINFRA_API_KEY set"]
async fn repo_map_realtime_deepinfra_deepseek_flash() -> Result<()> {
    use std::process::Command;

    if std::env::var("DEEPINFRA_API_KEY").is_err() {
        eprintln!("DEEPINFRA_API_KEY not set; skipping realtime repo_map test");
        return Ok(());
    }
    let _env = setup_test_env()?;

    let prompt = "Use the repo_map tool on this repository. Then, from the repo_map \
                  output, name one function or struct you found and the file it is in. \
                  Reply in one sentence.";

    let output = Command::new("cargo")
        .args([
            "run",
            "--release",
            "--bin",
            "fusion_code",
            "--",
            "--provider",
            "deepinfra",
            "run",
            prompt,
        ])
        .output()?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}\n{stderr}");

    // The agent must have actually invoked the repo_map tool...
    assert!(
        combined.contains("repo_map"),
        "agent should invoke repo_map. stdout: {stdout}, stderr: {stderr}"
    );
    // ...and the map must be non-trivial (symbol lines present).
    assert!(
        combined.contains("symbol") || combined.contains("Repo map"),
        "repo_map output should be rendered. stdout: {stdout}, stderr: {stderr}"
    );
    // No hard tool error.
    assert!(
        !combined.contains("repo_map failed"),
        "repo_map must not error. stdout: {stdout}, stderr: {stderr}"
    );

    Ok(())
}
