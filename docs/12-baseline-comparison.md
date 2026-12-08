# Baseline Comparison

Date: 2026-06-17

## Scope

VERIFIED: The Rust lab compares the topology containment score against three simple baselines for every candidate:

- material delta;
- local defender king mobility delta;
- naive safe-square-count delta.

VERIFIED: The current benchmark set has 17 fixtures: 11 TypeScript-era fixtures plus 6 new Rust-lab fixtures.

UNKNOWN: These scores do not measure engine strength, full legality, or mate proof.

## Result Snapshot

Command:

```bash
cargo run -q -p infinite-chess-cli -- benchmark --fixtures-dir src/fixtures --jsonl-out artifacts/traces/benchmark.jsonl
```

VERIFIED result from the 2026-06-17 run:

- 17 fixtures analyzed.
- Total Rust benchmark time: about 168 ms on local CPU.
- Topology agreed with the combined simple baseline on 10 of 17 fixtures.

## Where Topology Agrees

VERIFIED: Topology and the combined baseline choose the same top candidate on:

- `bishop-diagonal-gate`: `diagonal-gate`;
- `classical-start-sparse-smoke`: `knight-development`;
- `example-containment`: `close-north-gate`;
- `material-vs-containment-tradeoff`: `sacrifice-cage`;
- `mobility-region-tension`: `reduce-local-ports`;
- `obvious-containment-win`: `rook-bottom-clamp`;
- `open-boundary-deep-illusion`: `local-compression`;
- `open-boundary-illusion`: `local-check`;
- `ray-blocking-sanity`: `bishop-diagonal`;
- `ray-blocking-surprise`: `queen-side-net`.

INFERRED: Agreement is strongest when the move reduces both the connected king region and at least one naive local signal.

## Where Topology Disagrees

VERIFIED disagreements:

- `component-split`: topology chooses `upper-rook-wall`; combined baseline chooses `lower-rook-wall`.
- `containment-looking-material-trap`: topology chooses `bishop-support-net`; combined baseline chooses `hang-queen-gate`.
- `false-positive-hanging-queen`: topology chooses `bishop-support`; combined baseline chooses `supported-rank-wall`.
- `knight-local-cage`: topology chooses `rook-top-wall`; combined baseline chooses `knight-hop-cage`.
- `queen-corridor-split`: topology chooses `capture-pawn-placeholder`; combined baseline chooses `split-corridor`.
- `rook-file-clamp`: topology chooses `queen-retreat`; combined baseline chooses `clamp-file`.
- `useful-component-split`: topology chooses `knight-split-cover`; combined baseline chooses `lower-rank-wall`.

## Promising Disagreements

INFERRED: `useful-component-split` is promising because the topology winner is the only candidate with the named split behavior; the baseline overweights broad mobility/material neutrality.

INFERRED: `queen-corridor-split` is promising because topology values a local leaper move that raw material ignores. This needs full legality and tactical follow-up before it can be trusted.

INFERRED: `component-split` remains a useful falsifier because the two rook-wall candidates produce similar simple baselines but different topology shape.

## Wrong-Looking Disagreements

INFERRED: `rook-file-clamp` is suspicious. Topology currently prefers `queen-retreat` even though the fixture was designed around a rook clamp. This should become a heuristic-debug target.

INFERRED: `containment-looking-material-trap` shows that the combined baseline can still choose an adjacent queen bait. Material delta alone cannot model "can the king take this next move"; full tactical safety is missing.

INFERRED: `false-positive-hanging-queen` still exposes a known prototype weakness: the current risk penalty is local and small.

## New Fixtures To Add Next

- A legal-move-filtered version of `rook-file-clamp`.
- A defended versus undefended adjacent queen pair with identical topology deltas.
- Window-sensitivity variants for `open-boundary-deep-illusion`.
- Practice-bot-derived checkmate positions once licensing and consent-safe provenance are verified.
- Positions where material capture wins raw baselines but obviously opens a boundary leak.

## Bottom Line

VERIFIED: Topology adds information beyond material, local mobility, and raw safe-square count, because it disagrees on 7 of 17 fixtures.

INFERRED: Some disagreements look like useful engine signal, while others are clear warnings that topology needs tactical safety, legal move generation, and window sensitivity before it can guide search.
