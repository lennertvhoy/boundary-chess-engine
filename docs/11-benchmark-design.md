# Benchmark Design

Date: 2026-08-26 (refreshed for ICE-031A; canonical fixture list lives in `src/fixtures/`)

## Purpose

The benchmark suite tests whether the topology and symbolic-event layers produce useful, falsifiable signals. It is not an Elo benchmark and not a proof of chess strength.

## Fixture Format

Each fixture is JSON with:

- `name`
- `category`
- `sideToAnalyze`
- finite `analysisWindow` (topology/analyze views default to defender-centered radius 4; search CLI commands use their own `--window-radius`, default 8, centered on the defender king)
- sparse `position` as either pieces or compact ICN
- `candidateMoves`
- qualitative expectation
- notes explaining the trap or idea

Fixtures may also carry verifiable machine-checked expectations:

- `expected.perftDepth` / `expected.perftNodes` — FiniteStandard perft counts.
- `expected.symbolicEvents` (ICE-031A) — horizon-stressing expectations derived from the `symbolic_moves` types: `windowRadius`, `beyondWindowEventMoves` (`from`/`to` plus optional `CriticalEventKind`), `minBeyondWindowEventMoves`, and family coverage-tier floors (`minCertifiedFamilies`, `minBoundedWithReportedTailFamilies`, `minUnresolvedUnboundedFamilies`). `BenchmarkFixture::verify_expected_symbolic_events` recomputes families and events through the same path the search layer uses and enforces every claim; the corpus-wide check runs as part of `cargo test`.

Candidate-move validation follows the current legality classifier (piece rules, obstruction, own-king exposure, window policy); promotion-less pawn arrivals on promotion ranks are rejected rather than auto-queued.

## Current Fixture Suite (30 fixtures)

| Category | Count | Purpose |
|---|---|---|
| `king-containment` | 8 | Artificial boundary construction, corridor splits, cage illusions. |
| `search-falsifier` | 6 | Positions where reply pressure exposes topology illusions or justifies sacrifices. |
| `geometry-ray-sanity` | 3 | Slider obstruction and ray behavior smoke coverage. |
| `false-positive-trap` | 3 | Naive containment/scoring traps that must stay visible. |
| `horizon-stress` | 4 | Captures/checks/line intersections beyond the analysis window; each carries self-verifying `expectedSymbolicEvents`. |
| `infinite-escape` | 2 | Local pressure versus genuinely open boundaries. |
| `legality` | 2 | Legality-classifier edge cases (pinned sliders, boundary policy). |
| `material-vs-containment` | 1 | Topology is not material/search. |
| `baseline-disagreement` | 1 | Documents justified disagreement with simple baselines. |

The authoritative corpus is `src/fixtures/*.json`. Compatibility-mode (`compat/`) and perft (`perft/`) subdirectories are excluded from InfiniteResearch sweeps.

## Validation Commands

```bash
cargo test --workspace        # includes every_corpus_symbolic_event_expectation_holds
cargo clippy --workspace --all-targets -- -D warnings
target/debug/infinite-chess-cli search src/fixtures/example-containment.json --depth 2 --symbolic-events on --json
target/debug/infinite-chess-cli adjudicate --fixtures-dir src/fixtures --depth 2 --symbolic-events on --json
```

The TypeScript suite (`npm test`, `npm run typecheck`) validates the frozen reference implementation only.

## Next Benchmark Improvements

- Expand the ICE-031 holdout corpus with harder non-synthetic positions.
- Add fixture-level expected score ordering where the current qualitative notes are stable enough.
- Extract official checkmate-practice positions into a consent-safe local benchmark.


