//! fusion-code-repo-map — ranked symbol map of a repository built on ast-grep.
//!
//! Walks a tree with the `ignore` crate (respecting .gitignore), parses each
//! supported source file with ast-grep's bundled tree-sitter grammars, extracts
//! top-level symbols (functions, classes, structs, imports, ...), ranks them by
//! relevance, and renders a compact deterministic text map for the model.

pub mod language;
pub mod rank;
pub mod symbol;
pub mod walk;

#[cfg(test)]
#[path = "repo_map_tests.rs"]
mod tests;

use std::path::Path;

pub use rank::{RepoSymbol, RepoMapStats};
pub use symbol::SymbolKind;

/// Configuration for a repo map build.
#[derive(Debug, Clone)]
pub struct RepoMapConfig {
    /// Root directory to scan.
    pub root: std::path::PathBuf,
    /// Optional glob filter, e.g. `**/*.rs`.
    pub glob: Option<String>,
    /// Optional term to prioritize in ranking (case-insensitive substring).
    pub focus: Option<String>,
    /// Maximum number of symbols to include.
    pub max_symbols: usize,
    /// Maximum number of characters in the rendered map.
    pub max_chars: usize,
}

impl RepoMapConfig {
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            root: root.into(),
            glob: None,
            focus: None,
            max_symbols: 300,
            max_chars: 30_000,
        }
    }
}

/// Build the ranked symbol map for the configured root.
pub fn build_repo_map(config: &RepoMapConfig) -> anyhow::Result<RepoMapResult> {
    let mut files = walk::collect_symbols(config)?;
    files.sort_by(|a, b| b.score.total_cmp(&a.score));
    let total_symbols: usize = files.iter().map(|f| f.symbols.len()).sum();
    let mut selected: Vec<FileSymbols> = Vec::new();
    let mut selected_symbols = 0usize;
    for file in files {
        if selected_symbols >= config.max_symbols {
            break;
        }
        let remaining = config.max_symbols - selected_symbols;
        if file.symbols.len() > remaining {
            let mut truncated = file;
            // Sort before truncating: extract_symbols yields document order,
            // and the whole point of ranking is keeping the best symbols.
            truncated.symbols.sort_by(|a, b| b.score.total_cmp(&a.score));
            truncated.symbols.truncate(remaining);
            selected_symbols += truncated.symbols.len();
            selected.push(truncated);
            break;
        }
        selected_symbols += file.symbols.len();
        selected.push(file);
    }
    let truncated = selected_symbols < total_symbols;
    Ok(RepoMapResult {
        files: selected,
        stats: RepoMapStats {
            total_symbols,
            truncated,
            languages: language::detected_languages_count(),
        },
    })
}

/// Result of a repo map build, ready for rendering.
#[derive(Debug)]
pub struct RepoMapResult {
    pub files: Vec<FileSymbols>,
    pub stats: RepoMapStats,
}

/// Ranked symbols from one file.
#[derive(Debug)]
pub struct FileSymbols {
    pub path: std::path::PathBuf,
    pub symbols: Vec<RepoSymbol>,
    pub score: f64,
}

/// Render a deterministic text map of the ranked symbols.
///
/// Format per symbol: `  <line>:<kind> <name>` grouped under a `## <relpath>`
/// header, files ordered by aggregate score. If the output would exceed
/// `max_chars`, it is truncated at a symbol boundary and a truncation notice
/// is appended.
pub fn render_repo_map(result: &RepoMapResult, root: &Path, max_chars: usize) -> String {
    let mut out = String::new();
    out.push_str("# Repo map (ranked symbols)\n");
    for file in &result.files {
        let rel = file.path.strip_prefix(root).unwrap_or(&file.path);
        let header = format!(
            "\n## {} ({} symbols, score {:.1})\n",
            rel.display(),
            file.symbols.len(),
            file.score
        );
        if out.len() + header.len() > max_chars {
            out.push_str("\n... (truncated)\n");
            return out;
        }
        out.push_str(&header);
        for sym in &file.symbols {
            let line = format!("  {}:{} {}\n", sym.line, sym.kind.as_str(), sym.name);
            if out.len() + line.len() > max_chars {
                out.push_str("  ... (truncated)\n");
                return out;
            }
            out.push_str(&line);
        }
    }
    if result.stats.truncated {
        out.push_str("\n... (symbols omitted; refine with path/glob/focus)\n");
    }
    out
}
