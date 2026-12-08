#!/usr/bin/env bash
# Overnight ladder/gauntlet/search sweep for BoundaryChessEngine.
# Designed for local CPU with nice + timeout. Azure path mirrors this script.
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$PROJECT_ROOT"

RUN_DIR="${1:-runs/overnight-$(date +%Y%m%d-%H%M%S)}"
FIXTURES_DIR="${FIXTURES_DIR:-src/fixtures}"
SELECTED_FIXTURES_DIR="${RUN_DIR}/selected-fixtures"
mkdir -p "$RUN_DIR" "$SELECTED_FIXTURES_DIR"

log() {
  echo "[$(date -u +%Y-%m-%dT%H:%M:%SZ)] $*" | tee -a "$RUN_DIR/command.log"
}

run_cmd() {
  local name="$1"
  shift
  local out="$RUN_DIR/$name"
  log "START $name: $*"
  local start end rc=0
  start=$(date +%s)
  if "$@" >"$out" 2>"$out.stderr"; then
    :
  else
    rc=$?
  fi
  end=$(date +%s)
  if [[ $rc -eq 0 ]]; then
    log "OK $name in $((end - start))s"
    echo "$name,$((end - start)),ok" >>"$RUN_DIR/timing.csv"
  else
    log "FAIL $name in $((end - start))s (exit $rc)"
    echo "$name,$((end - start)),fail" >>"$RUN_DIR/timing.csv"
    echo "$name,$*" >>"$RUN_DIR/failures.log"
  fi
}

# Build release binary for speed
log "Building release CLI..."
cargo build --release -p infinite-chess-cli
CLI="./target/release/infinite-chess-cli"

# --- 1. Fast baseline ladder (all 24 fixtures) ---
run_cmd ladder-fast-baseline.json \
  "$CLI" ladder --fixtures-dir "$FIXTURES_DIR" --json

# --- 2. Medium ladder sweeps ---
run_cmd ladder-w4-p10-b10000.json \
  "$CLI" ladder --fixtures-dir "$FIXTURES_DIR" --window 4 --max-plies 10 --node-budget 10000 --json

run_cmd ladder-w6-p10-b20000.json \
  "$CLI" ladder --fixtures-dir "$FIXTURES_DIR" --window 6 --max-plies 10 --node-budget 20000 --json

run_cmd ladder-w6-p20-b20000.json \
  "$CLI" ladder --fixtures-dir "$FIXTURES_DIR" --window 6 --max-plies 20 --node-budget 20000 --json

# --- 3. Slow-tier targeted sweeps on fixtures that previously contradicted topology ---
SELECTED=(
  example-containment
  component-split
  rook-sac-cage
  search-falsifier-justified-sac
  search-falsifier-quiet-better-after-reply
  material-vs-containment-tradeoff
  mobility-region-tension
  containment-looking-material-trap
  open-boundary-deep-illusion
  false-positive-hanging-queen
)

for fixture in "${SELECTED[@]}"; do
  if [[ -f "$FIXTURES_DIR/$fixture.json" ]]; then
    cp "$FIXTURES_DIR/$fixture.json" "$SELECTED_FIXTURES_DIR/"
  fi
done

# Window 8, max plies 20, node budget 50000 on selected fixtures (still fast-ish)
run_cmd ladder-selected-w8-p20-b50000.json \
  "$CLI" ladder --fixtures-dir "$SELECTED_FIXTURES_DIR" --window 8 --max-plies 20 --node-budget 50000 --json

# Window 8, max plies 20, node budget 50000, include slow tier on selected fixtures
run_cmd ladder-selected-w8-p20-b50000-slow.json \
  "$CLI" ladder --fixtures-dir "$SELECTED_FIXTURES_DIR" --window 8 --max-plies 20 --node-budget 50000 --include-slow --json

# Symmetric version of the selected slow tier
run_cmd ladder-selected-w8-p20-b50000-slow-symmetric.json \
  "$CLI" ladder --fixtures-dir "$SELECTED_FIXTURES_DIR" --window 8 --max-plies 20 --node-budget 50000 --include-slow --symmetric --json

# --- 4. Gauntlet comparison ---
run_cmd gauntlet-d2-w8-mc200.json \
  "$CLI" gauntlet --fixtures-dir "$FIXTURES_DIR" --depth 2 --window 8 --move-cap 200 --json

# --- 5. Search probes on selected hard fixtures ---
SEARCH_PROBES=(
  example-containment
  component-split
  rook-sac-cage
  search-falsifier-justified-sac
  search-falsifier-quiet-better-after-reply
  material-vs-containment-tradeoff
  mobility-region-tension
)

for fixture in "${SEARCH_PROBES[@]}"; do
  if [[ -f "$FIXTURES_DIR/$fixture.json" ]]; then
    run_cmd "search-$fixture-d2-w8-mc200.json" \
      "$CLI" search "$FIXTURES_DIR/$fixture.json" --depth 2 --window 8 --move-cap 200 --json

    run_cmd "search-$fixture-id3-w8-mc200-b50000.json" \
      "$CLI" search "$FIXTURES_DIR/$fixture.json" --max-depth 3 --window 8 --move-cap 200 --node-budget 50000 --json
  fi
done

# --- 6. Profile vs profile match probes on key fixtures ---
PROFILES=(material_only_depth1 topology_depth1 combined_depth2 combined_depth2_q)
MATCH_FIXTURES=(example-containment rook-sac-cage material-vs-containment-tradeoff)
for fixture in "${MATCH_FIXTURES[@]}"; do
  if [[ -f "$FIXTURES_DIR/$fixture.json" ]]; then
    for white in "${PROFILES[@]}"; do
      for black in "${PROFILES[@]}"; do
        run_cmd "match-$fixture-${white}-vs-${black}.json" \
          "$CLI" match --fixture "$FIXTURES_DIR/$fixture.json" --white "$white" --black "$black" --window 8 --max-plies 20 --node-budget 50000 --json
      done
    done
  fi
done

log "Sweep complete. Run directory: $RUN_DIR"
