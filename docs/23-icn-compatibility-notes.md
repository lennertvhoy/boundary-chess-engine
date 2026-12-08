# ICN Compatibility Notes

Date: 2026-06-18

## Scope

This document records the exact HydroChess-compatible ICN subset that BoundaryChessEngine can export and import. It is derived from HydroChess public docs, generated WASM declarations, and black-box probing of the ignored checkout at `external/hydrochess/` (commit `a95aae17a0eb71c2ff2dc30101c42a5ae6cd7727`).

No HydroChess source code was copied into BoundaryChessEngine.

## Accepted ICN examples

Minimal kings-only position:
```text
[Variant "Classical"] w K0,0|k10,10
```

Classical starting position (sparsified):
```text
[Variant "Classical"] w 0/100 1 (8|1) K5,1+|k5,8+|Q4,1|q4,8|R1,1+|R8,1+|r1,8+|r8,8+|B3,1|B6,1|b3,8|b6,8|N2,1|N7,1|n2,8|n7,8
```

A BoundaryChessEngine fixture exported to ICN:
```text
[Variant "Classical"] w R-3,0|Q-3,3|N-2,-2|k0,0|B3,-3|K7,7
```

## Compat fixtures

The current HydroChess compat fixture set lives in `src/fixtures/compat/`:

- `kings-only-sparse.json` — minimal kings-only position.
- `mixed-pieces-sparse.json` — standard pieces, no immediate royal capture.
- `queen-containment-safe-king.json` — queen cage motif, black king safe.
- `rook-sparse-safe-king.json` — rook-only interaction.
- `bishop-sparse-safe-king.json` — bishop-only interaction.
- `knight-sparse-safe-king.json` — knight-only interaction.
- `pawn-sparse-safe-king.json` — pawn-only interaction.
- `rook-bishop-coordination.json` — coordinated rook and bishop.
- `knight-fork-safe-king.json` — knight fork motif with distant target.
- `pawn-advance-black-to-move.json` — black-to-move pawn advance.
- `mixed-endgame-sparse.json` — mixed-piece sparse endgame with a larger window.

All fixtures avoid immediate royal capture, castling, en passant, and promotion.

## Required fields

- **Pieces**: mandatory. Written as `CodeX,Y` or `CodeX,Y+`.
- All other fields are optional with documented defaults.

## Piece encoding

Color is indicated by case:
- Uppercase letter = White
- Lowercase letter = Black

Standard pieces supported by BoundaryChessEngine:
- `K` / `k` = King
- `Q` / `q` = Queen
- `R` / `r` = Rook
- `B` / `b` = Bishop
- `N` / `n` = Knight
- `P` / `p` = Pawn

Multiple pieces are separated by `|`.

## Special rights (`+`)

A trailing `+` grants special rights (castling for royal/rook pieces, double-step for pawns, etc.). BoundaryChessEngine does not track these rights, so export omits `+` and import strips it. This is documented as a limitation.

## Coordinate encoding

Numeric Cartesian coordinates: `x,y`. Examples: `5,1`, `-2,8`, `0,-3`.
This matches BoundaryChessEngine's internal coordinate representation.

## Side-to-move encoding

Single-letter token:
- `w` = White to move
- `b` = Black to move

Defaults to White if omitted.

## Variant / rule metadata

- `[Variant "Classical"]` tag is recognized at the start.
- Clock/move-limit token such as `0/100` is parsed but ignored.
- Fullmove number is parsed but ignored.
- Promotion rules `(8|1)` are parsed but ignored.
- World bounds `left,right,bottom,top` are parsed but ignored.
- Win conditions such as `checkmate` are parsed but ignored.
- En passant squares are rejected with an explicit error.
- Move history tokens containing `>` or `x` are rejected with an explicit error.

## BoundaryChessEngine export subset

The exporter emits only:
- `[Variant "Classical"]` tag.
- Side-to-move token.
- Standard pieces K/Q/R/B/N/P with their coordinates.
- No `+` rights.
- No world bounds, clock, promotion rules, en passant, or move history.

Unsupported features are rejected with explicit errors rather than silently truncated.

## Probe comparison categories

`scripts/hydrochess_bestmove_probe.mjs` classifies each fixture comparison using the most specific category available:

