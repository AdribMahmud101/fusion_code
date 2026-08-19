# Code Intelligence — Optional MCP Integrations

> **Status:** Planned (future additions)
> **Updated:** 2026-08-19
>
> This document records *proposed* integrations, not committed features.
> Nothing here is implemented; the goal is to capture the decision context,
> scope, and acceptance criteria so the work can be picked up deliberately.
>
> **Decision framing for all candidates:** consume as **optional MCP servers**
> that fusion_code agents may call, never vendor into the codebase. Bundling external
> engines would regress fusion_code's core architectural identity — a single small
> Rust binary with in-process, local-first intelligence. fusion_code's existing MCP
> client (`crates/fusion-code-base/src/mcp/`) is the integration point.

## Candidate Landscape (researched 2026-08-19)

| Project | What it does | Language | Verdict |
|---|---|---|---|
| [sem](https://github.com/Ataraxy-Labs/sem) | Entity-level git diff/blame/impact/context; 32 languages; MCP (6 tools); JSON output; `sem setup` swaps `git diff` | Rust | ✅ **Recommended** |
| [arbor](https://github.com/getArbor-dev/arbor) | Deterministic call-graph (calls/imports/inheritance), blast radius, PageRank map, git-diff impact, CI gate; MCP (16 tools) | Rust | ✅ **Recommended** |
| [code-review-graph](https://github.com/tirth8205/code-review-graph) | Tree-sitter code graph + blast-radius / risk-scored PR review; 30+ languages; incremental hooks; GitHub Action | Python | 🟡 Alternative (review-CI focus) |
| [octocode](https://github.com/Muvon/octocode) | Semantic search (embeddings) + graph + optional LSP tools (goto-def, references, hover) via MCP | Rust | 🟡 Optional (LSP only) |
| [difftastic](https://github.com/Wilfred/difftastic) | Structural, syntax-aware diff for human display; no patches, no agent/JSON interface | Rust | ❌ Rejected |
| [diffsitter](https://github.com/afnanenayet/diffsitter) | AST diff + `tree-sitter-mcp` symbol tools; self-declared "not production ready" | Rust | ❌ Rejected |
| [compass](https://github.com/crabbuild/compass) | Knowledge-graph engine: CompassQL, versioned history, semantic diffs; heaviest footprint (VS Code ext, web app) | Rust | ❌ Rejected (overlap) |

---

## 1. sem — Entity-Level Version Control (Recommended)

### Summary

Integrate **sem** as an optional MCP server for entity-level git workflows:
instead of "lines x-y changed", the agent sees "function `blahh` was modified",
plus rename/move detection, cross-file impact, and token-budgeted context.

**Why it fits fusion_code:** single Rust binary (no Python runtime), agent-native by
design (MCP tools `sem_impact`, `sem_context`, `sem_diff`, `sem_entities`,
`sem_blame`, `sem_log`, plus `--format json`), and it directly addresses
Gap 3 (weak git-native workflows) from `docs/COMPETITIVE_ANALYSIS.md`.

**What it adds (non-overlapping):**

| Capability | sem | fusion_code today |
|---|---|---|
| Entity-level diff (function/class granularity, rename/move detection) | ✅ | ❌ (plain `git diff` via bash) |
| Cross-file impact of an entity | ✅ | ❌ (agent greps manually) |
| Token-budgeted context for LLMs (`sem context --budget N`) | ✅ | ❌ |
| Entity blame / evolution through history (`sem log`) | ✅ | ❌ |
| `sem setup` — replaces `git diff` for every caller | ✅ | ❌ |
| GitHub Action for PR entity diffs | ✅ | ❌ (no CI mode, Gap 9) |

**Known caveats:** telemetry on by default (`SEM_NO_TELEMETRY=1` to disable);
name collision with GNU Parallel's `sem` binary.

### Proposed Scope

1. **Docs only (first step):** user guide — install, `sem mcp` registration in
   fusion_code's MCP config, prompt guidance for when to use each tool.
2. **Optional convenience (later):** `fusion_code mcp add` command
   (independently proposed in COMPETITIVE_ANALYSIS.md Gap 7) registers the
   server with one line.
3. **Not in scope:** embedding sem's entity extraction in-process; fusion_code's
   `repo_map` remains the in-binary symbol index.

### Acceptance Criteria (if picked up)

- A fusion_code session can review uncommitted work and the agent calls
  `sem_diff`/`sem_impact`/`sem_context` successfully.
- Zero changes to the fusion_code binary or crate graph for basic usage.
- No RAM/size regression in fusion_code; sem runs as an external process.
- Fallback unchanged: users without sem get today's behavior.

---

## 2. arbor — Deterministic Call-Graph & Blast Radius (Recommended)

### Summary

Integrate **arbor** as an optional MCP server for graph-native code
intelligence: real dependency **edges** (calls, imports, inheritance) that
`repo_map` cannot produce, blast-radius of a change before making it,
git-diff impact, and a CI safety gate.

**Why it fits fusion_code:** deterministic — no embeddings, no LLM, no API keys;
explicit edge confidence and "honest unknown" resolution philosophy matches
fusion_code's local-first determinism. Single Rust binary, fast indexing
(tokio @ 178k LOC in ~1.6s), 16 MCP tools, and every tool response carries
`suggested_next_tool` for agent chaining.

**What it adds (non-overlapping):**

| Capability | arbor | fusion_code today |
|---|---|---|
| Call-graph edges (callers/callees, transitive) | ✅ | ❌ |
| Blast radius before refactoring (`arbor refactor <sym>`) | ✅ | ❌ |
| Git-change impact (`arbor diff`) + CI gate (`arbor check`) | ✅ | ❌ (Gap 9) |
| PageRank-ranked project map (`arbor map`) | ✅ | ~`repo_map` (heuristic scoring, no edges) |
| Architecture overview / security audit / entry points | ✅ | ❌ |

**Known caveats:** young project (153 stars); known open issues (mutual-recursion
PageRank bias, inheritance edges missing, dynamic imports unresolvable);
cache format changes between releases.

### Proposed Scope

1. **Docs only (first step):** user guide — `arbor setup` + `arbor bridge` MCP
   registration in fusion_code's MCP config, recommended agent workflow
   (`get_map` → `search_symbols`/`get_file_graph` → Read).
2. **Optional convenience (later):** `fusion_code mcp add` support.
3. **Not in scope:** in-process reimplementation; `repo_map` stays the default
   symbol path (arbor's `map` is a heavier optional superset).

### Acceptance Criteria (if picked up)

- A fusion_code session can ask "what breaks if I change X" and the agent calls
  `get_blast_radius`/`analyze_impact` successfully.
- Zero changes to the fusion_code binary or crate graph for basic usage.
- No RAM/size regression; arbor runs as an external process.

---

## 3. code-review-graph (CRG) — Review-CI Alternative

Kept as the **alternative** choice when the goal is risk-scored PR review in
CI and token-efficiency on review tasks, at the cost of a Python runtime and
daemon. See original analysis in the "What CRG Adds" / "Acceptance Criteria"
sections below.

### What CRG Adds (non-overlapping value)

| Capability | CRG | fusion_code today |
|---|---|---|
| Blast-radius analysis (callers/dependents/tests of a change) | ✅ | ❌ |
| Risk-scored PR review with token savings panel | ✅ | ❌ |
| Incremental graph updates (hook/watch, re-parse only changed files) | ✅ | ❌ (`repo_map` rebuilds per call) |
| Language surface | 30+ | 8 |
| Custom languages via `languages.toml` (no fork) | ✅ | ❌ |
| GitHub Action for CI review comments | ✅ | ❌ (Gap 9) |

### What CRG Does NOT Solve

- **Gap 2 (LSP navigation) — now shipped.** fusion_code has its own LSP client
  (`crates/fusion-code-base/src/lsp/`) exposed as the opt-in `lsp` tool: 9
  operations (go-to-definition, references, hover, document/workspace
  symbols, implementation, call hierarchy), 1-based→0-based coordinate
  conversion, 10 MB file cap, external child processes pooled per
  (server, workspace) with idle unload, disabled by default
  (`[lsp] enabled = true` or `FUSION_CODE_LSP_ENABLED=1`). CRG remains a static
  code graph and adds nothing on top of the shipped LSP client; its
  blast-radius/PR-review value is orthogonal.

### CRG Proposed Scope

1. **Docs only (first step):** user guide — `pip install code-review-graph`,
   `code-review-graph install`, MCP registration in fusion_code's config.
2. **Optional convenience (later):** `fusion_code mcp add` support.
3. **Not in scope:** parsing CRG's SQLite graph in-process or any runtime
   dependency on Python.

### CRG Acceptance Criteria (if picked up)

- A fusion_code session can run a review prompt and the agent successfully calls
  CRG's MCP tools (`detect_changes`, `get_impact_radius`,
  `get_review_context`).
- Zero changes to the fusion_code binary or crate graph for basic usage.
- No RAM/size regression in fusion_code itself; CRG runs as an external process.
- Documented fallback: users without CRG installed get identical behavior
  today (tool absent, agent falls back to `repo_map` + `agentgrep`).

---

## 4. octocode — Optional LSP Wrapper

**Superseded** by fusion_code's own LSP client: the `lsp` tool
(`[lsp] enabled = true`, servers per extension in config.toml) delivers
go-to-definition, references, hover, symbols, and call hierarchy directly,
with zero extra processes and no embedding-provider dependency. octocode's
`mcp --with-lsp` wrapper would add an MCP hop plus a Voyage/OpenAI/Jina
embedding key for no new capability.

**Recommended stance:** no longer needed. Keep octocode's semantic-search
offering only if users want a remote/embeddings-backed index; the LSP gap it
was evaluated for is closed in-binary.

---

## 5. Rejected Candidates

| Project | Why rejected |
|---|---|
| **difftastic** | Human-facing display tool: no patches, no merges, no JSON/agent interface. The agent already reads plain diffs. |
| **diffsitter** | Self-declared "nowhere close to production ready"; its MCP symbol tools (`list_symbols`, `get_definition`, ...) duplicate what `repo_map` + ast-grep already provide in-process. |
| **compass** | Heaviest footprint (VS Code extension, web app, watch daemons); overlaps arbor/CRG territory (graphs, impact, communities). Versioned graph history is its only distinctive feature — not a current need. |

---

## Overlap To Avoid

fusion_code already ships overlapping primitives; no integration may duplicate them
inside the codebase:

- `repo_map` tool (`crates/fusion-code-repo-map/`) — static symbol extraction/ranking
- `lsp` tool (`crates/fusion-code-base/src/lsp/`) — type-aware navigation via
  external language servers (opt-in)
- Memory graph with local MiniLM embeddings (`crates/fusion-code-embedding/`)
- Built-in MCP **client** support (`crates/fusion-code-base/src/mcp/`)

All candidates are additional MCP servers the agent *may* use, exactly like
any third-party MCP server a user configures today.

## Shared Open Questions

- MCP config discovery: can each tool's `install`/`setup` write config that
  fusion_code reads, or must fusion_code add a config shim (later, with `fusion_code mcp add`)?
- Should `repo_map` gain a "changed files" mode (`focus`-style) to cover
  simple review flows natively, reducing how often these servers are needed?

## Related

- `docs/COMPETITIVE_ANALYSIS.md` — Gap 2 (LSP, partially closed by `repo_map`),
  Gap 3 (git workflows), Gap 7 (MCP maturity), Gap 9 (CI mode)
- `crates/fusion-code-base/src/mcp/` — existing MCP client infrastructure
- `crates/fusion-code-repo-map/` — the in-binary alternative for symbol-level context