# fusion_code — Competitive Analysis vs Top Coding Agents

> Research date: August 2026 · fusion_code version: 0.77.1

---

## 1. Executive Summary

fusion_code is a technically impressive, RAM-efficient coding agent with genuinely
differentiated features in **memory/RAG**, **swarm orchestration**, **ambient
mode**, and **multi-provider breadth**. It is the **most resource-efficient**
agent in its class by a wide margin (27 MB vs 140–400 MB for competitors).

However, for **production-grade adoption** it has significant gaps in:
benchmark credibility, LSP/semantic code intelligence, onboarding friction,
ecosystem integrations, and public documentation. It is best described today as
an **enthusiast-grade power tool** — exceptional depth for advanced users, but
rough edges that block mainstream production teams.

---

## 2. Feature Comparison Matrix

| Feature | **fusion_code** | **Claude Code** | **OpenCode** | **Codex CLI** | **Aider** |
|---|---|---|---|---|---|
| **RAM (1 session)** | **27 MB** ✅ | 386 MB | 371 MB | 140 MB | ~120 MB |
| **Language** | Rust | TypeScript/Node | Go/TypeScript | Node.js | Python |
| **TUI** | ✅ ratatui (rich) | ✅ basic | ✅ | ❌ | ✅ basic |
| **Desktop GUI** | 🚧 wgpu/Vello (WIP) | ❌ | ❌ | ✅ (macOS/Win) | ❌ |
| **Multi-provider** | ✅ 30+ providers | ❌ Anthropic only | ✅ 75+ | ❌ OpenAI only | ✅ via LiteLLM |
| **Subscription auth** | ✅ Claude Max, ChatGPT Pro, Copilot, Cursor | ✅ Claude Max | ❌ API key only | ✅ ChatGPT Pro | ❌ API key only |
| **MCP support** | ✅ | ✅ (native, flagship) | ✅ | ✅ | ❌ |
| **Local embeddings/RAG** | ✅ MiniLM ONNX in-process | ❌ | ❌ | ❌ | ❌ |
| **Cross-session memory** | ✅ graph-based | ✅ (CLAUDE.md + implicit) | ❌ | ❌ | ❌ |
| **Swarm/multi-agent** | ✅ full DAG orchestration | ❌ | ❌ | ❌ | ❌ |
| **Ambient/background mode** | ✅ implemented | ❌ | ❌ | ❌ | ❌ |
| **Overnight tasks** | ✅ | ❌ | ❌ | ❌ | ❌ |
| **LSP / semantic nav** | ✅ `lsp` tool (opt-in) | ✅ (optional) | ❌ | ❌ | ✅ tree-sitter repo map |
| **Tree-sitter repo map** | ✅ `repo_map` tool (ast-grep) | ❌ | ❌ | ❌ | ✅ |
| **Computer use / GUI automation** | ✅ (macOS AX + screenshots) | ❌ | ❌ | ❌ | ❌ |
| **Git-native workflows** | 🔶 basic | ✅ (PR, branch, commit) | ✅ | ✅ | ✅ atomic commits |
| **Self-correcting loops** | 🔶 soft-interrupt | ❌ | ❌ | ❌ | ✅ (lint+test feedback) |
| **Batch tool calls** | ✅ | ❌ | ❌ | ❌ | ❌ |
| **Web search/fetch** | ✅ | ❌ (via MCP) | ❌ | ❌ | ✅ `/web` |
| **Gmail / email integration** | ✅ | ❌ | ❌ | ❌ | ❌ |
| **iOS app** | 🚧 WIP | ❌ | ❌ | ❌ | ❌ |
| **SDK / Harness API** | ✅ TypeScript SDK | ✅ (official) | ❌ | ✅ | ❌ |
| **Hooks (pre/post tool)** | ✅ | ✅ | ❌ | ❌ | ❌ |
| **SWE-bench score** | ❌ not published | ~80% (SWE-bench Pro) | ❌ not published | strong | top OSS |
| **Windows support** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **macOS support** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Linux support** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Open source** | ✅ MIT | ✅ MIT | ✅ MIT | ✅ MIT | ✅ Apache |
| **Self-update** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Pricing** | Free (BYOM) | Free (BYOM) | Free (BYOM) | ChatGPT Pro | Free (BYOM) |

---

## 3. Where fusion_code Genuinely Leads