- `agreement` — both engines selected the exact same move.
- `disagreement` — both moves are in the other engine's reported legal-move set, but the moves differ.
- `hydrochess_move_outside_window` — HydroChess's best move is legal on the infinite board but lies outside BoundaryChessEngine's configured finite analysis window.
- `hydrochess_move_unsupported_by_boundarychess` — HydroChess's move is inside BoundaryChessEngine's window but is not in its legal-move set (e.g., royal capture).
- `boundarychess_move_unsupported_by_hydrochess` — BoundaryChessEngine's move is inside the window but is not in HydroChess's legal-move set for the exported ICN.
- `boundary_move_outside_hydrochess_legal_set` — BoundaryChessEngine's move is not in HydroChess's reported legal-move set (used when HydroChess legal moves are unavailable).
- `icn_export_failed` / `hydrochess_rejected_icn` / `cargo_failed` / `interface_unavailable` — infrastructure or interface failures.

These categories are meant to separate evaluation differences from window/rules-subset differences. They are **not** strength evidence.

## BoundaryChessEngine import subset

The importer parses the same subset the exporter emits, plus:
- `+` suffixes are accepted and stripped.
- Clock/fullmove/promotion/bounds/win-condition tokens are accepted and ignored.
- En passant and move history are rejected.

## Known limitations

- Castling, en passant, and promotion are deferred in BoundaryChessEngine; the exported ICN does not encode them.
- HydroChess may treat positions where the side to move can capture the opponent king as an immediate win (royal capture / mate). BoundaryChessEngine rejects king captures as illegal. This produces the legitimate category `hydrochess_move_unsupported_by_boundarychess`.
- BoundaryChessEngine move generation is window-bounded; a move HydroChess considers legal on the infinite board may fall outside BoundaryChessEngine's configured window and be classified as unsupported by BoundaryChessEngine.
- Agreement or disagreement between BoundaryChessEngine and HydroChess on these fixtures does not prove that either engine is stronger. The probe is a black-box compatibility/behavior comparison, not a strength benchmark.

## Verification

Commands used for black-box verification:

```bash
cargo run -q -p infinite-chess-cli -- export-icn src/fixtures/example-containment.json --json
cargo run -q -p infinite-chess-cli -- import-icn '[Variant "Classical"] w K0,0|k10,10' --json
node scripts/hydrochess_bestmove_probe.mjs --fixture src/fixtures/compat/kings-only-sparse.json
```

Batch probe all compat fixtures:

```bash
node scripts/hydrochess_bestmove_probe.mjs --batch src/fixtures/compat --json
node scripts/hydrochess_bestmove_probe.mjs --batch src/fixtures/compat --markdown
```
## Bounded perft

A window-bounded perft command is available for sanity-checking the generator:

```bash
cargo run -q -p infinite-chess-cli -- perft --fixture src/fixtures/compat/kings-only-sparse.json --depth 1 --window 8
```

This counts nodes, captures, and checks inside the configured window. It is **not** full Infinite Chess perft: sliders stop at the window edge and castling/en passant/promotion are not implemented.

## Legal-set comparison

Compare BoundaryChessEngine and HydroChess legal-move sets for a batch:

```bash
node scripts/hydrochess_legalset_compare.mjs --batch src/fixtures/compat --window 8 --json
node scripts/hydrochess_legalset_compare.mjs --batch src/fixtures/compat --window 8 --markdown
```

Output includes intersection count, Boundary-only count, HydroChess-only count, and HydroChess-only moves split into inside/outside BoundaryChessEngine's window. Moves outside the window are expected; moves inside the window may indicate a rules-subset gap.

## Disagreement adjudication

Run repeat-stabilized probes plus legal-set comparison and classify disagreements:

```bash
node scripts/hydrochess_adjudicate.mjs --batch src/fixtures/compat --window 8 --budget 100 --repeat 5 --json
node scripts/hydrochess_adjudicate.mjs --batch src/fixtures/compat --window 8 --budget 100 --repeat 5 --markdown
```

Adjudication categories:

- `probe_nondeterminism` — HydroChess changes its own move across repeats.
- `window_boundary_difference` — HydroChess's best move is outside BoundaryChessEngine's window.
- `boundary_rules_gap` — HydroChess's move is inside the window but missing from BoundaryChessEngine's legal set.
- `hydrochess_rules_difference` — BoundaryChessEngine's move is inside the window but missing from HydroChess's legal set.
- `evaluation_disagreement_likely` — both moves are legal in both sets; difference is likely search/evaluation.
- `not_a_disagreement` — both engines selected the same move.
- `unknown_needs_manual_review` — infrastructure or unhandled cases.
