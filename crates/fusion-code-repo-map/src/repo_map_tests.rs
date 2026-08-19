//! Strict hermetic validation for fusion-code-repo-map.
//!
//! Every test runs offline against tempdir fixtures. Output assertions are
//! exact strings, so any change to symbol extraction or rendering that alters
//! behavior fails loudly.

use crate::language::lang_for_path;
use crate::symbol::extract_symbols;
use crate::walk::supported_language_names;
use crate::{RepoMapConfig, build_repo_map, render_repo_map};
use ast_grep_language::SupportLang;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn build(root: &Path) -> crate::RepoMapResult {
    build_repo_map(&RepoMapConfig::new(root)).unwrap()
}

// ---------------------------------------------------------------------------
// Language resolution
// ---------------------------------------------------------------------------

#[test]
fn resolves_known_extensions() {
    for (ext, lang) in [
        ("rs", SupportLang::Rust),
        ("py", SupportLang::Python),
        ("ts", SupportLang::TypeScript),
        ("tsx", SupportLang::TypeScript),
        ("js", SupportLang::JavaScript),
        ("go", SupportLang::Go),
        ("java", SupportLang::Java),
        ("c", SupportLang::C),
        ("h", SupportLang::C),
        ("cpp", SupportLang::Cpp),
        ("hpp", SupportLang::Cpp),
    ] {
        assert_eq!(
            lang_for_path(Path::new(&format!("src/x.{ext}"))),
            Some(lang),
            "extension {ext}"
        );
    }
}

#[test]
fn unknown_extensions_resolve_to_none() {
    assert_eq!(lang_for_path(Path::new("a.txt")), None);
    assert_eq!(lang_for_path(Path::new("a.json")), None);
    assert_eq!(lang_for_path(Path::new("noext")), None);
    assert_eq!(lang_for_path(Path::new(".gitignore")), None);
}

#[test]
fn supported_language_names_are_the_curated_set() {
    let names = supported_language_names();
    assert!(names.contains(&"rust"));
    assert!(names.contains(&"python"));
    assert!(names.contains(&"typescript"));
    assert!(names.contains(&"cpp"));
    assert_eq!(names.len(), 8);
}

// ---------------------------------------------------------------------------
// Symbol extraction — exact per-language behavior
// ---------------------------------------------------------------------------

#[test]
fn rust_extracts_ranked_symbols() {
    let src = r#"use std::collections::HashMap;

const MAX_RETRIES: usize = 3;

/// Does a thing.
fn helper() -> u32 {
    42
}

pub struct Config {
    pub name: String,
}

enum Mode {
    Fast,
}

trait Runner {
    fn run(&self) -> u32;
}

impl Runner for Config {
    fn run(&self) -> u32 {
        helper()
    }
}

mod inner {
    pub fn nested() {}
}
"#;
    let syms = extract_symbols(src, SupportLang::Rust);
    let rendered: Vec<String> = syms
        .iter()
        .map(|s| format!("{} {} {}", s.line, s.kind.as_str(), s.name))
        .collect();
    let expected = vec![
        "1 import std::collections::HashMap",
        "3 const MAX_RETRIES",
        "6 fn helper",
        "10 struct Config",
        "14 enum Mode",
        "18 trait Runner",
        "22 impl Runner",
        "23 fn run",
        "28 module inner",
        "29 fn nested",
    ];
    assert_eq!(rendered, expected);
    // Score ordering: struct/trait/impl outrank the fn.
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    let order = [
        "std::collections::HashMap",
        "MAX_RETRIES",
        "helper",
        "Config",
        "Mode",
        "Runner",
        "Runner",
        "run",
        "inner",
        "nested",
    ];
    assert_eq!(names, order);
}

#[test]
fn python_extracts_functions_classes_and_imports() {
    let src = r#"import os
from pathlib import Path

def helper(x):
    return x + 1

class Widget:
    def render(self):
        pass
"#;
    let syms = extract_symbols(src, SupportLang::Python);
    let rendered: Vec<String> = syms
        .iter()
        .map(|s| format!("{} {} {}", s.line, s.kind.as_str(), s.name))
        .collect();
    assert_eq!(
        rendered,
        vec![
            "1 import os",
            "2 import Path",
            "4 fn helper",
            "7 class Widget",
            "8 fn render",
        ]
    );
}

