#!/usr/bin/env bash
set -euo pipefail

# Run Terminal-Bench through Harbor with fusion_code using Opus 4.8.
# Default route is OpenRouter (anthropic/claude-opus-4.8) since native Claude
# OAuth may be unavailable. Override with FUSION_CODE_TB_MODEL / env vars.

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)
DEFAULT_BINARY_DIR=${FUSION_CODE_HARBOR_BINARY_DIR:-/tmp/fusion-code-compat-dist}
DEFAULT_BINARY_PATH=${FUSION_CODE_HARBOR_BINARY:-$DEFAULT_BINARY_DIR/fusion-code-linux-x86_64.bin}
DEFAULT_MODEL=${FUSION_CODE_TB_MODEL:-anthropic-api/claude-opus-4-8}
DEFAULT_PATH=${FUSION_CODE_TB_PATH:-/tmp/terminal-bench-2.1}

have_model=0
have_agent_import=0
have_task_source=0

for arg in "$@"; do
  case "$arg" in
    --model|-m)
      have_model=1
      ;;
    --agent-import-path)
      have_agent_import=1
      ;;
    --path|-p|--dataset|-d|--task|-t)
      have_task_source=1
      ;;
  esac
done

if [[ ! -x "$DEFAULT_BINARY_PATH" ]]; then
  echo "Building Linux-compatible fusion_code binary into $DEFAULT_BINARY_DIR" >&2
  "$REPO_ROOT/scripts/build_linux_compat.sh" "$DEFAULT_BINARY_DIR"
fi

# Resolve provider keys from fusion_code's env files if not already set.
if [[ -z "${OPENROUTER_API_KEY:-}" ]]; then
  OR_ENV=${FUSION_CODE_HARBOR_OPENROUTER_ENV:-$HOME/.config/fusion_code/openrouter.env}
  if [[ -f "$OR_ENV" ]]; then
    export FUSION_CODE_HARBOR_OPENROUTER_ENV="$OR_ENV"
  fi
fi
if [[ -z "${ANTHROPIC_API_KEY:-}" ]]; then
  ANT_ENV=${FUSION_CODE_HARBOR_ANTHROPIC_ENV:-$HOME/.config/fusion_code/anthropic.env}
  if [[ -f "$ANT_ENV" ]]; then
    export FUSION_CODE_HARBOR_ANTHROPIC_ENV="$ANT_ENV"
  fi
fi

export PYTHONPATH="$REPO_ROOT/scripts${PYTHONPATH:+:$PYTHONPATH}"
export FUSION_CODE_HARBOR_BINARY="$DEFAULT_BINARY_PATH"
export FUSION_CODE_ANTHROPIC_REASONING_EFFORT=${FUSION_CODE_ANTHROPIC_REASONING_EFFORT:-high}
export FUSION_CODE_NO_TELEMETRY=${FUSION_CODE_NO_TELEMETRY:-1}

HARBOR_BIN=${FUSION_CODE_HARBOR_BIN:-harbor}

cmd=($HARBOR_BIN run)
if [[ $have_task_source -eq 0 ]]; then
  cmd+=(--path "$DEFAULT_PATH")
fi
if [[ $have_agent_import -eq 0 ]]; then
  cmd+=(--agent-import-path fusion_code_harbor_claude_agent:Fusion_codeClaudeHarborAgent)
fi
if [[ $have_model -eq 0 ]]; then
  cmd+=(--model "$DEFAULT_MODEL")
fi
cmd+=("$@")

{
  echo "Running Harbor with fusion_code Opus 4.8 adapter"
  echo "  binary: $FUSION_CODE_HARBOR_BINARY"
  echo "  model:  ${DEFAULT_MODEL}"
} >&2

exec "${cmd[@]}"
