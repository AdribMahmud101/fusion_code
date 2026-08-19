//! Symbol extraction: node kind → symbol kind tables per language, and the
//! extraction walk over an ast-grep parse tree.
//!
//! ast-grep exposes no tree-sitter query API, so we classify symbols by node
//! kind string. Each language gets a table of (node kind, SymbolKind). This is
//! deterministic and exactly testable.

use crate::rank::RepoSymbol;
use ast_grep_core::Node;
use ast_grep_core::tree_sitter::StrDoc;
use ast_grep_language::{LanguageExt, SupportLang};

/// High-level category of a symbol, used for ranking and display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Method,
    Struct,
    Class,
    Interface,
    Trait,
    Enum,
    Impl,
    Const,
    Type,
    Import,
    Module,
}

impl SymbolKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SymbolKind::Function => "fn",
            SymbolKind::Method => "method",
            SymbolKind::Struct => "struct",
            SymbolKind::Class => "class",
            SymbolKind::Interface => "interface",
            SymbolKind::Trait => "trait",
            SymbolKind::Enum => "enum",
            SymbolKind::Impl => "impl",
            SymbolKind::Const => "const",
            SymbolKind::Type => "type",
            SymbolKind::Import => "import",
            SymbolKind::Module => "module",
        }
    }

    /// Base relevance weight used in ranking.
    pub fn base_score(&self) -> f64 {
        match self {
            SymbolKind::Interface | SymbolKind::Trait => 5.0,
            SymbolKind::Struct | SymbolKind::Class | SymbolKind::Impl | SymbolKind::Enum => 4.0,
            SymbolKind::Function | SymbolKind::Method => 3.0,
            SymbolKind::Const | SymbolKind::Type => 2.0,
            SymbolKind::Import => 1.0,
            SymbolKind::Module => 1.0,
        }
    }
}

/// One (node kind → SymbolKind) mapping for a language.
type KindMap = &'static [(&'static str, SymbolKind)];

const RUST_KINDS: KindMap = &[
    ("function_item", SymbolKind::Function),
    ("struct_item", SymbolKind::Struct),
    ("enum_item", SymbolKind::Enum),
    ("trait_item", SymbolKind::Trait),
    ("impl_item", SymbolKind::Impl),
    ("mod_item", SymbolKind::Module),
    ("use_declaration", SymbolKind::Import),
    ("const_item", SymbolKind::Const),
    ("static_item", SymbolKind::Const),
    ("type_item", SymbolKind::Type),
    ("macro_definition", SymbolKind::Function),
];

const PYTHON_KINDS: KindMap = &[
    ("function_definition", SymbolKind::Function),
    ("class_definition", SymbolKind::Class),
    ("import_statement", SymbolKind::Import),
    ("import_from_statement", SymbolKind::Import),
];

const TS_KINDS: KindMap = &[
    ("function_declaration", SymbolKind::Function),
    ("class_declaration", SymbolKind::Class),
    ("interface_declaration", SymbolKind::Interface),
    ("type_alias_declaration", SymbolKind::Type),
    ("enum_declaration", SymbolKind::Enum),
    ("method_definition", SymbolKind::Method),
    ("import_statement", SymbolKind::Import),
    ("export_statement", SymbolKind::Import),
];

const GO_KINDS: KindMap = &[
    ("function_declaration", SymbolKind::Function),
    ("method_declaration", SymbolKind::Method),
    ("type_declaration", SymbolKind::Type),
    ("const_declaration", SymbolKind::Const),
    ("var_declaration", SymbolKind::Const),
    ("import_declaration", SymbolKind::Import),
];

const JAVA_KINDS: KindMap = &[
    ("class_declaration", SymbolKind::Class),
    ("interface_declaration", SymbolKind::Interface),
    ("enum_declaration", SymbolKind::Enum),
    ("method_declaration", SymbolKind::Method),
    ("constructor_declaration", SymbolKind::Method),
    ("import_declaration", SymbolKind::Import),
];

const C_KINDS: KindMap = &[
    ("function_definition", SymbolKind::Function),
    ("struct_specifier", SymbolKind::Struct),
    ("enum_specifier", SymbolKind::Enum),
    ("typedef", SymbolKind::Type),
];