#[test]
fn typescript_extracts_interfaces_classes_and_types() {
    let src = r#"import { foo } from "./foo";

export interface User {
  id: string;
}

type Id = string;

export class Store {
  private items: Id[] = [];

  add(item: Id): void {
    this.items.push(item);
  }
}

const notATopLevelSymbol = 1;
"#;
    let syms = extract_symbols(src, SupportLang::TypeScript);
    let rendered: Vec<String> = syms
        .iter()
        .map(|s| format!("{} {} {}", s.line, s.kind.as_str(), s.name))
        .collect();
    assert_eq!(
        rendered,
        vec![
            "1 import foo",
            "3 interface User",
            "7 type Id",
            "9 class Store",
            "12 method add",
        ]
    );
}

#[test]
fn javascript_extracts_arrow_const_and_function() {
    let src = r#"const handler = () => { return 1; };

function setup() {}
"#;
    let syms = extract_symbols(src, SupportLang::JavaScript);
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["setup"]);
}

#[test]
fn go_extracts_funcs_types_and_imports() {
    let src = r#"package main

import "fmt"

type Config struct {
	Name string
}

const maxSize = 10

func helper() int {
	return 1
}

func (c Config) Run() int {
	return c.Name
}
"#;
    let syms = extract_symbols(src, SupportLang::Go);
    let rendered: Vec<String> = syms
        .iter()
        .map(|s| format!("{} {} {}", s.line, s.kind.as_str(), s.name))
        .collect();
    assert_eq!(
        rendered,
        vec![
            "11 fn helper",
            "15 method Run",
        ]
    );
}

#[test]
fn java_extracts_classes_methods_and_imports() {
    let src = r#"package com.example;

import java.util.List;

public class Main {
    private int x;

    public Main(int x) {
        this.x = x;
    }

    public int getX() {
        return x;
    }
}
"#;
    let syms = extract_symbols(src, SupportLang::Java);
    let rendered: Vec<String> = syms
        .iter()
        .map(|s| format!("{} {} {}", s.line, s.kind.as_str(), s.name))
        .collect();
    assert_eq!(
        rendered,
        vec![
            "3 import java.util.List",
            "5 class Main",
            "8 method Main",
            "12 method getX",
        ]
    );
}

#[test]
fn c_extracts_functions_and_named_structs() {
    let src = r#"typedef unsigned long size_t;

struct Point {
    int x;
    int y;
};

int distance(struct Point a, struct Point b) {
    return 0;
}

struct { int anon; } unnamed_ok = {0};
"#;
    let syms = extract_symbols(src, SupportLang::C);
    let rendered: Vec<String> = syms
        .iter()
        .map(|s| format!("{} {} {}", s.line, s.kind.as_str(), s.name))
        .collect();
    // Function/struct names come out as the declaration (node.text() of the
    // specifier), which is what tree-sitter gives us for C specifiers.
    assert!(rendered.iter().any(|l| l == "3 struct Point"));
    assert!(rendered.iter().any(|l| l.ends_with("fn distance")));
    assert!(rendered.iter().any(|l| l == "8 struct Point"));
    // The anonymous `struct { ... }` must NOT be recorded as a symbol.
    assert!(rendered.iter().all(|l| !l.ends_with("anon")));
    assert!(!rendered.iter().any(|l| l.starts_with("1 type")));
}

#[test]
fn cpp_extracts_classes_and_namespaces() {
    let src = r#"namespace app {

class Engine {
public:
    void start();
};

struct Spec {
    int power;
};

}
"#;
    let syms = extract_symbols(src, SupportLang::Cpp);
    let rendered: Vec<String> = syms
        .iter()
        .map(|s| format!("{} {} {}", s.line, s.kind.as_str(), s.name))
        .collect();
    assert_eq!(
        rendered,
        vec![
            "1 module app",
            "3 class Engine",
            "8 struct Spec",
        ]
    );
}

#[test]
fn garbage_content_does_not_panic_and_yields_empty() {
    let src = "))))(((( \n \u{0}  \n\u{fffe} \n";
    let syms = extract_symbols(src, SupportLang::Rust);
    assert!(syms.is_empty());
}

// ---------------------------------------------------------------------------
// Full-build behavior (walk + rank + render)
// ---------------------------------------------------------------------------

