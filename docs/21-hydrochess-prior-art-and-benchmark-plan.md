# HydroChess Prior-Art and Benchmark Plan

Date: 2026-06-18

## Scope

This document records public prior-art facts and a clean-room benchmark plan for comparing BoundaryChessEngine with HydroChess later. It does not claim BoundaryChessEngine beats HydroChess, humans, or any engine.

Primary public source: <https://github.com/FirePlank/infinite-chess-engine>

Reference commit observed for this slice: `a95aae17a0eb71c2ff2dc30101c42a5ae6cd7727`.

## What HydroChess Is

VERIFIED: HydroChess is the public repository `FirePlank/infinite-chess-engine`.

VERIFIED: Its repository description says it is an engine for the infinitechess.org website that can play on an unbounded plane.

VERIFIED: The public README describes HydroChess as a Rust chess engine compiled to WebAssembly for Infinite Chess.

VERIFIED: GitHub repository metadata reports primary language Rust, default branch `main`, and GPL-3.0 licensing metadata. Its `Cargo.toml` declares package `hydrochess-wasm`, repository `https://github.com/FirePlank/infinite-chess-engine`, and license `GPL-3.0-only`.

VERIFIED: The public README documents a JavaScript/WASM API with `Engine.from_icn(...)`, `engine.get_best_move()`, and `engine.get_legal_moves_js()`.

VERIFIED: Public docs describe correctness tests (`cargo test --lib`, perft tests) and strength-testing/tuning tools under `sprt/`.

## Why It Is Serious Prior Art

VERIFIED from public docs:

- It targets the same game domain: Infinite Chess on an unbounded plane.
- It uses a sparse tiled board rather than dense infinite storage.
- It documents spatial indices for rows, files, and diagonals to avoid distance-proportional slider scans.
- It has a central `GameState` that owns move execution, rule state, repetition state, hashes, cached piece lists, spatial indices, royal locations, and variant data.
- Its search stack includes iterative deepening, PVS, aspiration windows, null-move pruning, LMR, history-based move ordering, and quiescence.
- Its evaluation stack is hand-crafted and modular, with public docs mentioning material, cloud centrality, pawn advancement, king safety, and experimental NNUE support.
- It documents perft, ICN parsing tests, SPRT, SPSA tuning, and utility binaries.

INFERRED: HydroChess is currently a more mature full-engine architecture than BoundaryChessEngine because it publicly documents rule-state ownership, make/undo, sparse spatial indexing, perft validation, ICN support, and strength-testing infrastructure that BoundaryChessEngine does not yet have.

UNKNOWN: HydroChess's true current playing strength versus humans or other engines is not established by this slice. The existence of public Elo/SPRT tooling is not accepted here as a verified cross-engine strength claim.

## What HydroChess Appears To Do Better

VERIFIED from public docs and this repository's documented boundaries:

- Full position/state model: HydroChess documents a central `GameState` with special rights, en passant, repetition, hashes, and variant rules. BoundaryChessEngine still has deferred castling, en passant, and promotion.
- Move-generation validation: HydroChess documents perft tests. BoundaryChessEngine has window-bounded pseudo-legal generation with own-king-in-check filtering, not full legal move generation/perft.
- Infinite-board performance architecture: HydroChess documents sparse tiled storage and spatial line indices. BoundaryChessEngine currently uses a sparse coordinate map and finite windows.
- Search maturity: HydroChess documents PVS, aspiration windows, null move pruning, LMR, history ordering, Lazy SMP, and tuning tools. BoundaryChessEngine has depth-limited negamax, alpha-beta, iterative deepening, TT, move ordering, quiescence, adaptive caps, and eval cache, but depth-3 remains too expensive for routine use.
- Interface maturity: HydroChess accepts ICN through its public WASM API. BoundaryChessEngine fixtures are JSON and do not yet have a verified ICN exporter/importer.
- Strength-testing infrastructure: HydroChess documents SPRT/SPSA. BoundaryChessEngine has a bounded ladder and gauntlet, not cross-engine SPRT.

