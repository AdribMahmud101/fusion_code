#!/usr/bin/env bash
# Uninstall fusion_code binaries and (optionally) all user data.
#
# Default: removes installed binaries, build channels, and the launcher
# symlink, but keeps user data (config, auth, sessions, logs) so a clean
# reinstall picks up where you left off.
#
# Flags:
#   --purge     Also delete ~/.fusion_code (config, auth, sessions, logs, memory).
#   --dry-run   Print what would be removed without deleting anything.
#   --yes       Skip the confirmation prompt.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/AdribMahmud101/fusion_code/master/scripts/uninstall.sh | bash
#   bash scripts/uninstall.sh --purge
set -euo pipefail

info() { printf '\033[1;34m%s\033[0m\n' "$*"; }
warn() { printf '\033[1;33m%s\033[0m\n' "$*"; }
err()  { printf '\033[1;31merror: %s\033[0m\n' "$*" >&2; exit 1; }

PURGE=false
DRY_RUN=false
ASSUME_YES=false

for arg in "$@"; do
  case "$arg" in
    --purge)   PURGE=true ;;
    --dry-run) DRY_RUN=true ;;
    --yes|-y)  ASSUME_YES=true ;;
    --help|-h)
      sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) err "Unknown flag: $arg (supported: --purge, --dry-run, --yes)" ;;
  esac
done

OS="$(uname -s)"
case "$OS" in
  MINGW*|MSYS*|CYGWIN*)
    FUSION_CODE_HOME="${LOCALAPPDATA:?LOCALAPPDATA not set}/fusion_code"
    LAUNCHER_DIR="${FUSION_CODE_INSTALL_DIR:-$LOCALAPPDATA/fusion_code/bin}"
    LAUNCHER="$LAUNCHER_DIR/fusion_code.exe"
    BUILDS_DIR="$FUSION_CODE_HOME/builds"
    USER_DATA_DIR="$FUSION_CODE_HOME"
    ;;
  *)
    FUSION_CODE_HOME="$HOME/.fusion_code"
    LAUNCHER_DIR="${FUSION_CODE_INSTALL_DIR:-$HOME/.local/bin}"
    LAUNCHER="$LAUNCHER_DIR/fusion_code"
    BUILDS_DIR="$FUSION_CODE_HOME/builds"
    USER_DATA_DIR="$FUSION_CODE_HOME"
    ;;
esac

# Collect removal targets.
TARGETS=()
[ -e "$LAUNCHER" ] || [ -L "$LAUNCHER" ] && TARGETS+=("$LAUNCHER (launcher)")
[ -d "$BUILDS_DIR" ] && TARGETS+=("$BUILDS_DIR (installed binaries: stable/current/canary/versions)")
if [ "$OS" = "Darwin" ]; then
  [ -d "$HOME/Applications/Fusion_code.app" ] && TARGETS+=("$HOME/Applications/Fusion_code.app (macOS launcher)")
  [ -d "$HOME/Applications/Fusion_code Notifications.app" ] && TARGETS+=("$HOME/Applications/Fusion_code Notifications.app (notification broker)")
fi
if [ "$PURGE" = true ] && [ -d "$USER_DATA_DIR" ]; then
  TARGETS+=("$USER_DATA_DIR (ALL user data: config, auth, sessions, logs, memory)")
fi

# Compatibility wrapper installed by some setups.
SELFDEV_WRAPPER="$HOME/.local/bin/selfdev"
if [ -f "$SELFDEV_WRAPPER" ] && grep -q "fusion_code" "$SELFDEV_WRAPPER" 2>/dev/null; then
  TARGETS+=("$SELFDEV_WRAPPER (selfdev wrapper)")
fi

if [ ${#TARGETS[@]} -eq 0 ]; then
  info "Nothing to uninstall: no fusion_code installation found."
  exit 0
fi

info "The following will be removed:"
for t in "${TARGETS[@]}"; do
  printf '  - %s\n' "$t"
done
if [ "$PURGE" = false ]; then
  warn "User data in $USER_DATA_DIR is kept (config, auth, sessions, logs)."
  warn "Run with --purge for a full wipe."
fi

if [ "$DRY_RUN" = true ]; then
  info "Dry run: nothing was deleted."
  exit 0
fi

if [ "$ASSUME_YES" = false ]; then
  if [ -t 0 ]; then
    printf 'Proceed? [y/N] '
    read -r reply
    case "$reply" in
      y|Y|yes|YES) ;;
      *) info "Aborted."; exit 1 ;;
    esac
  else
    # Piped (curl | bash): require explicit --yes to avoid accidental deletion.
    err "stdin is not a terminal; re-run with --yes to confirm (e.g. curl ... | bash -s -- --yes)"
  fi
fi

# Stop any running fusion_code server so files are not recreated mid-wipe.
if command -v pkill >/dev/null 2>&1; then
  pkill -f 'fusion_code( .*)? serve' 2>/dev/null || true
fi

remove() {
  local path="$1"
  if [ -e "$path" ] || [ -L "$path" ]; then
    rm -rf -- "$path"
    info "Removed $path"
  fi
}

remove "$LAUNCHER"
if [ "$OS" = "Darwin" ]; then
  remove "$HOME/Applications/Fusion_code.app"
  remove "$HOME/Applications/Fusion_code Notifications.app"
fi
if [ "$PURGE" = true ]; then
  remove "$USER_DATA_DIR"
else
  remove "$BUILDS_DIR"
fi
if [ -f "$SELFDEV_WRAPPER" ] && grep -q "fusion_code" "$SELFDEV_WRAPPER" 2>/dev/null; then
  remove "$SELFDEV_WRAPPER"
fi

# On Windows (Git Bash), also remove the launcher dir from the persisted user
# PATH, mirroring what install.sh added. Case- and trailing-slash-insensitive,
# best-effort: a PATH cleanup failure must not fail the uninstall.
case "$OS" in
  MINGW*|MSYS*|CYGWIN*)
    if command -v powershell.exe >/dev/null 2>&1; then
      win_launcher_dir=$(cygpath -w "$LAUNCHER_DIR" 2>/dev/null || echo "$LAUNCHER_DIR")
      _win_path_key() { printf '%s' "$1" | sed 's|[\\/]*$||' | tr '[:upper:]' '[:lower:]'; }
      current_user_path=$(powershell.exe -NoProfile -NonInteractive -Command \
        "[Environment]::GetEnvironmentVariable('Path','User')" 2>/dev/null | tr -d '\r' || true)
      target_key=$(_win_path_key "$win_launcher_dir")
      new_user_path=""
      set -f
      IFS=';'
      for entry in $current_user_path; do
        [ -n "$entry" ] || continue
        [ "$(_win_path_key "$entry")" = "$target_key" ] && continue
        if [ -z "$new_user_path" ]; then new_user_path="$entry"; else new_user_path="$new_user_path;$entry"; fi
      done
      unset IFS
      set +f
      if [ "$new_user_path" != "$current_user_path" ]; then
        if FUSION_CODE_NEW_USER_PATH="$new_user_path" powershell.exe -NoProfile -NonInteractive -Command \
          '[Environment]::SetEnvironmentVariable("Path", $env:FUSION_CODE_NEW_USER_PATH, "User")' >/dev/null 2>&1; then
          info "Removed $win_launcher_dir from your user PATH."
        fi
      fi
    fi
    ;;
esac

info "fusion_code uninstalled."
if [ "$PURGE" = false ]; then
  info "Reinstall with: curl -fsSL https://fusion_code.sh/install | bash"
else
  info "All fusion_code data wiped. Reinstall with: curl -fsSL https://fusion_code.sh/install | bash"
fi