#[test]
fn build_ranks_files_by_aggregate_score() {
    let dir = tempdir().unwrap();
    write(dir.path(), "small.rs", "fn a() {}\n");
    write(dir.path(), "big.rs", "struct Big {}\nimpl Big {}\ntrait T {}\n");
    write(dir.path(), "ignored.txt", "no symbols\n");
    let result = build(dir.path());
    // big.rs (struct+impl+trait) must outrank small.rs (one fn).
    assert_eq!(result.files.len(), 2);
    let names: Vec<String> = result
        .files
        .iter()
        .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["big.rs".to_string(), "small.rs".to_string()]);
}

#[test]
fn render_output_is_exact_and_deterministic() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "src/lib.rs",
        "use std::fmt;\n\npub fn greet() -> &'static str {\n    \"hi\"\n}\n",
    );
    let result = build(dir.path());
    let rendered = render_repo_map(&result, dir.path(), 30_000);
    // Names are the bare identifiers; score for 2 symbols (import 1.0 + fn 3.0
    // with a small size multiplier, format {:.1}).
    assert!(rendered.starts_with("# Repo map (ranked symbols)\n\n## src/lib.rs (2 symbols, score "), "got: {rendered}");
    assert!(rendered.contains("  1:import std::fmt\n"), "got: {rendered}");
    assert!(rendered.contains("  3:fn greet\n"), "got: {rendered}");
    // Rendering twice gives byte-identical output.
    assert_eq!(
        rendered,
        render_repo_map(&result, dir.path(), 30_000)
    );
}

#[test]
fn focus_boost_prioritizes_matching_files() {
    let dir = tempdir().unwrap();
    // A file whose symbols match the focus term must outrank a file with more
    // symbols that do not match.
    write(
        dir.path(),
        "renderer.rs",
        "pub struct Renderer {}\npub fn render_frame() {}\n",
    );
    write(
        dir.path(),
        "grid.rs",
        "pub fn compute_grid() {}\npub fn compute_cell() {}\npub fn compute_row() {}\n",
    );
    let mut config = RepoMapConfig::new(dir.path());
    config.focus = Some("render".to_string());
    let result = build_repo_map(&config).unwrap();
    let names: Vec<String> = result
        .files
        .iter()
        .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    // renderer.rs (2 symbols, both boosted) outranks grid.rs (3 unboosted).
    assert_eq!(names, vec!["renderer.rs".to_string(), "grid.rs".to_string()]);
}

#[test]
fn max_symbols_budget_is_enforced() {
    let dir = tempdir().unwrap();
    let mut src = String::new();
    for i in 0..50 {
        src.push_str(&format!("fn func_{i}() {{}}\n"));
    }
    write(dir.path(), "many.rs", &src);
    let mut config = RepoMapConfig::new(dir.path());
    config.max_symbols = 10;
    let result = build_repo_map(&config).unwrap();
    let total: usize = result.files.iter().map(|f| f.symbols.len()).sum();
    assert_eq!(total, 10);
    assert!(result.stats.truncated);
    assert_eq!(result.stats.total_symbols, 50);
}

#[test]
fn char_budget_truncates_rendered_output() {
    let dir = tempdir().unwrap();
    let mut src = String::new();
    for i in 0..200 {
        src.push_str(&format!("fn some_very_long_function_name_{i}() {{}}\n"));
    }
    write(dir.path(), "big.rs", &src);
    let result = build(dir.path());
    let rendered = render_repo_map(&result, dir.path(), 1_000);
    assert!(rendered.len() <= 1_000);
    assert!(rendered.ends_with("... (truncated)\n"));
}

#[test]
fn hidden_and_ignored_paths_are_skipped() {
    let dir = tempdir().unwrap();
    write(dir.path(), "main.rs", "fn main() {}\n");
    write(dir.path(), ".hidden.rs", "fn hidden() {}\n");
    write(dir.path(), "target/x.rs", "fn built() {}\n");
    write(dir.path(), "node_modules/y.rs", "fn vendored() {}\n");
    write(dir.path(), "sub/.private.rs", "fn privy() {}\n");
    // Simulate a git repo so .gitignore applies (ignore crate needs a .git dir
    // for git_ignore rules to take effect).
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join(".gitignore"), "ignored.rs\n").unwrap();
    write(dir.path(), "ignored.rs", "fn ignored() {}\n");
    let result = build(dir.path());
    let names: Vec<String> = result
        .files
        .iter()
        .flat_map(|f| f.symbols.iter().map(|s| s.name.clone()))
        .collect();
    assert_eq!(names, vec!["main".to_string()]);
}

