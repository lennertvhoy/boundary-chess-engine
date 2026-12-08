# Rust Engine Lab

Date: 2026-06-17

## Purpose

VERIFIED: The Rust workspace is an instrumented engine lab for the finite-window king escape topology thesis. It ports the TypeScript prototype behavior into faster, typed Rust crates and adds baseline scoring plus trace output.

UNKNOWN: It is not a full Infinite Chess engine.

## Workspace

Crates:

- `crates/infinite-chess-core`: deterministic sparse-board analysis library.
- `crates/infinite-chess-cli`: batch analyzer, benchmark runner, trace exporter.
- `crates/infinite-chess-inspector`: egui/eframe visual cockpit.

Core modules:

- `coord.rs`: signed sparse coordinates, keys, windows, distances.
- `piece.rs`: colors, piece types, values, compact symbols.
- `position.rs`: sparse position map and semilegal candidate application.
- `fixture.rs`: existing JSON fixture loader.
- `rays.rs`: attacks, slider blockers, attack-ray extraction.
- `king_safety.rs`: defender safe-square map.
- `escape_topology.rs`: connected safe-region components and boundary leaks.
- `containment_score.rs`: topology deltas, score breakdown, explanation traces.
- `baseline.rs`: material, local king mobility, naive safe-count baselines.
- `trace.rs`: versioned JSON/JSONL trace schema.

## Compatibility

VERIFIED: Rust has a golden `example-containment` snapshot using corrected
moving-king ray semantics. It intentionally supersedes the original
TypeScript snapshot, which treated the king's current square as a blocker even
when evaluating an adjacent destination:

- safe squares before: 44;
- components before: 5;
- king-reachable components: 1;
- king region: 35;
- escape ports: 3;
- boundary leaks: 9;
- ranking: `close-north-gate` 37, `quiet-away` -12, `material-check` `-Infinity`.

## Limits

VERIFIED:

- Candidate generation is not implemented.
- Candidate validation is semilegal only.
- Full check legality is not implemented.
- Castling, en passant, promotion, and full legal Infinite Chess rules are not implemented.
- No search, no time manager, no transposition table, no engine protocol.
- No human, HydroChess, or engine strength claim is supported.

INFERRED: The Rust data structures are sufficient for current fixture-scale work and are ready for legal-generation and search spikes.

## Commands

```bash
cargo run -p infinite-chess-cli -- analyze src/fixtures/example-containment.json
cargo run -p infinite-chess-cli -- benchmark --fixtures-dir src/fixtures
cargo test --workspace
```
