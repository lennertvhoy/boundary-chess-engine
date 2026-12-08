# Trace Format

Date: 2026-06-17

## Schema

Current schema version:

```text
infinite-chess.trace.v1
```

VERIFIED: Rust emits both JSON and JSONL traces.

Representative files:

- `artifacts/traces/example-containment.json`
- `artifacts/traces/benchmark.jsonl`

## Top-Level Fields

- `schema_version`
- `fixture_id`
- `fixture_name`
- `source_fixture_path`
- `analyzed_at`
- `side_to_analyze`
- `defender_side`
- `defender_king`
- `analysis_window`
- `position`
- `baseline_before`
- `topology_before`
- `attack_rays_before`
- `candidates`
- `warnings`
- `unknowns`

## Candidate Fields

- `id`
- `move`
- `semilegal`
- `rejection_reason`
- `baseline_after`
- `topology_after`
- `attack_rays_after`
- `deltas`
- `baseline_deltas`
- `score_breakdown`
- `containment_score`
- `explanation_trace`

## Trace Rules

VERIFIED:

- Invalid semilegal candidates get `containment_score: null`, representing CLI `-Infinity`.
- Warnings include finite-window boundary leak caveats.
- Unknowns include the absence of full legality and engine-strength measurement.
- JSONL benchmark output stores one complete trace per line.

## Commands

Single fixture JSON:

```bash
cargo run -p infinite-chess-cli -- analyze src/fixtures/example-containment.json --trace-out artifacts/traces/example-containment.json
```

All fixtures JSONL:

```bash
cargo run -p infinite-chess-cli -- benchmark --fixtures-dir src/fixtures --jsonl-out artifacts/traces/benchmark.jsonl
```

## Compatibility Notes

INFERRED: The schema is suitable for replay, regression comparison, and later model-evaluation data, but it should be considered versioned and mutable until the first accepted engine-lab freeze.