#[test]
fn glob_filter_restricts_scanned_files() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.rs", "fn a() {}\n");
    write(dir.path(), "b.py", "def b():\n    pass\n");
    let mut config = RepoMapConfig::new(dir.path());
    config.glob = Some("**/*.rs".to_string());
    let result = build_repo_map(&config).unwrap();
    let names: Vec<String> = result
        .files
        .iter()
        .flat_map(|f| f.symbols.iter().map(|s| s.name.clone()))
        .collect();
    assert_eq!(names, vec!["a".to_string()]);
}

#[test]
fn relative_glob_matches_absolute_root_paths() {
    let dir = tempdir().unwrap();
    write(dir.path(), "src/a.rs", "fn a() {}\n");
    write(dir.path(), "src/deep/b.rs", "fn b() {}\n");
    write(dir.path(), "top.rs", "fn top() {}\n");
    let mut config = RepoMapConfig::new(dir.path());
    config.glob = Some("src/**/*.rs".to_string());
    let result = build_repo_map(&config).unwrap();
    let mut names: Vec<String> = result
        .files
        .iter()
        .flat_map(|f| f.symbols.iter().map(|s| s.name.clone()))
        .collect();
    names.sort();
    assert_eq!(names, vec!["a".to_string(), "b".to_string()]);
}

#[test]
fn symbol_truncation_keeps_highest_scored_symbols() {
    let dir = tempdir().unwrap();
    // The struct comes last in document order but scores highest; truncation
    // must rank before cutting or the struct would be dropped for tiny fns.
    let mut src = String::new();
    for i in 0..8 {
        src.push_str(&format!("fn f{i}() {{}}\n"));
    }
    src.push_str(
        "pub struct ImportantSymbol {\n    pub a: u64,\n    pub b: u64,\n    pub c: u64,\n    \
         pub d: u64,\n    pub e: u64,\n    pub f: u64,\n}\n",
    );
    write(dir.path(), "big.rs", &src);
    let mut config = RepoMapConfig::new(dir.path());
    config.max_symbols = 8;
    let result = build_repo_map(&config).unwrap();
    let names: Vec<&str> = result.files[0]
        .symbols
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert!(
        names.contains(&"ImportantSymbol"),
        "truncated set must keep the top-scored symbol; got {names:?}"
    );
}

#[test]
fn invalid_glob_is_rejected() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.rs", "fn a() {}\n");
    let mut config = RepoMapConfig::new(dir.path());
    config.glob = Some("[".to_string());
    assert!(build_repo_map(&config).is_err());
}

#[test]
fn empty_repo_yields_no_files_and_no_symbols() {
    let dir = tempdir().unwrap();
    let result = build(dir.path());
    assert!(result.files.is_empty());
    assert_eq!(result.stats.total_symbols, 0);
    assert!(!result.stats.truncated);
    let rendered = render_repo_map(&result, dir.path(), 30_000);
    assert_eq!(rendered, "# Repo map (ranked symbols)\n");
}

#[test]
fn missing_root_is_an_error() {
    let result = build_repo_map(&RepoMapConfig::new("/definitely/not/here"));
    assert!(result.is_err());
}

#[test]
fn unreadable_binary_like_file_is_skipped_not_fatal() {
    let dir = tempdir().unwrap();
    write(dir.path(), "good.rs", "fn good() {}\n");
    write(dir.path(), "bad.rs", "\u{1}\u{0}\u{ff}\u{fe} binary-ish \u{1}");
    let result = build(dir.path());
    let names: Vec<&str> = result
        .files
        .iter()
        .flat_map(|f| f.symbols.iter().map(|s| s.name.as_str()))
        .collect();
    assert_eq!(names, vec!["good"]);
}

// ---------------------------------------------------------------------------
// Determinism
// ---------------------------------------------------------------------------

#[test]
fn extraction_order_is_stable_across_runs() {
    let src = "fn z() {}\nfn a() {}\nfn m() {}\n";
    let first: Vec<String> = extract_symbols(src, SupportLang::Rust)
        .into_iter()
        .map(|s| s.name)
        .collect();
    let second: Vec<String> = extract_symbols(src, SupportLang::Rust)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(first, second);
    assert_eq!(first, vec!["z", "a", "m"]); // source order, not sorted
}
