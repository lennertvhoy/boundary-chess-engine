# HydroChess Interface Notes

Date: 2026-06-18

## External Setup Result

VERIFIED: `scripts/setup_hydrochess_reference.sh` cloned or updated HydroChess under ignored path `external/hydrochess/`.

VERIFIED: HydroChess reference commit used in this slice:

`a95aae17a0eb71c2ff2dc30101c42a5ae6cd7727`

VERIFIED: `external/` is ignored by Git.

VERIFIED setup outcomes after installing `wasm-pack` and fixing the setup script to run HydroChess commands from `external/hydrochess/`:

- `rustup target add wasm32-unknown-unknown`: OK
- `wasm-pack build --target web --out-dir pkg`: OK
- `cargo test --lib`: OK

## Public Interface Discovery

VERIFIED from HydroChess public README:

- HydroChess exposes a JavaScript/WASM API.
- The documented setup path is `wasm-pack build --target web`.
- The documented position constructor is `Engine.from_icn(icnString, engineConfig)`.
- The documented best-move call is `engine.get_best_move()`.
- The documented legal-move call is `engine.get_legal_moves_js()`.
- The documented best-move result contains `from`, `to`, optional `promotion`, `eval`, and `depth`.

VERIFIED from HydroChess public docs:

- A native SPRT binary exists for comparing HydroChess versions.
- Utility docs mention `eval_icn`, `helpmate_solver`, `sprt`, `spsa`, and a standard 8x8 `uci` bridge.

UNKNOWN: This slice did not verify a stable native HydroChess CLI that accepts a generic Infinite Chess ICN position and prints a best move. The public README's primary best-move interface is WASM/JavaScript.

## Can HydroChess Be Built Locally?

VERIFIED:

- Rust library tests pass locally from the ignored external checkout.
- The documented WASM build passes locally after installing `wasm-pack 0.15.0`.
- Generated ignored artifacts exist under `external/hydrochess/pkg/`.
- Node can import `external/hydrochess/pkg/hydrochess_wasm.js` and see exported `Engine` plus the default initializer.

Rebuild command:

```bash
bash scripts/setup_hydrochess_reference.sh
```

Expected script behavior: re-run `wasm-pack build --target web --out-dir pkg` inside `external/hydrochess/` and keep generated artifacts ignored.

## Position and Move Compatibility

VERIFIED: BoundaryChessEngine fixtures are JSON files under `src/fixtures/`.

VERIFIED: BoundaryChessEngine CLI can return JSON best-move output, for example:

```bash
cargo run -q -p infinite-chess-cli -- search src/fixtures/example-containment.json --depth 1 --window 4 --move-cap 50 --json
```

VERIFIED: BoundaryChessEngine now has a conservative fixture-to-ICN exporter and round-trip importer for a standard-piece subset. See `crates/infinite-chess-core/src/icn.rs`, `docs/23-icn-compatibility-notes.md`, and the `export-icn` / `import-icn` CLI commands.

VERIFIED for the supported subset: coordinates, color, piece type, and side-to-move are preserved through fixture → ICN → HydroChess → `get_best_move()`.

INFERRED: Castling, en passant, promotion, and special-rights (`+`) encoding remain deferred in BoundaryChessEngine, so positions relying on those rules are explicitly rejected by the exporter rather than silently misencoded.

PARTIALLY VERIFIED: Coordinate moves are structurally comparable once both engines are using the same position representation: BoundaryChessEngine emits `{from: {x,y}, to: {x,y}}`; HydroChess returns `from` and `to` coordinate strings. Promotion and variant-specific moves remain unverified.

## Probe Script

Added:

```bash
scripts/hydrochess_bestmove_probe.mjs
```

Current behavior:

- Runs BoundaryChessEngine on one fixture and emits a JSON best-move envelope.
- Calls BoundaryChessEngine `export-icn` to produce a HydroChess-compatible ICN string.
- Initializes HydroChess WASM from ignored artifacts under `external/hydrochess/pkg/`.
- Calls `Engine.from_icn(icnString, {})`, `engine.get_best_move_with_time(ms)`, and `engine.get_legal_moves_js()`.
- Calls BoundaryChessEngine search on the same fixture.
- Emits JSON comparing both moves and classifies the result.
- Accepts `--repeat N` to call HydroChess multiple times and report majority move, instability count, and a `nondeterministic` flag.