### 🥇 RAM Efficiency — No Contest
At **27.8 MB** without embeddings (167 MB with), fusion_code is the only agent built
in Rust with a Tokio daemon model. Competitors run 5–14× more RAM. Critical for
multi-session workflows and server deployment.
> Source: README benchmark table, `src/main.rs` jemalloc tuning, glibc
> `mallopt` tuning for long-running servers.

### 🥇 Multi-Provider Breadth (30+ providers)
fusion_code supports more auth/provider paths than any other agent:
- **Subscription OAuth**: Claude Max, ChatGPT Pro, GitHub Copilot, Cursor, Grok Build
- **API key**: Anthropic, Gemini, OpenAI, OpenRouter, Bedrock, DeepInfra, and 20+ OpenAI-compatible endpoints
- **Browser-backed**: ChatGPT (no API key needed)
> Source: `src/cli/provider_init.rs`, `crates/fusion-code-provider-*/`

### 🥇 Swarm / Multi-Agent Orchestration
A full DAG-based swarm system with coordinator, worktree managers, and worker
agents. Supports recursive spawning, parent reparenting, crash recovery via
daemon snapshots, and per-swarm plan versioning.
> Source: `docs/SWARM_ARCHITECTURE.md`, `docs/SWARM_TASK_GRAPH.md`,
> `crates/fusion-code-swarm-core/`

### 🥇 Cross-Session Memory with Local Embeddings
In-process MiniLM (all-MiniLM-L6-v2 via tract ONNX) with a petgraph-based
memory graph. Cascade BFS retrieval, cluster nodes, tag nodes, sidecar LLM
verification — no external vector DB needed.
> Source: `docs/MEMORY_ARCHITECTURE.md`, `crates/fusion-code-embedding/`

### 🥇 Ambient/Background Mode
A fully implemented autonomous background agent that gardens memories, scouts
sessions/git history, and proactively completes tasks — unique in the market.
Safety system with two-tier permission gating.
> Source: `docs/AMBIENT_MODE.md` (Status: Implemented, 2026-08-16)

### 🥇 Batch Tool Calls
Parallel tool execution in a single turn — uniquely efficient for multi-file
reads, reduces round trips, lowers latency.
> Source: `crates/fusion-code-app-core/src/tool/batch.rs`

### 🥇 Computer Use / GUI Automation
macOS accessibility tree (AX), screen capture, keyboard/mouse input — baked in.
Competitors rely on MCP servers for this.
> Source: `crates/fusion-code-app-core/src/tool/computer/`

---

## 4. Where fusion_code Lags for Production Grade

### ❌ Gap 1: No Benchmark Credibility (Critical)
fusion_code has **zero published SWE-bench scores**. Claude Code publishes ~80% on
SWE-bench Pro. Aider is a perennial top OSS performer. Without a number,
production engineering teams cannot justify adoption.

**Evidence**: No benchmark infrastructure in the codebase. No `BENCHMARK.md`.
The `docs/ATTRIBUTION_BENCHMARK.md` and `docs/DISCOVERY_RATE_BENCHMARK.md`
are internal metrics, not industry-standard evals.

---

### ✅ Gap 2: No LSP / Semantic Code Intelligence (closed)
Claude Code has optional LSP (jump-to-definition, type checking, call
hierarchies). Aider uses tree-sitter to build a ranked symbol repo map that
dramatically reduces hallucinations on large codebases.

fusion_code now ships both halves:

- **`repo_map` tool** built on **ast-grep** (tree-sitter): walks the tree
  (respecting .gitignore), extracts ranked symbols (functions, classes,
  structs, traits, imports, ...) across 8 languages (Rust, Python,
  TypeScript, JavaScript, Go, Java, C, C++), and renders a compact
  deterministic map into context (this also closes Gap 8).
