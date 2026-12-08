# ICE-024A — Data-Driven Evaluation Foundation and Overnight Compute

Date: 2026-06-18

## Goal

Lay the groundwork for learned evaluation functions in BoundaryChessEngine and
launch a bounded overnight compute job that produces the first engine-generated
training dataset, a baseline linear model, and comparison reports against the
hand-crafted evaluator and HydroChess's finite-standard legal move set.

This is a research infrastructure slice. It does **not** claim that the learned
evaluator beats the hand-crafted evaluator, HydroChess, humans, or any other
engine.

## What Changed

### Rust core

- `crates/infinite-chess-core/src/features.rs` — stable 40-dimensional static
  feature extractor (`extract_features`, `FeatureVector`, `FEATURE_NAMES`).
- `crates/infinite-chess-core/src/dataset.rs` — deterministic dataset generator
  that emits train/val JSONL and a manifest from fixtures, search results, and
  optional self-play.
- `crates/infinite-chess-core/src/learned_eval.rs` — loads a JSON model and
  scores feature vectors; `LearnedEvaluator::score_position` can be called from
  search glue in future slices.
- `crates/infinite-chess-core/src/icn.rs` — added
  `export_game_state_to_icn` and `IcnExportOptions::game_state_aware()` so
  castling rights, en-passant targets, and pawn double-step/promotion tokens are
  preserved when exporting `FiniteStandard` fixtures to HydroChess.

### CLI

New commands in `crates/infinite-chess-cli/src/main.rs`:

- `features-export` — export 40-feature vectors for every fixture.
- `dataset-generate` — generate train/val datasets from fixtures and self-play.
- `train-evaluator` — invoke `scripts/train_evaluator.py` from the CLI.
- `eval-compare` — compare hand-crafted, material-only, and learned scores for a
  single fixture.
- `hydrochess-legal-align` — batch compare BoundaryChessEngine and HydroChess
  legal-move sets for finite-standard fixtures.
- `export-icn` now accepts `--state-aware` for `GameState` aware export.

### Scripts

- `scripts/hydrochess_legal_align.mjs` — batch legal-set alignment. Treats
  HydroChess as a black box through `Engine.from_icn(...)` and
  `get_legal_moves_js()`. Classifies each fixture as `exact`, `partial`, or
  `blocked`.
- `scripts/train_evaluator.py` — NumPy ridge regression trainer. Exports a JSON
  model consumed by `LearnedEvaluator`. CPU-only because PyTorch is not
  installed for Python 3.14.
- `scripts/overnight_compute.py` — orchestrator that runs dataset generation,
  training, perft, HydroChess alignment, eval-compare, gauntlet, ladder, and
  sweep, bounded by a target stop time.

## Feature Schema

40 static features are extracted per position/side/window. The schema is
versioned (`schema_version: 1`) and stable enough to be used as a leaf-evaluator
input.

| # | Name | Description |
|---|------|-------------|
| 0 | `side_white` | One-hot side to move. |
| 1 | `side_black` | One-hot side to move. |
| 2–6 | `material_balance_*` | Pawn/knight/bishop/rook/queen balance (side − opponent). |
| 7–15 | `*_count` | Piece counts for side and opponent. |
| 16 | `total_material_balance` | Sum of piece values for side − opponent. |
| 17–18 | `mobility_*` | Pseudo-legal move counts. |
| 19–22 | `king_safety_*` | Safe adjacent king squares and direct king attackers. |
| 23–26 | `attacked_pieces_*` / `undefended_attacked_pieces_*` | Tactical flags. |
| 27–28 | `static_exchange_*_gains` | Approximate SEE gains. |
| 29–33 | `topology_*` | King safe-region topology signals. |
| 34 | `king_distance` | Chebyshev distance between kings. |
| 35–36 | `window_radius` / `window_area` | Analysis window geometry. |
| 37 | `finite_standard_flag` | Whether the position uses full finite-standard rules. |

Features are intentionally cheap: no search, no iterative topology beyond the
configured window.

## Dataset Pipeline

`DatasetGenerator`:

1. Loads every fixture under `--fixtures-dir`.
2. Runs bounded search at each requested depth (`--depths`) to obtain a
   hand-crafted score for the side to move.
