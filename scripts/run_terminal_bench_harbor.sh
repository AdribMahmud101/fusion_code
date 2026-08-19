#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)
DEFAULT_BINARY_DIR=${FUSION_CODE_HARBOR_BINARY_DIR:-/tmp/fusion-code-compat-dist}
DEFAULT_BINARY_PATH=${FUSION_CODE_HARBOR_BINARY:-$DEFAULT_BINARY_DIR/fusion-code-linux-x86_64}
DEFAULT_MODEL=${FUSION_CODE_TB_MODEL:-openai/gpt-5.4}
DEFAULT_PATH=${FUSION_CODE_TB_PATH:-/tmp/terminal-bench-2}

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

OPENAI_AUTH=${FUSION_CODE_HARBOR_OPENAI_AUTH:-$HOME/.fusion_code/openai-auth.json}
if [[ ! -f "$OPENAI_AUTH" ]]; then
  echo "OpenAI OAuth file not found at $OPENAI_AUTH" >&2
  exit 1
fi

export PYTHONPATH="$REPO_ROOT/scripts${PYTHONPATH:+:$PYTHONPATH}"
export FUSION_CODE_HARBOR_BINARY="$DEFAULT_BINARY_PATH"
export FUSION_CODE_HARBOR_OPENAI_AUTH="$OPENAI_AUTH"
export FUSION_CODE_OPENAI_REASONING_EFFORT=${FUSION_CODE_OPENAI_REASONING_EFFORT:-high}
export FUSION_CODE_OPENAI_SERVICE_TIER=${FUSION_CODE_OPENAI_SERVICE_TIER:-priority}
export FUSION_CODE_NO_TELEMETRY=${FUSION_CODE_NO_TELEMETRY:-1}

HARBOR_BIN=${FUSION_CODE_HARBOR_BIN:-}
if [[ -z "$HARBOR_BIN" ]]; then
  CACHED_HARBOR="$HOME/.cache/uv/archive-v0/qtLT-I4hA5Q9ne5Zq-5cn/bin/harbor"
  if [[ -x "$CACHED_HARBOR" ]]; then
    HARBOR_BIN="$CACHED_HARBOR"
  else
    HARBOR_BIN="uvx --offline harbor"
  fi
fi

cmd=($HARBOR_BIN run)
if [[ $have_task_source -eq 0 ]]; then
  cmd+=(--path "$DEFAULT_PATH")
fi
if [[ $have_agent_import -eq 0 ]]; then
  cmd+=(--agent-import-path fusion_code_harbor_agent:Fusion_codeHarborAgent)
fi
if [[ $have_model -eq 0 ]]; then
  cmd+=(--model "$DEFAULT_MODEL")
fi
cmd+=("$@")

{
  echo "Running Harbor with fusion_code adapter"
  echo "  binary: $FUSION_CODE_HARBOR_BINARY"
  echo "  auth:   $FUSION_CODE_HARBOR_OPENAI_AUTH"
  echo "  model:  ${DEFAULT_MODEL}"
} >&2

exec "${cmd[@]}"