## What BoundaryChessEngine Does Differently

VERIFIED from this repository:

- BoundaryChessEngine's differentiator is finite-window king escape topology: shrinking, splitting, and stabilizing the defender king's connected safe region while explicitly reporting boundary leaks.
- The current layer ranks semilegal candidate actions and bounded search candidates around artificial boundary formation.
- It records move-cap truncation, root move count, searched moves, selected rank, cap policy, and eval-cache stats.
- It has falsifier fixtures designed to reject simple topology illusions.

INFERRED: The topology/boundary thesis may still be original at the project level because HydroChess public docs emphasize full-engine architecture, search, HCE terms, spatial indices, and tuning infrastructure, while they do not publicly describe a dedicated connected safe-region topology evaluator as the central engine thesis.

UNKNOWN: This slice does not prove HydroChess lacks similar internal or undocumented topology concepts.

## GPL and Clean-Room Boundaries

VERIFIED: HydroChess is GPL-3.0-only per its `Cargo.toml` and public license metadata.

VERIFIED: BoundaryChessEngine is AGPL-3.0-or-later.

Rules for this repository:

- Do not copy HydroChess source into BoundaryChessEngine.
- Do not vendor HydroChess source or build artifacts into this repository.
- Keep any HydroChess checkout under ignored `external/hydrochess/`.
- Use public README/docs/repository metadata for prior-art analysis.
- Treat HydroChess as a black-box benchmark opponent through documented external APIs or binaries.
- If a future contribution intentionally derives code from HydroChess, it must be explicitly reviewed for GPL/AGPL compatibility and provenance before merge. This slice does not do that.

## What "Beat HydroChess" Must Mean

No "beat HydroChess" claim is valid until all of the following are true:

- VERIFIED: Same positions are represented in a format both engines accept, preferably ICN.
- VERIFIED: Same side to move, variant/rules settings, clocks or node budgets, and adjudication rules are documented.
- VERIFIED: Both engines return legal moves under the same position interpretation.
- VERIFIED: Unsupported moves and interface failures are categorized rather than silently discarded.
- VERIFIED: A repeated black-box match or SPRT-like protocol is run and published with raw artifacts.

UNKNOWN until then:

- Elo difference.
- Head-to-head superiority.
- Whether topology-specific evaluation improves match outcomes.

## Staged Benchmark Path

1. Interface proof: install `wasm-pack`, build HydroChess WASM, and call `Engine.from_icn(...).get_best_move()` from `scripts/hydrochess_bestmove_probe.mjs`. **Status: VERIFIED.**
2. ICN compatibility: add a verified BoundaryChessEngine fixture-to-ICN exporter and HydroChess move importer. **Status: VERIFIED for a conservative standard-piece subset.**
3. Legality gate: add full legal move/perft validation for BoundaryChessEngine, including castling, en passant, and promotion or explicitly restrict benchmark positions to a subset that avoids deferred rules. **Status: restricted to a subset without castling/en passant/promotion; bounded perft and HydroChess legal-set comparison are VERIFIED, full classical perft remains future work.**
4. Best-move comparison: run fixed fixture sets and categorize agreement/disagreement/unsupported/interface results. **Status: VERIFIED on a small compat fixture set.**
5. Disagreement adjudication: classify every disagreement as window-boundary, rules-gap, or evaluation difference using repeated probes and legal-set overlap. **Status: VERIFIED on the compat fixture set.**
6. Topology comparison: compare BoundaryChessEngine topology terms against HydroChess public/debug evaluation output only through documented CLI/API output. **Status: not started.**
7. Match protocol: run black-box match-style games only after move compatibility is proven. **Status: blocked until legality gate is stronger.**
8. Strength testing: consider SPRT/Elo language only after repeated, compatible, automated matches exist. **Status: blocked.**

## Benchmark Gate Status