const CPP_KINDS: KindMap = &[
    ("function_definition", SymbolKind::Function),
    ("struct_specifier", SymbolKind::Struct),
    ("class_specifier", SymbolKind::Class),
    ("enum_specifier", SymbolKind::Enum),
    ("typedef", SymbolKind::Type),
    ("namespace_definition", SymbolKind::Module),
];

fn kinds_for(lang: SupportLang) -> KindMap {
    match lang {
        SupportLang::Rust => RUST_KINDS,
        SupportLang::Python => PYTHON_KINDS,
        SupportLang::TypeScript | SupportLang::JavaScript => TS_KINDS,
        SupportLang::Go => GO_KINDS,
        SupportLang::Java => JAVA_KINDS,
        SupportLang::C => C_KINDS,
        SupportLang::Cpp => CPP_KINDS,
        _ => &[],
    }
}

/// Extract symbols from a source file parsed with the given language.
///
/// Walks the full tree (a top-level-only walk would miss e.g. Rust `mod`
/// children and JS exports); duplicate symbols (same line + name) are dropped.
pub fn extract_symbols(src: &str, lang: SupportLang) -> Vec<RepoSymbol> {
    let root = lang.ast_grep(src);
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<RepoSymbol> = Vec::new();
    for node in root.root().dfs() {
        if node.is_error() || node.is_missing() || !node.is_named() {
            continue;
        }
        let kind = node.kind();
        let Some(symbol_kind) = classify(&kind, lang) else {
            continue;
        };
        let Some(name) = symbol_name(&node) else {
            continue;
        };
        if name.is_empty() || name.chars().any(|c| c.is_whitespace()) {
            continue;
        }
        let line = node.start_pos().line() + 1; // 1-based for display
        let size = node.text().len();
        let score = symbol_kind.base_score() * (1.0 + 0.5 * (size as f64).log2().max(0.0));
        if seen.insert((line, name.clone())) {
            out.push(RepoSymbol {
                line,
                kind: symbol_kind,
                name,
                score,
            });
        }
    }
    out
}

fn classify(kind: &str, lang: SupportLang) -> Option<SymbolKind> {
    // Disambiguate C/C++ struct_specifier/class_specifier: only record them when
    // they carry a name (a bare `struct { ... }` body is not a symbol).
    if matches!(lang, SupportLang::C | SupportLang::Cpp)
        && matches!(kind, "struct_specifier" | "class_specifier" | "enum_specifier")
    {
        return Some(match kind {
            "struct_specifier" => SymbolKind::Struct,
            "class_specifier" => SymbolKind::Class,
            _ => SymbolKind::Enum,
        });
    }
    for (node_kind, symbol_kind) in kinds_for(lang) {
        if *node_kind == kind {
            return Some(*symbol_kind);
        }
    }
    None
}

/// Best-effort name of a symbol node: the `name` field if present, else the
/// first identifier-ish descendant in document order (BFS through declarators
/// and import clauses so C functions, TS imports, and impl blocks resolve).
fn symbol_name(node: &Node<'_, StrDoc<SupportLang>>) -> Option<String> {
    if let Some(name) = node.field("name") {
        let text = name.text();
        if !text.is_empty() {
            return Some(text.into_owned());
        }
    }
    // BFS: collect children in order so the FIRST identifier wins (document
    // order), descending through declarator/import wrapper nodes.
    let mut queue: std::collections::VecDeque<Node<'_, StrDoc<SupportLang>>> =
        node.children().collect();
    let mut seen = 0usize;
    while let Some(child) = queue.pop_front() {
        seen += 1;
        if seen > 32 {
            break;
        }
        let kind = child.kind();
        if kind == "identifier"
            || kind == "type_identifier"
            || kind == "field_identifier"
            || kind == "property_identifier"
            || kind.ends_with("_identifier")
        {
            let text = child.text();
            if !text.is_empty() {
                return Some(text.into_owned());
            }
        }
        // Descend through wrappers that carry the name deeper in the tree:
        // C/C++ declarators, TS import clauses/specifiers, etc.
        if matches!(
            kind.as_ref(),
            "function_declarator"
                | "declarator"
                | "import_clause"
                | "import_specifier"
                | "named_imports"
                | "namespace_import"
                | "import_prefix"
                | "scoped_identifier"
        ) {
            queue.extend(child.children());
        }
    }
    None
}
