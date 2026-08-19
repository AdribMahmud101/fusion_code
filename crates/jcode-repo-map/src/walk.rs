//! Repository walker: enumerate source files (respecting ignore rules and an
//! optional glob), parse each with the matching grammar, and collect symbols.

use crate::language::{lang_for_path, SUPPORTED_LANGS};
use crate::rank::RepoSymbol;
use crate::symbol::extract_symbols;
use crate::{FileSymbols, RepoMapConfig};
use globset::{GlobBuilder, GlobMatcher};
use ignore::WalkBuilder;
use std::path::Path;

/// Collect symbols from every supported source file under `config.root`.
pub fn collect_symbols(config: &RepoMapConfig) -> anyhow::Result<Vec<FileSymbols>> {
    let root = &config.root;
    if !root.is_dir() {
        anyhow::bail!("repo_map root is not a directory: {}", root.display());
    }
    let glob = config
        .glob
        .as_deref()
        .map(compile_glob)
        .transpose()?;
    let focus = config
        .focus
        .as_deref()
        .map(|f| f.to_lowercase());

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false) // we filter hidden dirs ourselves so `glob` still sees explicit paths
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .follow_links(false);

    let mut files: Vec<FileSymbols> = Vec::new();
    for entry in builder.build() {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        if should_skip(root, path) {
            continue;
        }
        let Some(lang) = lang_for_path(path) else {
            continue;
        };
        if let Some(matcher) = &glob {
            // The walker yields absolute paths, but users write globs relative
            // to the scanned root (e.g. `src/**/*.rs`). Match both forms so
            // relative and absolute patterns both work.
            let rel = path.strip_prefix(root).unwrap_or(path);
            if !matcher.is_match(path) && !matcher.is_match(rel) {
                continue;
            }
        }
        let Ok(src) = std::fs::read_to_string(path) else {
            continue;
        };
        let mut symbols = extract_symbols(&src, lang);
        if symbols.is_empty() {
            continue;
        }
        // Files whose symbols match the focus term get a decisive aggregate
        // boost so focus meaningfully reorders file relevance.
        let focus_boost = apply_focus_boost(&mut symbols, focus.as_deref());
        let file_score: f64 = symbols.iter().map(|s| s.score).sum();
        let file_score = if focus_boost > 0.0 {
            file_score * 1.5
        } else {
            file_score
        };
        files.push(FileSymbols {
            path: path.to_path_buf(),
            symbols,
            score: file_score,
        });
    }
    Ok(files)
}

/// Paths that are never scanned regardless of ignore rules: the workspace's own
/// build output, vendored deps, and hidden directories.
///
/// Only components *below* `root` are considered, so a root that happens to
/// live under a hidden directory (e.g. `/tmp/.tmpXXXX`) is scanned normally —
/// but any hidden entry inside the root is still skipped.
fn should_skip(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    for component in rel.components() {
        let name = component.as_os_str().to_string_lossy();
        if matches!(
            name.as_ref(),
            "target" | "node_modules" | ".git" | "vendor" | "dist" | "build" | ".venv" | "venv"
        ) {
            return true;
        }
        if name.starts_with('.') && name != ".gitignore" {
            return true;
        }
    }
    false
}

fn compile_glob(pattern: &str) -> anyhow::Result<GlobMatcher> {
    let glob = GlobBuilder::new(pattern)
        .literal_separator(true)
        .backslash_escape(true)
        .build()
        .map_err(|e| anyhow::anyhow!("invalid glob {pattern:?}: {e}"))?;
    Ok(glob.compile_matcher())
}

/// Apply the focus-term boost: exact name match +5, case-insensitive substring
/// +2. Returns the total boost applied (0 when no symbol matched).
fn apply_focus_boost(symbols: &mut [RepoSymbol], focus: Option<&str>) -> f64 {
    let Some(focus) = focus.filter(|f| !f.is_empty()) else {
        return 0.0;
    };
    let mut total = 0.0;
    for sym in symbols {
        let lower = sym.name.to_lowercase();
        let boost = if lower == focus {
            5.0
        } else if lower.contains(focus) {
            2.0
        } else {
            0.0
        };
        sym.score += boost;
        total += boost;
    }
    total
}

/// Supported-language display names, for stats/tests.
pub fn supported_language_names() -> Vec<&'static str> {
    SUPPORTED_LANGS.iter().map(|s| s.name).collect()
}