- **`lsp` tool** — a real Language Server Protocol client (hand-rolled,
  zero new dependencies, mirroring Claude Code's `ENABLE_LSP_TOOL` design).
  Opt-in via `[lsp] enabled = true` in config.toml (or `FUSION_CODE_LSP_ENABLED=1`);
  off by default so nothing is spawned and no prompt cost is added unless
  configured. Nine operations: go-to-definition, find-references, hover,
  document/workspace symbols, go-to-implementation, and call hierarchy
  (prepare/incoming/outgoing). Language servers run as external child
  processes pooled per (server, workspace) with idle unload, so their memory
  never lands in the fusion_code process. 1-based user coordinates are converted
  to LSP's 0-based wire positions; files over 10 MB are refused with a
  clear fallback to grep/agentgrep.

`agentgrep` (ripgrep-based) remains the text-search workhorse, complemented
by structural symbol awareness (repo_map) and type-aware navigation (lsp).

**Evidence**: `crates/fusion-code-repo-map/` (ast-grep symbol extraction + ranking),
`crates/fusion-code-app-core/src/tool/repo_map.rs` (tool wrapper, registered in
`Registry::base_tools()`); `crates/fusion-code-base/src/lsp/` (framing, client,
pool — 29 tests), `crates/fusion-code-app-core/src/tool/lsp.rs` (tool + 28 tests,
including registry gating and token-cap compliance), and the e2e session
flow `tests/e2e/lsp_session_flow.rs` driving a real fake LSP server over
the wire plus an `#[ignore]`d live rust-analyzer smoke test.

---

### ❌ Gap 3: Weak Git-Native Workflows
Aider auto-commits every change with descriptive messages. Claude Code can
create branches, write commit messages, and open PRs. fusion_code has no built-in
git commit tool — the agent uses bash for git operations, which is fragile and
inconsistent.

**Evidence**: No `git_commit.rs`, `git_pr.rs`, or equivalent in
`crates/fusion-code-app-core/src/tool/`. Git operations go through the generic
`bash.rs` tool.

---

### ❌ Gap 4: No Self-Correction Loop
Aider runs lint + test output as feedback and loops up to 3 times autonomously.
Claude Code has reflection loops. fusion_code's `soft_interrupt` system allows pausing
but there is no **structured test-then-fix loop** built into the agent runtime.

**Evidence**: `crates/fusion-code-base/src/soft_interrupt_store.rs` — interrupt
storage only, no feedback loop. `crates/fusion-code-agent-runtime/` would need a
reflection layer.

---

### ❌ Gap 5: Onboarding / First-Run Friction
Claude Code: `claude` → instantly working with clear provider setup.
Aider: `pip install aider-chat && aider` → works in 60 seconds.

fusion_code: install script → daemon start → provider auth (OAuth flows, multiple
screens) → TUI. The onboarding state graph
(`docs/ONBOARDING_STATE_GRAPH.md`) has 18+ states. First-run experience for
new users without existing Claude/OpenAI subscriptions is confusing.

**Evidence**: `docs/ONBOARDING_STATE_GRAPH.md` (18+ states),
`src/cli/login.rs` (1285 lines of auth logic).

---

### ❌ Gap 6: No Public Documentation Site
fusion_code.sh/docs exists but the `docs/` folder is entirely internal architecture
docs — not user-facing guides. There is no:
- "Getting started" tutorial
- Tool reference page
- Provider setup guides (there's `OAUTH.md` but it's raw)
- API/SDK documentation

Claude Code has `claude.ai/docs`. Aider has `aider.chat/docs` with detailed
how-tos. This is a **critical adoption blocker** for production teams.

---

### ❌ Gap 7: MCP Ecosystem Maturity
Claude Code invented MCP and has the richest ecosystem: GitHub, Jira, Slack,
Postgres, Playwright, Linear, Notion integrations all work natively. Codex CLI
also has first-class MCP.

fusion_code has MCP support (`crates/fusion-code-base/src/mcp/`) but:
- No pre-built MCP server catalog or discovery
- No `fusion_code mcp add <server>` CLI convenience command
- No documentation on setting up MCP servers

**Evidence**: `crates/fusion-code-base/src/mcp/` exists but has no
companion docs in `docs/`.

---

### ❌ Gap 8: Context Window Management — Repo Map (addressed)
For large codebases, Aider's tree-sitter repo map is a killer feature: it
fits a ranked summary of the entire codebase's symbol graph into the context
window, letting the model make correct multi-file edits without seeing all files.

fusion_code now has this via the **`repo_map` tool** (`crates/fusion-code-repo-map/`):
a ranked, budget-capped symbol map the agent can pull on demand — it survives
compaction because it is a tool call, not message history.

fusion_code's compaction (`crates/fusion-code-compaction-core/`) still truncates old
messages but the semantic codebase index is now available on demand instead of
being absent entirely.

**Evidence**: `crates/fusion-code-repo-map/` (ast-grep ranked symbol map),
`crates/fusion-code-app-core/src/tool/repo_map.rs`.

---

### ❌ Gap 9: No CI/CD Integration
Claude Code and Codex CLI run inside GitHub Actions. There is no
`fusion_code run --ci` mode, no headless JSON output format, no exit-code contract
for scripting. Production teams pipe coding agents into CI.

**Evidence**: `src/cli/args.rs` has `--quiet` but no structured output mode.
No CI examples in `docs/`.

---

### ❌ Gap 10: Desktop App is Prototype-Grade
`crates/fusion-code-desktop2/` is a wgpu/Vello GPU-rendered desktop — architecturally
ambitious. But the `docs/DESKTOP2_VISUAL_CHECKLIST.md` (19KB) lists dozens of
unresolved visual items. Cursor's desktop is the gold standard here; fusion_code's
desktop is years behind in UX polish.

---

## 5. Gap Priority Matrix

| Gap | Production Impact | Implementation Effort | Priority |
|---|---|---|---|
| No SWE-bench score | 🔴 Critical (trust/adoption) | Medium (harness + eval infra) | **P0** |
| No user docs site | 🔴 Critical (adoption) | Low–Medium | **P0** |
| LSP (repo map + LSP nav ✅ done) | 🔴 High (code quality on large codebases) | High (LSP client) | **P1** |
| Weak git workflows | 🟠 High (DX) | Low (new tool files) | **P1** |
| No self-correction loop | 🟠 High (task success rate) | Medium | **P1** |
| MCP ecosystem maturity | 🟠 High (integrations) | Medium | **P1** |
| Onboarding friction | 🟡 Medium (first-run conversion) | Medium | **P2** |
| No CI/CD mode | 🟡 Medium (enterprise) | Low | **P2** |
| Desktop polish | 🟢 Low (TUI works well) | Very High | **P3** |

---

## 6. Recommendations

### 🎯 Immediate (1–2 weeks)

1. **Run SWE-bench Verified** — even a single published score on 10% of the
   benchmark gives teams a data point. Use the existing harness API
   (`crates/fusion-code-harness-api/`) to automate eval runs.

2. **Add 3 git tools**: `git_status`, `git_commit`, `git_diff` as first-class
   tools alongside bash. Aider's auto-commit model is beloved; clone it.

3. **Write a 5-page "Getting Started" doc** on fusion_code.sh — provider setup,
   first session, key commands. This alone will unblock 80% of new users.

4. **Add `--output json` flag** to `fusion_code run` for CI scripting. Low effort,
   high enterprise value.

### 🎯 Short-term (1 month)

5. ~~Integrate tree-sitter repo map~~ — **Done**: `repo_map` tool
   (`crates/fusion-code-repo-map/`, ast-grep) outputs a ranked, budget-capped symbol
   graph across 8 languages. Extend language coverage (Ruby, PHP, Kotlin, ...)
   by adding grammars to the curated set and extending the kind tables.

6. **Add self-correction loop** — after bash/test tool calls, if exit code ≠ 0,
   re-inject stderr as a follow-up user message automatically. Cap at 3 loops.

7. **MCP discovery command**: `fusion_code mcp add <server-url>` that writes to
   config and validates the connection. Match Claude Code's DX.

### 🎯 Medium-term (3 months)

8. ~~Optional LSP client~~ — **Done**: hand-rolled LSP client
   (`crates/fusion-code-base/src/lsp/`, zero new deps) exposed as the opt-in `lsp`
   tool (9 operations, off by default, external child processes pooled with
   idle unload). Configure servers per extension under `[lsp.servers]` in
   config.toml, e.g. `".rs" = { command = "rust-analyzer" }`.

9. **Onboarding redesign** — reduce the 18-state graph to 5 states: detect
   provider → auth → first session. Zero-config path should work with any
   OpenAI-compatible key.

10. **Public benchmark page** on fusion_code.sh/bench — track SWE-bench, Terminal-Bench,
    and internal session-success metrics over versions. Transparency builds trust.

---

## Summary Verdict

> fusion_code has the **best architecture** for production-scale multi-agent coding
> (swarm, memory, RAM efficiency, ambient mode) but the **weakest
> discoverability and proof-of-quality** of all major agents. The gap to close
> is not in features — it's in benchmarks, documentation, and the 30 minutes
> after `curl | bash`.

The three moves that would most rapidly accelerate production adoption:
**publish a SWE-bench score**, **wire the repo map into multi-file edit
workflows**, and **write real docs**.
