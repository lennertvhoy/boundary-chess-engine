# Research Reconstruction

Date: 2026-06-17

## Reference Baseline Notes

- VERIFIED: Initial rules reconstruction was checked against an archived local snapshot of the official `infinitechess.org` TypeScript codebase (kept outside git under ignored `research-import/`).

## Verified Infinite Chess Rules

- VERIFIED: The board is modeled as an unbounded integer coordinate lattice using bigint coordinates in the official code.
- VERIFIED: The official Classical variant start position is centered on files `1..8`, with White back rank on `y=1`, White pawns on `y=2`, Black pawns on `y=7`, and Black back rank on `y=8`.
- VERIFIED: Classical uses standard pieces: king, queen, rook, bishop, knight, and pawn.
- VERIFIED: White pawns move in `+y`; Black pawns move in `-y`.
- VERIFIED: Pawns support single push, double push from special-right start positions, diagonal capture, en passant, and promotion in the official code.
- VERIFIED: Classical castling exists in the official code. The imported `docs/01-official-game-and-rules.md` line saying "No castling" is contradicted by the `+` special rights in `variantdictionary.ts` and `specialdetect.kings`.
- VERIFIED: Sliding pieces use unbounded slide limits represented by `[bigint | null, bigint | null]`, where `null` means unbounded in that direction.
- VERIFIED: Official legal move generation performs pseudo-legal generation, obstruction filtering, special move generation, and check filtering.
- VERIFIED: Checkmate/stalemate detection scans whether the side to move has at least one legal move.

## Relevant Variants

- VERIFIED: The imported research identifies Classical, Confined Classical, Classical+, Chess on an Infinite Plane, Core, Standarch, Space variants, Abundance, Palace, Pawndard, Omega variants, and higher-dimensional showcase variants.
- VERIFIED: This prototype targets Classical-like standard-piece geometry only.
- INFERRED: The topology layer should eventually become variant-aware because fairy pieces, obstacles, world borders, and royal pieces change escape topology.
- UNKNOWN: Whether the same containment heuristics transfer cleanly to fairy-piece variants.

## Verified Codebase Facts

- VERIFIED: The official codebase is TypeScript/Node and AGPL-3.0.
- VERIFIED: It uses sparse coordinate storage and organized line maps for board state.
- VERIFIED: Slider blocking semantics are explicit: `0` means does not block, `1` means capturable blocker, and `2` means blocks before the square.
- VERIFIED: `slide_CalcLegalLimit` in the official code iterates over pieces on an organized line. The imported claim of O(log n) sliding lookup is not proven by the observed function.
- VERIFIED: The built-in engine registry contains HydroChess and Practice Bot.
- VERIFIED: HydroChess is wrapped from TypeScript into a WASM engine via compact ICN.
- VERIFIED: Practice Bot is a specialized JavaScript checkmate-defense engine. It evaluates containment-relevant signals such as legal royal moves, checks, piece distances, and trap/protected-rider modes, but it is not a general engine.
- VERIFIED: Official engine modes use finite world borders for practical computation and coordinate safety.

## Algorithmic Ideas Already Proposed

- VERIFIED: Imported research proposed sparse coordinates, legal move generation, alpha-beta search, quiescence, transposition tables, material evaluation, mobility, king escape routes, coordination, line control, MCTS, neural policy/value, and mating pattern libraries.
- VERIFIED: The current user requested a different first sprint: a research advantage layer, not full legal move generation.
- INFERRED: The strongest first wedge is not "material plus mobility" because Infinite Chess removes board-edge conversion and makes king escape topology a first-class strategic object.

## Available Data Sources

- VERIFIED: Imported evidence contains official homepage, ToS, leaderboard, variant list, ICN summary, HydroChess wrapper analysis, legal move analysis, moveset analysis, academic summaries, community links, and Practice Bot analysis.
- VERIFIED: Official code includes checkmate-practice positions and engine code that can seed future benchmarks.
- VERIFIED: Synthetic fixtures are available and safe to create locally.
- UNKNOWN: Public bulk human game records are not proven available.
- UNKNOWN: HydroChess Rust internals and exact strength-level behavior are not proven from this import.
- UNKNOWN: Permission to scrape or reuse community game data is not established.

## Dangerous Assumptions

- DANGEROUS: Claiming a finite local window proves infinite-board containment. This prototype uses finite windows as a falsifiable heuristic only.
- DANGEROUS: Claiming full legal move generation. The prototype uses a semilegal candidate interface with basic movement and obstruction checks, but it does not handle check legality, castling, en passant, promotion, or full game state.
- DANGEROUS: Treating local safe-square reduction as mate. The CLI reports boundary leaks precisely because a king may still escape past the analysis window.
- DANGEROUS: Using or scraping community data without permission.
- DANGEROUS: Automating live rated play or stealth site interaction. This project does neither.

