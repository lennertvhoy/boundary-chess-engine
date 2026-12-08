# Legal Move Generation and Perft Validation

Date: 2026-06-18
Slice: ICE-010 + ICE-021

## What changed

This slice closes the rules-correctness foundation before any further HydroChess match-style or ML work:

* Added `GameState`, `CastlingRights`, and `BoardCompatibilityMode` to the core position model.
* Extended `CandidateMove` with an optional `promotion` piece.
* Implemented full legal move generation in `crates/infinite-chess-core/src/legal.rs` for `FiniteStandard` mode:
  * castling with rights, clear path, and king-safety checks;
  * en-passant capture with correct victim removal;
  * promotion to queen, rook, bishop, and knight.
* Added `classical_perft` in `crates/infinite-chess-core/src/perft.rs` for finite-standard positions.
* Added five perft fixtures under `src/fixtures/perft/`:
  * `classical-start.json` — verified counts to depth 4 (20 / 400 / 8902 / 197281);
  * `castling-focus.json` — castling rights and king-passage safety;
  * `en-passant-focus.json` — en-passant capture;
  * `promotion-focus.json` — four promotion choices;
  * `pinned-piece-focus.json` — pins and king-safety filtering.
* Updated CLI:
  * `perft` detects fixture compatibility mode and runs `classical_perft` or `bounded_perft`.
  * `perft-suite` runs all fixtures in a directory, reports expected/actual nodes, pass/fail, and smoke vs verified status.
  * `legal-moves` uses full legal generation for `FiniteStandard` fixtures and window-bounded generation for `InfiniteResearch` fixtures.
* Extended fixture format with optional `compatMode`, `castlingRights`, `enPassantTarget`, and expected `perftDepth`/`perftNodes`.

## What is now fully legal

In `FiniteStandard` compatibility mode:

* All standard-piece moves on the 8×8 board.
* Castling with full rights/path/check validation.
* En-passant capture.
* Promotion choices (Q, R, B, N).
* Own-king-in-check filtering (pins, discovered checks, blocks, captures).

## What remains pseudo-legal or bounded

* `InfiniteResearch` mode continues to use the existing window-bounded pseudo-legal generator. Castling, en passant, and promotion are **not** globally defined on an unbounded board and are rejected by `legal_moves` for that mode.
* Bounded `search` still uses `legal_moves_for_side` from `pseudo_legal.rs` with the analysis window. It is documented as bounded research evidence, not full-rules play.

## Standard-board compatibility vs infinite-board research

| Aspect | `FiniteStandard` | `InfiniteResearch` |
|---|---|---|
| Board | 8×8, files 1–8, ranks 1–8 | Sparse coordinate map, no fixed edge |
| Castling | Yes, with rights validation | No (rejected) |
| En passant | Yes | No (rejected) |
| Promotion | Yes, on final rank | No (rejected) |
| Window bound | None for `legal_moves` / `classical_perft` | Yes, for `legal_moves_for_side` / `bounded_perft` |
| Use case | Perft, rule validation | Topology research, bounded search |

## What perft validates

* Move-generation completeness for standard pieces.
* Castling, en passant, and promotion counts.
* King-safety filtering against checks, pins, and discovered attacks.
* State-update correctness (rights, en-passant target, side to move).

## What perft does not validate

* Playing strength.
* Infinite-board rules (no fixed board edge).
* 50-move rule or threefold repetition.
* Time control or search pruning.
* HydroChess agreement.

## Why this is a prerequisite

HydroChess match-style testing and ML evaluation need a trustworthy legal move generator. Until castling, en passant, promotion, and full king-safety filtering are implemented and validated against known perft counts, any comparison or training data is built on ambiguous rule semantics. This slice makes those rules explicit, tested, and documented.

## Commands

```bash
# Run the full perft suite
cargo run -q -p infinite-chess-cli -- perft-suite --fixtures-dir src/fixtures/perft

# Single fixture, finite-standard
cargo run -q -p infinite-chess-cli -- perft src/fixtures/perft/classical-start.json --depth 3

# List legal moves for a finite-standard fixture
cargo run -q -p infinite-chess-cli -- legal-moves src/fixtures/perft/promotion-focus.json

# Validation
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm test
npm run typecheck
```

## Verification status

* `cargo fmt --all -- --check` — pass.
* `cargo clippy --workspace --all-targets -- -D warnings` — pass.
* `cargo test --workspace` — 106 Rust tests + 6 CLI smoke tests + 10 TypeScript tests pass.
* `cargo run -q -p infinite-chess-cli -- perft-suite --fixtures-dir src/fixtures/perft` — 5/5 verified fixtures pass.
* `npm test` and `npm run typecheck` — pass.

## Remaining limitations

* ICN export/import still omits castling/en-passant/promotion metadata; GameState-aware ICN is future work.
* Bounded search remains window-bounded and does not yet use the full finite-standard legal generator.
* No 50-move or repetition handling.
* No claim of playing strength versus HydroChess or humans.
