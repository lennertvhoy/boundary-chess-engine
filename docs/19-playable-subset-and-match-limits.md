# Playable Subset and Match Limits

This document defines the exact subset of Infinite Chess that the current engine can play and measure. It is intentionally conservative: anything not listed here is deferred or unproven.

## Supported pieces

- King (K)
- Queen (Q)
- Rook (R)
- Bishop (B)
- Knight (N)
- Pawn (P)

## Supported movement

- Basic piece movement according to standard chess rules.
- Basic captures: moving onto a square occupied by an opponent piece removes that piece.
- Slider movement (queen, rook, bishop) is computed only inside the configured finite analysis window; sliders cannot cross or see beyond the window edge.
- King one-step movement.
- Knight L-shaped movement.
- Pawn one-square advance, two-square advance from the standard starting rank, and diagonal capture.

## Implemented king rules

- The engine detects when the side to move has no legal destinations inside the window.
- Own-king-in-check filtering is applied after move generation: a move that leaves the mover's own king in check is discarded.
- A king with no legal destinations inside the window **is not** declared mated. It may still have escape squares on the infinite board outside the window.

## Deferred rules

The following standard chess rules are **not** implemented:

- Castling (king/rook special move and rights tracking).
- En passant capture.
- Promotion (including under-promotion).
- Variant-specific Infinite Chess rules (e.g., custom starting arrays, rules differences from standard chess).

## Finite-window limitations

- All move generation and search are bounded by a configurable analysis window.
- A position may have legal moves on the infinite board that are invisible to the engine because they lie outside the window.
- Evaluation terms that depend on board geometry (king escape topology, safe squares, escape ports) are computed only inside the window.
- Search depth and node budgets are hard caps; the engine does not prove anything beyond the configured horizon.

## Move-cap limitations

- Each node generates legal moves inside the window and then truncates the list to `move_cap`.
- Truncation means the search is not exhaustive and may miss the best move.
- When a move cap is hit, the result carries a warning.

## What makes a position/match valid

- Both White and Black have exactly one king.
- The position loads successfully from a JSON fixture.
- `window`, `max_plies`, `node_budget`, and `move_cap` are configured to finite values.
- Profile names passed to the CLI are known, hard-coded profiles.

## What the match harness can prove

- That one engine profile chooses a different move than another under bounded search.
- That a profile can reach a bounded terminal state such as:
  - no legal moves inside the window (`bounded_no_legal_moves`),
  - no legal moves inside the window while in check (`bounded_trapped_king`).
- Approximate node count and elapsed time for a profile configuration on a fixture.
- Whether a deeper or feature-rich profile disagrees with a cheaper baseline.

## What the match harness cannot prove

- True checkmate or forced win on the infinite board.
- Playing strength versus humans, HydroChess, or any other engine.
- Correctness of deferred rules (castling, en passant, promotion).
- Exhaustive search or optimal play.
- Elo or any numeric strength rating.

## Result language used by the harness

The harness uses bounded, conservative result categories such as `white_bounded_advantage`, `black_bounded_advantage`, `bounded_draw`, `max_plies_reached`, `budget_exceeded`, `bounded_unknown`, and `invalid_fixture`. It never reports `checkmate`, `win`, or `loss`.
