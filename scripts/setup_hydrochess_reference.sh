#!/usr/bin/env bash
# Set up HydroChess as an ignored external black-box reference.
set -u

REPO_URL="https://github.com/FirePlank/infinite-chess-engine"
PROJECT_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
EXTERNAL_ROOT="$PROJECT_ROOT/external"
HYDRO_DIR="$EXTERNAL_ROOT/hydrochess"
REPORT="$HYDRO_DIR/boundarychess-reference-report.md"

mkdir -p "$EXTERNAL_ROOT"

log() {
  printf '%s\n' "$*"
}

run_and_capture() {
  local label="$1"
  local cwd="$2"
  shift 2
  local out="$HYDRO_DIR/${label}.log"
  local err="$HYDRO_DIR/${label}.stderr"

  log "RUN $label in $cwd: $*"
  {
    printf '\n## %s\n\n' "$label"
    printf 'Working directory: `%s`\n\n' "$cwd"
    printf 'Command: `%s`\n\n' "$*"
  } >>"$REPORT"

  local rc=0
  if (cd "$cwd" && "$@") >"$out" 2>"$err"; then
    log "OK $label"
    {
      printf 'Result: OK\n'
      printf 'Stdout: `%s`\n' "$(basename "$out")"
      printf 'Stderr: `%s`\n' "$(basename "$err")"
    } >>"$REPORT"
  else
    rc=$?
    log "FAIL $label (exit $rc)"
    {
      printf 'Result: FAIL exit %s\n\n' "$rc"
      printf 'Last stdout lines:\n\n```text\n'
      tail -40 "$out" 2>/dev/null || true
      printf '\n```\n\nLast stderr lines:\n\n```text\n'
      tail -80 "$err" 2>/dev/null || true
      printf '\n```\n'
    } >>"$REPORT"
  fi
}

if [[ ! -d "$HYDRO_DIR/.git" ]]; then
  rm -rf "$HYDRO_DIR"
  log "Cloning $REPO_URL into $HYDRO_DIR"
  if ! git clone "$REPO_URL" "$HYDRO_DIR"; then
    log "FAIL clone"
    exit 1
  fi
else
  log "Updating existing HydroChess checkout in $HYDRO_DIR"
  git -C "$HYDRO_DIR" fetch --prune origin
  git -C "$HYDRO_DIR" checkout main
  git -C "$HYDRO_DIR" pull --ff-only origin main
fi

COMMIT="$(git -C "$HYDRO_DIR" rev-parse HEAD)"
{
  printf '# HydroChess Reference Setup Report\n\n'
  printf 'Repository: `%s`\n\n' "$REPO_URL"
  printf 'Local path: `%s`\n\n' "$HYDRO_DIR"
  printf 'Commit: `%s`\n\n' "$COMMIT"
  printf 'Generated: `%s`\n\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  printf 'Clean-room note: this checkout is under ignored `external/` and must not be committed.\n'
} >"$REPORT"

run_and_capture rustup-target-add "$PROJECT_ROOT" rustup target add wasm32-unknown-unknown

if command -v wasm-pack >/dev/null 2>&1; then
  run_and_capture wasm-pack-build "$HYDRO_DIR" wasm-pack build --target web --out-dir pkg
else
  log "SKIP wasm-pack-build: wasm-pack is not installed"
  {
    printf '\n## wasm-pack-build\n\n'
    printf 'Command: `wasm-pack build --target web --out-dir pkg`\n\n'
    printf 'Result: SKIPPED because `wasm-pack` is not installed.\n'
  } >>"$REPORT"
fi

run_and_capture cargo-test-lib "$HYDRO_DIR" cargo test --lib

log "HydroChess commit: $COMMIT"
log "Report: $REPORT"
