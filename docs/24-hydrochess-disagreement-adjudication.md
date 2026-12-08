# HydroChess Disagreement Adjudication — NA-015

Date: 2026-06-18

## Purpose

BoundaryChessEngine and HydroChess sometimes select different moves on the same position. NA-015 adds tools that classify each disagreement so we do not silently confuse evaluation differences with rules-subset differences or window-boundary differences.

This document describes the adjudication method, the scripts, the categories, and the first results. It does **not** claim BoundaryChessEngine beats HydroChess, humans, or any engine.

## Scripts

- `scripts/hydrochess_bestmove_probe.mjs` — probe HydroChess for a best move and compare it with BoundaryChessEngine's search best move.
- `scripts/hydrochess_legalset_compare.mjs` — compare the two engines' legal-move sets for a batch of fixtures.
- `scripts/hydrochess_adjudicate.mjs` — run the probe with repeat stabilization and the legal-set comparison, then classify each fixture.

All scripts are black-box: they call HydroChess only through its documented WASM/JS API and never copy HydroChess source.

## Repeat stabilization

HydroChess's 100 ms search is nondeterministic on some positions. The probe now accepts `--repeat N` and records:

- every move returned across repeats;
- the majority move;
- the instability count (non-majority moves);
- a `nondeterministic` flag.

If a fixture is flagged nondeterministic, its disagreement should not be treated as stable evidence until the budget or repeat count is increased.

## Adjudication categories

`scripts/hydrochess_adjudicate.mjs` classifies each fixture using the most specific category available:

- `probe_nondeterminism` — HydroChess changes its own move across repeats.
- `window_boundary_difference` — HydroChess's best move is outside BoundaryChessEngine's configured finite window.
- `boundary_rules_gap` — HydroChess's move is inside the window but is missing from BoundaryChessEngine's legal-move set.
- `hydrochess_rules_difference` — BoundaryChessEngine's move is inside the window but is missing from HydroChess's legal-move set.
- `evaluation_disagreement_likely` — both best moves appear legal in both engines' move sets, so the difference is likely search/evaluation.
- `not_a_disagreement` — both engines selected the same move.
- `unknown_needs_manual_review` — infrastructure or unhandled cases.

## Window vs. legality

BoundaryChessEngine uses a finite analysis window. HydroChess generates legal moves on the infinite board. Therefore:

- HydroChess-only moves that fall outside the window are expected and are **not** counted as BoundaryChessEngine bugs.
- HydroChess-only moves that fall **inside** the window are the only moves that can indicate a BoundaryChessEngine rules gap.

The legal-set comparison script reports `hydrochess_only_inside_window_count` for this purpose.

## First results

Settings: `src/fixtures/compat`, window radius 8, HydroChess budget 100 ms, 5 repeats.

| Adjudication | Count |
|---|---|
| evaluation_disagreement_likely | 8 |
| probe_nondeterminism | 1 |
| hydrochess_rules_difference | 1 |
| not_a_disagreement | 1 |
| window_boundary_difference | 0 |
| boundary_rules_gap | 0 |

Key findings:

1. **No window-boundary disagreements.** HydroChess's selected best move always lies inside BoundaryChessEngine's configured window for this fixture set.
2. **No BoundaryChessEngine rules gaps inside the window.** Every HydroChess best move that is inside the window is also in BoundaryChessEngine's legal set.
3. **One HydroChess rules difference.** On `rook-sparse-safe-king.json`, BoundaryChessEngine selects a rook slide that HydroChess does not list as legal. The legal-set comparison suggests HydroChess bounds that rook ray differently for this sparse board.
4. **Three fixtures are probe-nondeterministic.** `kings-only-sparse`, `mixed-endgame-sparse`, and `mixed-pieces-sparse` show HydroChess changing its move across 5 repeats at 100 ms.
5. **Six fixtures show likely evaluation disagreement.** Both engines' best moves are legal in both move sets, so the difference is likely search/evaluation, not rules.

## Bounded perft

A window-bounded perft command was added to the CLI for sanity-checking the generator:

```bash
cargo run -q -p infinite-chess-cli -- perft --fixture src/fixtures/compat/kings-only-sparse.json --depth 1 --window 8
```

This is **not** full Infinite Chess perft; it validates the current window-bounded generator only. Sliders stop at the window edge, and deferred rules (castling, en passant, promotion) are not implemented.

## What this proves and does not prove

- Proves: disagreement is now classifiable into rule/move-set causes vs. evaluation causes.
- Proves: HydroChess's 100 ms search is nondeterministic on several fixtures.
- Does not prove: BoundaryChessEngine is better or worse at chess. Evaluation disagreements only show different preferences, not objective correctness.
- Does not prove: full rule parity. The fixtures avoid castling, en passant, and promotion.
