# Changelog

All notable changes to BoundaryChessEngine are tracked here.

## Freeze enforcement and fresh-clone repair — 2026-11-15

- CI now enforces the ICE-031C freeze: `frozen_authority_manifest` (all frozen data artifacts match
  the manifest) and `frozen_report` (the default `trusted-holdout` run reproduces the frozen report byte for byte).
- `load_fixture_dir` fails closed: a missing, unreadable or fixture-less `--fixtures-dir` is an error instead of a
  passing run over zero fixtures (`perft-suite`, `adjudicate`, `benchmark`, ...).
- `.gitattributes`: no line-ending conversion for `authority/` and `src/fixtures/` (a CRLF checkout
  broke the corpus pin).
- README covers the evaluation protocol and how to verify the freeze; `docs/WALKTHROUGH.md` added.
- Review note: the frozen recall@1 (0.374) is the tie ceiling of the metric, reached by both treatments.

## ICE-031B + ICE-031C — 2026-08-29 / 2026-10-09

- ICE-031B candidate trusted-target protocol: bounded exact finite-horizon
  material-minimax targets over a declared InfiniteResearch protocol with
  exact/bounded/UNKNOWN all-root statuses, fail-closed blockers, shared
  main+quiescence work budget, and hard perft/CLI failure semantics.
- ICE-031C authority freeze: the holdout corpus is now a frozen SHA-256-pinned
  data artifact (`authority/`, 5 bases / 31 cases with per-base
  protocol-valid transforms, 3 material-decisive bases) loaded fail-closed by
  the new `holdout_corpus` module; the authority manifest freezes corpus, pin,
  implementation, excluded horizon-fixture, and frozen report hashes with the
  frozen protocol envelope.
- Independent read-only adversarial review: APPROVE-WITH-NOTES; a from-scratch
  protocol reimplementation matched all 29 exact target vectors and tied-best
  sets with zero mismatches; cap-stress probes found zero metric leakage.
  Bounded synthetic observations only (see `docs/28-ice031c-authority-freeze.md`).

## ICE-031A — 2026-08-26

- Horizon-stressing fixtures: four new corpus fixtures place slider captures,
  long-range checks, off-ray check alignments, and enemy-slider line
  intersections beyond the radius-8 analysis window, closing the earlier gap
  where the corpus had 0 beyond-window events.
- Fixture schema extension: `expected.symbolicEvents` carries verifiable
  expectations derived from the `symbolic_moves` types (beyond-window event
  moves with optional `CriticalEventKind`, count floors, family coverage
  tier floors) under a declared defender-centered window radius.
- `BenchmarkFixture::verify_expected_symbolic_events` recomputes families and
  events exactly as the search layer does; negative-control tests prove
  fabricated moves, in-window declarations, and impossible floors fail.
- Corpus sweep (30 fixtures, depth=2, symbolic events on): beyond-window
  event moves searched 0 -> 8, matching declared expectations exactly;
  adjudication determinism byte-identical. Flip probe: symbolic events change
  the chosen best move on all four horizon fixtures (research observation,
  no strength claim).

## ICE-030 — 2026-08-26

- Symbolic critical-event move abstraction: slider rays become exact integer
  interval families over the complete sparse position; window truncation is
  reported per family as certified / bounded-with-reported-tail /
  unresolved-unbounded coverage instead of being silent.
- Typed critical-event representatives (capture, check, enemy-slider line
  intersection, king contact, prior-PV point) are materialized from omitted
  tails and searched even when they lie outside the analysis window
  (`search|compare|gauntlet|adjudicate --symbolic-events on`, off by default;
  JSON gains `result.symbolic_coverage` only when enabled).
- Semantics repair: a pawn reaching a promotion rank without an explicit
  promotion piece is now rejected by `apply_candidate_move` and classified as
  `IllegalPieceRule`; silent auto-promotion to queen is gone.
- Hygiene: search/quiescence share `leaf_eval`/`apply_move`; quiescence
  edge-coverage counts the searched candidate set; dead code removed;
  adjudicate warns on malformed baseline rows.
- Corpus sweep with symbolic events: adjudication determinism holds
  byte-identical with the flag enabled.

## ICE-029A — 2026-08-26

- Escape-certificate verification: corpus sweep (52 runs), determinism proof,
  and `escape-cert` CLI now verifies every certificate by default.
- Fixed verifier inconsistency that made `FiniteStaticComponent` unverifiable
  for statically in-check defenders (BFS root square exempt from
  destination-safety; attacked non-root samples still rejected).

## ICE-028 — 2026-08-26

- Canonical move identity: `MoveKey { from, to, promotion }`;
  comparisons no longer use fixture IDs or display labels.
- Coverage separated from legality: `MoveLegality::UnknownBoundary` removed;
  window-edge kept candidates counted as candidate coverage;
  `IllegalWindowPolicy` renamed `OutsideCandidateWindow`.
- Negamax evaluator contract repaired: antisymmetric evaluation (both kings'
  topology, both sides' tactical risk) enforced by property tests.
- Adjudication/gauntlet share one comparison window; canonical-key agreement
  plus topology-rank-of-search-best reported.
- Topology thesis remains UNKNOWN/unadjudicated pending larger non-synthetic
  evaluation sets.
- Added the repository's CI workflow; fixed clippy gate violations.

## ICE-026 — 2026-06-27

- Legal-filtered topology/search adjudication rerun.
- Adjudication CLI subcommand with classification labels.

## ICE-025B — 2026-06-27

- Legal-search completeness and perft parity hardening.
- Quiescence legality counters, rejection CLI subcommand,
  finite-standard parity smoke fixtures.

## ICE-025A — 2026-06-27

- Explicit legality filtering layer (`MoveLegality` enum,
  `classify_move_legality`, `legal_moves_with_stats`).
- Pinned-slider and boundary-unknown fixture integration.

## ICE-024A — 2026-06-27

- Data-driven evaluation foundation: 40-feature extractor,
  dataset generator, linear evaluator, ridge-regression trainer.
- Promoted to search/ladder; not promoted as default evaluator.

## ICE-010 + ICE-021 — 2026-06-18

- Full legal move generation for `FiniteStandard` mode.
- Castling, en passant, promotion, perft validation.

## Earlier

- Rust engine foundation (core library, CLI analyzer, egui desktop inspector).
- TypeScript breakthrough prototype (frozen parity oracle).
- Project rename from InfiniteChess to BoundaryChessEngine.
- HydroChess benchmark preparation and black-box probe scaffold.