Categories:

- `agreement`
- `disagreement`
- `hydrochess_move_unsupported_by_boundarychess`
- `boundarychess_move_unsupported_by_hydrochess`
- `hydrochess_rejected_icn`
- `icn_export_failed`
- `bounded_unknown`
- `interface_unavailable`

VERIFIED commands:

```bash
node scripts/hydrochess_bestmove_probe.mjs --fixture src/fixtures/compat/kings-only-sparse.json
node scripts/hydrochess_bestmove_probe.mjs --fixture src/fixtures/compat/mixed-pieces-sparse.json
node scripts/hydrochess_bestmove_probe.mjs --fixture src/fixtures/compat/queen-containment-safe-king.json
node scripts/hydrochess_bestmove_probe.mjs --batch src/fixtures/compat --budget 100 --repeat 5 --json
```

VERIFIED result categories:

- `agreement` on `src/fixtures/compat/kings-only-sparse.json`.
- `disagreement` on richer fixtures such as `mixed-pieces-sparse.json` and `queen-containment-safe-king.json`.
- Nondeterministic HydroChess best moves on `kings-only-sparse.json`, `mixed-endgame-sparse.json`, and `mixed-pieces-sparse.json` at 100 ms.

Reason: fixture-to-ICN export is now verified for the supported subset; differences in best-move selection are expected because the two engines use different evaluators and search budgets.

## Legal-Set Comparison Script

Added:

```bash
scripts/hydrochess_legalset_compare.mjs
```

Current behavior:

- Exports each fixture to ICN and loads it in HydroChess.
- Calls `get_legal_moves_js()` on HydroChess and `legal-moves` on BoundaryChessEngine.
- Normalizes both move lists and computes intersection, Boundary-only, HydroChess-only, and in/out-of-window splits.
- Emits JSON or Markdown with per-fixture tables.

This separates expected window-boundary differences from potential rules-subset gaps.

## Disagreement Adjudication Script

Added:

```bash
scripts/hydrochess_adjudicate.mjs
```

Current behavior:

- Runs the repeat probe and the legal-set comparison for a fixture batch.
- Classifies each fixture as `evaluation_disagreement_likely`, `window_boundary_difference`, `boundary_rules_gap`, `hydrochess_rules_difference`, `probe_nondeterminism`, `not_a_disagreement`, or `unknown_needs_manual_review`.
- Emits JSON and Markdown summaries.

## Shortest Path To Black-Box Comparison

1. ✅ Add a verified `BoundaryChessEngine fixture JSON -> ICN` exporter.
2. ✅ Add tests that round-trip at least one fixture through the ICN exporter/importer.
3. ✅ Run `scripts/hydrochess_bestmove_probe.mjs --fixture <fixture>` without manually supplying ICN.
4. ✅ Expand to a small compat fixture set.
5. ✅ Normalize move-coordinate conventions and add legal-set overlap checks.
6. ✅ Add disagreement adjudication to separate rules-subset differences from evaluation differences.
7. Expand the fixture set and stabilize nondeterministic probes before any match-style comparison.

## Current Blockers

- ✅ ICN export/import is implemented for a conservative standard-piece subset.
- ✅ Bounded perft and legal-set comparison are implemented.
- Full classical legal move generation/perft is still missing for BoundaryChessEngine.
- HydroChess build artifacts are intentionally ignored and not committed.
- HydroChess 100 ms search is nondeterministic on several fixtures, so exact adjudication counts vary between runs.
- Match-style comparison remains blocked until full legality is proven or positions are explicitly restricted to the supported subset.

## Operational Benchmark Protocol

Future benchmark rows must include:

- fixture or ICN identifier;
- side to move;
- HydroChess commit;
- BoundaryChessEngine commit;
- exact time/node/depth budget and repeat count;
- raw best move from each engine;
- category from `agreement`, `disagreement`, `hydrochess_move_unsupported_by_boundarychess`, `boundarychess_move_unsupported_by_hydrochess`, `bounded_unknown`, or `interface_unavailable`;
- adjudication category from `evaluation_disagreement_likely`, `window_boundary_difference`, `boundary_rules_gap`, `hydrochess_rules_difference`, `probe_nondeterminism`, or `not_a_disagreement`;
- notes on legality or interface failures.

Do not report Elo, match win/loss, or "beat HydroChess" language until match compatibility and repeated black-box testing are complete.
