# ICE-031B Trusted Target Protocol

ICE-031B provides a candidate bounded, independently implemented target path
and synthetic holdout for comparing the existing topology-aware production
treatment with the control treatment. It is an evaluation protocol, not a full
Infinite Chess oracle and not a strength claim. Independent acceptance of the
target authority remains a separate gate.

## Authority Boundary

The protocol identifier is `ice031b_trusted_target_v1`. Its targets are
recomputed by the separately authored reference path in
`crates/infinite-chess-core/src/trusted_target.rs`. The reference path owns its
synthetic positions, legality filtering, move application, check detection,
material scoring, finite-horizon minimax, and capture-only quiescence. It does
not load candidate labels from the existing horizon fixtures, community data,
an external engine, or live play. This separation is a local implementation
property, not a substitute for independent review or a frozen authority
artifact.

The target is exact only for the declared bounded protocol:

- variant: `InfiniteResearch`;
- pieces: standard king, queen, rook, bishop, knight, and non-promotion pawn movement;
- no castling, en passant, promotion, or symbolic-event representatives;
- one fixed analysis window for the root and all replies;
- fixed main-search depth and fixed main-search move cap;
- fixed capture-only quiescence depth;
- one shared total budget counting main and quiescence nodes;
- no iterative deepening, main-search move ordering, transposition table, evaluation cache, or symbolic events; the existing quiescence capture ordering remains fixed and deterministic.

Unsupported rules, incomplete budgets, move-cap hits, and root-domain
mismatches are reported as `unknown` or `bounded`; they do not become target
metrics by fallback. The existing four `src/fixtures/horizon-*.json` fixtures
remain ICE-031A exploratory material and are excluded from the primary
population. They are tracked separately as `horizon-bounded-tail-capture`,
`horizon-deep-capture`, `horizon-line-intersection`, and
`horizon-off-ray-check`; the holdout command does not load their candidate
expectations as target labels.

## Holdout Design

The holdout contains two authored base positions:

- a two-king neutral-material tie control;
- a material-bearing tactical position carrying the harmful-topology hypothesis.

Each base is evaluated under identity, two translations, two reflections, and
a color swap. The two identity cases form the confirmatory synthetic stratum;
the ten transformed cases form a separate invariance-negative-control stratum.
These transformations are de-biasing checks, not independent labels for the
primary efficacy population. Two additional protocol-negative cases probe a
missing king and a pawn at a promotion-sensitive rank. Their expected outcome
is explicit UNKNOWN, not a score.

The `expectation` field records the hypothesis or control role only. It is
explicitly not target authority. Best targets are represented as exact tied
`MoveKey` sets `(from, to, promotion)`, so ties are not broken into fabricated
single-move labels.

## Metrics

Recall at 1, 3, and 5 is aggregated over the two confirmatory identity cases
only, and is emitted only when the target is exact, the three root domains are
identical, and the production all-root table is complete. Rank
correlation additionally requires exact scores for every root move and
non-constant target and production score vectors. Otherwise the report carries
an explicit `unavailable` or `unknown` status and blocker.

Production tables preserve every root move with `exact`, `bounded`, or
`unknown` score status. Ranks are omitted unless the complete all-root table is
authoritative. `main_work_units`, `quiescence_work_units`, and `work_units`
make the shared-budget accounting inspectable; the total is the sum of the two
components and cannot exceed the configured budget.

## Running It

From the repository root:

```text
cargo run -p infinite-chess-cli -- trusted-holdout --json
```

The command defaults to depth 2, window radius 4, move cap 200, total budget
20000, and quiescence depth 1. Use `--output PATH` to write the JSON report.
The report is local protocol output and must not be described as accepted
evidence without the integration owner's normal closure and remote-truth
gates.

The CLI also permits explicit protocol parameters:

```text
cargo run -p infinite-chess-cli -- trusted-holdout \
  --depth 1 --window 4 --move-cap 200 --work-budget 20000 \
  --quiescence on --q-depth 1 --json
```
