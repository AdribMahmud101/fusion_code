//! Supported languages: extension → `SupportLang` resolution.

use ast_grep_language::SupportLang;
use std::path::Path;

/// A supported language entry: name, file extensions, and the ast-grep grammar.
pub struct LangSpec {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
    pub lang: SupportLang,
}

/// The v1 curated grammar set (all compiled into the binary).
///
/// `SupportLang` exposes all 28 variants unconditionally; the Cargo feature list
/// only controls which grammar crates are compiled. We enable exactly the grammars
/// we reference here so the compile cost stays bounded.
pub const SUPPORTED_LANGS: &[LangSpec] = &[
    LangSpec {
        name: "rust",
        extensions: &["rs"],
        lang: SupportLang::Rust,
    },
    LangSpec {
        name: "python",
        extensions: &["py", "pyi"],
        lang: SupportLang::Python,
    },
    LangSpec {
        name: "typescript",
        extensions: &["ts", "tsx"],
        lang: SupportLang::TypeScript,
    },
    LangSpec {
        name: "javascript",
        extensions: &["js", "jsx", "mjs", "cjs"],
        lang: SupportLang::JavaScript,
    },
    LangSpec {
        name: "go",
        extensions: &["go"],
        lang: SupportLang::Go,
    },
    LangSpec {
        name: "java",
        extensions: &["java"],
        lang: SupportLang::Java,
    },
    LangSpec {
        name: "c",
        extensions: &["c", "h"],
        lang: SupportLang::C,
    },
    LangSpec {
        name: "cpp",
        extensions: &["cc", "cpp", "cxx", "hpp", "hh", "hxx"],
        lang: SupportLang::Cpp,
    },
];

/// Resolve the language for a path by its extension. Returns `None` for
/// unsupported file types (silently skipped by the walker).
pub fn lang_for_path(path: &Path) -> Option<SupportLang> {
    let ext = path.extension()?.to_str()?;
    for spec in SUPPORTED_LANGS {
        if spec.extensions.contains(&ext) {
            return Some(spec.lang);
        }
    }
    None
}

/// Count of distinct languages detected across a result, for stats display.
pub fn detected_languages_count() -> usize {
    SUPPORTED_LANGS.len()
}