| Gate | Description | Status |
|------|-------------|--------|
| Gate 1 | HydroChess WASM builds. | VERIFIED |
| Gate 2 | BoundaryChessEngine fixture exports to ICN. | VERIFIED |
| Gate 3 | HydroChess accepts at least one BoundaryChessEngine ICN. | VERIFIED |
| Gate 4 | HydroChess returns a best move. | VERIFIED |
| Gate 5 | BoundaryChessEngine classifies comparison category. | VERIFIED |
| Gate 6 | Comparison works across a small fixture set. | VERIFIED for `src/fixtures/compat/` |

## First Compat Fixture Results

Run with:

```bash
node scripts/hydrochess_bestmove_probe.mjs --fixture src/fixtures/compat/kings-only-sparse.json
node scripts/hydrochess_bestmove_probe.mjs --fixture src/fixtures/compat/mixed-pieces-sparse.json
node scripts/hydrochess_bestmove_probe.mjs --fixture src/fixtures/compat/queen-containment-safe-king.json
```

| Fixture | Category | Boundary move | HydroChess move | Notes |
|---------|----------|---------------|-----------------|-------|
| kings-only-sparse | `agreement` | `3,3>2,4` | `3,3>2,4` | Both engines selected the same king step. |
| mixed-pieces-sparse | `disagreement` | `-3,2>-3,1` | `-3,2>0,2` | Different evaluators/selectors on a richer position. |
| queen-containment-safe-king | `disagreement` | `-3,2>-3,1` | `-3,2>1,2` | Boundary topology prefers a cage move; HydroChess prefers a longer queen slide. |

No `interface_unavailable` or `icn_export_failed` occurred for the supported subset.

## Benchmark Categories

Every future cross-engine row should be classified as one of:

- `agreement`
- `disagreement`
- `hydrochess_move_unsupported_by_boundarychess`
- `boundarychess_move_unsupported_by_hydrochess`
- `bounded_unknown`
- `interface_unavailable`

No benchmark table may report Elo, "win", "loss", "checkmate", or "beat HydroChess" until the staged gates above are complete.

## Gap Analysis

### Already Present In BoundaryChessEngine

- Rust canonical implementation path.
- Sparse coordinate positions.
- Finite-window king escape topology.
- Bounded negamax with alpha-beta.
- Iterative deepening.
- Fixed-size transposition table.
- Move ordering.
- Capture-only quiescence.
- Approximate static exchange evaluation.
- Adaptive move-cap policy and eval cache.
- Falsifier gauntlet, bounded ladder, and sweep command.

### Partially Present

- Move generation: window-bounded pseudo-legal generation with own-king-in-check filtering, but not full rules/perft.
- Hashing: deterministic position keys and TT use exist, but Zobrist/hash quality and repetition integration are not yet at full-engine maturity.
- Match testing: bounded self-play exists, but not cross-engine ICN-compatible matches.
- Evaluation: topology/material/exchange/tactical terms exist, but no tuned HCE/NNUE or HydroChess-comparable eval breakdown.

### Missing And Important

- Full legal move generation and perft validation.
- ✅ ICN export/import compatibility for a conservative subset (done in NA-013B).
- Efficient make/unmake with maintained rule state.
- Sparse spatial line indices for long-range geometry.
- Staged move generation.
- Aspiration windows.
- Null-move pruning.
- LMR.
- Killer/history heuristics.
- SPRT/match-testing infrastructure against external engines.
- NNUE or learned evaluation.

### Intentionally Deferred

- Azure compute and GPU.
- Live-site automation.
- Community game scraping.
- Engine-strength claims.
- Broad crate/package renaming.

### Topology-Specific Differentiator

BoundaryChessEngine's current differentiator is the explicit topology model for artificial boundaries and king safe-region connectivity. The next research question is whether that signal can become a move-ordering/evaluation advantage after legality, ICN compatibility, and external black-box benchmarking are in place.
