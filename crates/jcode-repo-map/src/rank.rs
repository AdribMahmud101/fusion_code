//! Ranking types shared between extraction and rendering.

use crate::symbol::SymbolKind;

/// A single ranked symbol.
#[derive(Debug, Clone)]
pub struct RepoSymbol {
    /// 1-based line number in the source file.
    pub line: usize,
    pub kind: SymbolKind,
    pub name: String,
    /// Relevance score used for ordering.
    pub score: f64,
}

/// Aggregate stats for a repo map build.
#[derive(Debug, Clone)]
pub struct RepoMapStats {
    pub total_symbols: usize,
    pub truncated: bool,
    pub languages: usize,
}