3. Optionally plays deterministic self-play from each fixture for
   `--selfplay-plies` plies and records every reached position.
4. Extracts 40 features for each row.
5. Splits rows deterministically into train/val using `--train-fraction` and
   `--seed`.
6. Writes `train.jsonl`, `val.jsonl`, and `manifest.json`.

Labels are synthetic: they come from BoundaryChessEngine's own search and
self-play. No HydroChess internals, no copyrighted game databases, and no
human-community data are used.

## Baseline Learned Evaluator

`scripts/train_evaluator.py` fits a linear ridge-regression model to predict the
search-derived score from the 40 features. It exports:

```json
{
  "schema_version": 1,
  "model_type": "linear",
  "feature_count": 40,
  "feature_names": [...],
  "weights": [...],
  "bias": ...,
  "metrics": {"train_mse": ..., "val_mse": ..., ...}
}
```

`LearnedEvaluator::from_file` loads the same JSON and computes `dot(weights,
features) + bias`. The hand-crafted evaluator remains the default; the learned
evaluator is selectable only through explicit CLI or future profile wiring.

## HydroChess Finite-Standard Legal Alignment

For every `FiniteStandard` perft fixture:

1. Export the fixture to ICN with `--state-aware` so castling rights, en-passant,
   and promotion tokens are correct.
2. Load the ICN in HydroChess and call `get_legal_moves_js()`.
3. Generate BoundaryChessEngine's legal moves using the full finite-standard
   generator.
4. Compare move sets and classify:
   - `exact` — identical legal sets.
   - `partial` — non-empty intersection, non-empty symmetric difference.
   - `blocked` — HydroChess could not be probed or the fixture uses unsupported
     rules.

Perft fixtures give a strong correctness signal: if both engines agree on the
full legal set, the ICN export and finite-standard generator are aligned for
that position.

## Overnight Compute Plan

`scripts/overnight_compute.py` runs until 07:00 Europe/Brussels 2026-06-19 (or an
explicit `--stop-time` / `--max-seconds`). It executes the following steps in
order, skipping later steps if the stop time is near:

1. Dataset generation (`--depths 1,2`, `--window-radius 8`, `--move-cap 200`,
   self-play 20 plies).
2. Linear ridge regression on the generated dataset.
3. Perft suite over `src/fixtures/perft`.
4. HydroChess legal alignment over `src/fixtures/perft`.
5. `eval-compare` for every fixture in `src/fixtures` using the trained model.
6. `features-export` for all fixtures.
7. `gauntlet` at depth 2 / window 8 / move cap 200.
8. Fast `ladder` at window 4 / 5 plies / move cap 50.
9. `sweep` across move caps and profiles.

All outputs are written under `<output-dir>/{dataset,models,reports,logs}/`.
The CPU-only NumPy path is used; ROCm/PyTorch availability is logged for audit.

## Validation

- `cargo fmt --all -- --check` passes.
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo test --workspace` passes (117 Rust core tests + 6 CLI smoke tests +
  10 TypeScript tests).
- `npm test` and `npm run typecheck` pass.
- `cargo run -q -p infinite-chess-cli -- perft-suite --fixtures-dir src/fixtures/perft --json` passes 5/5.
- `cargo run -q -p infinite-chess-cli -- hydrochess-legal-align --fixtures-dir src/fixtures/perft --json` produces exact/partial/blocked classifications.
- `cargo run -q -p infinite-chess-cli -- dataset-generate ... --depths 1` followed by
  `train-evaluator` and `eval-compare` produces a valid linear model and scores.

## Known Limits and Next Steps

- The learned evaluator is a linear baseline trained on the engine's own
  search-derived targets; it may inherit search biases and has not been proven
  to improve ladder/gauntlet results.
- HydroChess alignment treats HydroChess as a black box; partial/blocked matches
  are documented as HydroChess behavior, not BoundaryChessEngine bugs.
- Full legal move generation remains `FiniteStandard` only; `InfiniteResearch`
  positions use window-bounded pseudo-legal features.
- No live-site automation, no rated-play automation, no community data use.
- Promotion to the learned evaluator as a default search evaluator is gated on
  bounded ladder/gauntlet improvement without >2× leaf-cost increase.
