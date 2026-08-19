use super::{Tool, ToolContext, ToolOutput};
use crate::{logging, util};
use anyhow::Result;
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Deserialize)]
struct RepoMapInput {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    glob: Option<String>,
    #[serde(default)]
    focus: Option<String>,
    #[serde(default = "default_max_symbols")]
    max_symbols: usize,
    #[serde(default = "default_budget")]
    budget: usize,
}

fn default_max_symbols() -> usize {
    300
}

fn default_budget() -> usize {
    30_000
}

pub struct RepoMapTool;

impl RepoMapTool {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Tool for RepoMapTool {
    fn name(&self) -> &str {
        "repo_map"
    }

    fn description(&self) -> &str {
        "Build a ranked symbol map of the codebase (functions, classes, structs, imports) \
         using tree-sitter. Use on large repositories before multi-file edits to locate \
         symbols and avoid wrong-file edits."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "intent": super::intent_schema_property(),
                "path": {
                    "type": "string",
                    "description": "Directory to scan, relative to the workspace. Omit to scan the whole workspace."
                },
                "glob": {
                    "type": "string",
                    "description": "Optional glob filter such as **/*.rs. Omit to scan all supported source files."
                },
                "focus": {
                    "type": "string",
                    "description": "Optional term to prioritize in ranking (case-insensitive)."
                },
                "max_symbols": {
                    "type": "integer",
                    "description": "Maximum number of symbols to include. Defaults to 300."
                },
                "budget": {
                    "type": "integer",
                    "description": "Maximum characters in the rendered map. Defaults to 30000."
                }
            }
        })
    }

    async fn execute(&self, input: Value, ctx: ToolContext) -> Result<ToolOutput> {
        let params: RepoMapInput = serde_json::from_value(input)?;
        // Tree-sitter parsing and repo walking are blocking with no async yield
        // points. Offload to the blocking pool so we never stall a tokio worker
        // thread (same as agentgrep/grep/glob/ls).
        tokio::task::spawn_blocking(move || run_repo_map_blocking(&params, &ctx))
            .await
            .map_err(|err| anyhow::anyhow!("repo_map task failed to join: {err}"))?
    }
}

fn run_repo_map_blocking(params: &RepoMapInput, ctx: &ToolContext) -> Result<ToolOutput> {
    let root = match &params.path {
        Some(p) => ctx.resolve_path(Path::new(p)),
        None => {
            let Some(wd) = &ctx.working_dir else {
                anyhow::bail!("repo_map requires a session working directory unless an absolute path is provided");
            };
            wd.clone()
        }
    };
    let started_at = std::time::Instant::now();
    let config = fusion_code_repo_map::RepoMapConfig {
        root: root.clone(),
        glob: params.glob.clone(),
        focus: params.focus.clone(),
        max_symbols: params.max_symbols,
        max_chars: params.budget,
    };
    let result = match fusion_code_repo_map::build_repo_map(&config) {
        Ok(r) => r,
        Err(err) => {
            let elapsed_ms = started_at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            logging::warn(&format!(
                "repo_map failure elapsed_ms={} error={}",
                elapsed_ms,
                util::truncate_str(&err.to_string(), 600)
            ));
            return Err(anyhow::anyhow!("repo_map failed after {}ms: {}", elapsed_ms, err));
        }
    };
    let elapsed_ms = started_at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    if elapsed_ms >= 2_000 {
        logging::warn(&format!(
            "repo_map slow elapsed_ms={} root={} symbols={}",
            elapsed_ms,
            root.display(),
            result.stats.total_symbols
        ));
    }
    let rendered = fusion_code_repo_map::render_repo_map(&result, &root, params.budget);
    Ok(ToolOutput::new(rendered).with_title("repo_map"))
}

#[cfg(test)]
#[path = "repo_map_tests.rs"]
mod tests;
