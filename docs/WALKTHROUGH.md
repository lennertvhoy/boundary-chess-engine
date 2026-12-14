# BoundaryChessEngine in five minutes

> **Archival notice:** This repository is archived and read-only. This walkthrough reproduces the frozen benchmark and certificate checks from the final snapshot; no further development is planned.

What it is: a Rust research lab for Infinite Chess (chess on a board without edges). The idea under test: with no
edges, mating pressure is about the shape of the king's escape region, so a move should score well when it shrinks
or splits that region. The more useful half of the project is the measurement around that idea: an evaluation
protocol that can say "exact", "bounded" or "unknown", and a frozen, hash-pinned test set that CI protects.

What it is not: a playing engine. It does not claim strength, mate proofs, or that the idea works.

## Before the demo (once, about 5 minutes of compile time)

```bash
cargo test --workspace            # expect: 259 core, 26 + 4 CLI, 5 manifest tests, all passing
```

## Guided walkthrough

1. **The question (30 s).** On an infinite board a king can always run. This lab defines a score for how boxed in a
   king is, then tests with an honest benchmark whether that score helps a search pick better moves.

2. **The idea on one position (60 s).**

   ```bash
   cargo run -q -p infinite-chess-cli -- analyze src/fixtures/example-containment.json
   ```

   Inspect two candidates in the output. `close-north-gate` scores 37: "safe squares reduced by 6, king-reachable region
   reduced by 8". `quiet-away` scores -12: the region grows by 7. Every score comes with the reasons.

3. **A proof object, not a number (45 s).**

   ```bash
   cargo run -q -p infinite-chess-cli -- escape-cert src/fixtures/rook-sac-cage.json --defender black
   ```

   Output: `Verification: VALID`, `Outcome: INFINITE STATIC RAY ESCAPE`, a 7-step path and an exit square. The
   certificate has three outcomes (finite cage, infinite escape, unknown), and a separate verifier re-checks every
   certificate the command prints.

4. **The evaluation protocol (90 s).** This is the part to spend time on.

   ```bash
   cargo run -q -p infinite-chess-cli -- trusted-holdout
   ```

   ```text
   ICE-031B trusted holdout: 31 cases (5 confirmatory [3 material-decisive], 24 invariance-negative, 2 protocol-negative)
   Corpus authority: ice031c_holdout_corpus_v1 (sha256 bff14cb5..., pin verified: true)
   Exact targets: 29 | unknown targets: 2 | aligned domains: 29
   Topology recall@1: Available (0.373717948718) | rank correlation: Available (0.662900073705)
   ```

   What each group tests:
   - 5 confirmatory positions are the only ones that count towards the metrics.
   - 24 are the same positions shifted, mirrored or colour-swapped. They may not change the answer, so they
     catch a harness that depends on coordinates or colour.
   - 2 are positions the protocol must refuse (a missing king, a pawn next to promotion). The correct result is
     `unknown` with a blocker code such as `invalid_king_count`, not a score.
   - The reference target is a second, separately written minimax. An independent reviewer rebuilt it from the
     corpus file alone and matched all 29 exact score vectors.

5. **The result, said straight (45 s).** Both the topology treatment and the control put a target-best move first
   in all five confirmatory positions. The printed recall@1 of 0.374 looks low, but it is the ceiling: the metric
   divides by the number of tied best moves (8, 13, 3, 3 and 1), so 0.374 is a perfect score here. The control's
   rank correlation with the reference is a little higher (0.731 against 0.663; 4 eligible cases, two of them colour
   mirrors). So this set does not separate the two, and it is too small and too easy to refute the idea either.
   "I built the measurement so that it could tell me I was wrong. So far it has not told me I am right, and the
   review showed me the test set needs harder positions before it can tell me anything."

6. **The freeze is enforced, not promised (45 s).**

   ```bash
   printf ' ' >> src/fixtures/horizon-deep-capture.json
   cargo test -q -p infinite-chess-core --test frozen_authority_manifest    # fails, names the file and both hashes
   git checkout -- src/fixtures/horizon-deep-capture.json
   cargo run -q -p infinite-chess-cli -- trusted-holdout --json | head -c -1 | sha256sum
   # d9089d2d236b4cde719bf3e9e5ccaa96afb9fdb07a382cf5a9151720e162c8e0, the hash in the manifest
   ```

7. **Optional: the picture (30 s).** `cargo run -p infinite-chess-inspector -- --fixtures-dir src/fixtures`
   opens a desktop view of one position: safe squares, the king's connected regions in colours, boundary leaks
   outlined in yellow, and the ranked candidates with their reasons.

   ![Inspector: bishop diagonal gate fixture](assets/inspector.png)

## Common questions

- *Why freeze a test set with hashes?* Because the person tuning the evaluator is the same person who can edit
  the test set. A pinned corpus plus a byte-identical report means a changed number must show up as a failed test.
- *What exactly is pinned?* Seven frozen data artifacts by SHA-256 (corpus, pin, four excluded horizon fixtures,
  and the frozen report), plus the behaviour: the default run must reproduce the frozen report byte for byte.
  Source file hashes in the manifest are a record of the freeze day; source may change as long as the report does
  not.
- *Why "unknown" instead of a best guess?* A fallback score looks like data. If the budget runs out, the move cap
  is hit, or a rule is unsupported, the case is excluded from the metric and the report says why and how many
  cases were eligible.
- *Is the reference target the truth?* Only inside the declared protocol: depth 2, window radius 4, capture-only
  quiescence depth 1, material scoring with a trapped-king bonus. It is not a full-board optimum. Known limit: at
  depth 3 or more, material can outweigh the trapped-king bonus.
- *What is wrong with the current test set?* Three things, all written down: recall@1 is capped by ties, two of
  five positions are near-impossible to get wrong at the top, and one position is a colour mirror of another, so
  five cases are really four. The next corpus version needs positions where few moves are best.
- *Does it beat anything?* No, and it does not claim to. There is no strength measurement. A comparison with
  HydroChess is planned and not started.
- *How was it built?* Incrementally in bounded research slices, with independent read-only review of the frozen
  evaluation protocol.
- *What a future continuation would need (this lab is archived):* An external or solver-backed target set (the current one is small and written in the same
  repository), then counterexample-guided refinement of the symbolic move families.

## What was found on 15 November 2026 (honest history)

Found by running it from a fresh clone, each now covered by a test or a proof command:

- Nothing in CI enforced the freeze. With the knight's value in the reference evaluator changed from 320 to 321,
  all 259 core tests and 26 CLI tests still passed. `crates/infinite-chess-cli/tests/frozen_report.rs` now fails on
  that change.
- The manifest hashes were only ever checked by hand. `crates/infinite-chess-core/tests/frozen_authority_manifest.rs`
  checks them on every test run.
- `perft-suite`, `adjudicate` and `benchmark` exited 0 with "0 fixtures" when `--fixtures-dir` was mistyped. A
  missing or empty fixtures directory is now an error.
- On a clone with Git's Windows default (`core.autocrlf=true`) the corpus file got CRLF line endings, its hash no
  longer matched the pin, and the evaluation refused to load. `.gitattributes` now stops conversion for the hashed
  files.
- The headline number was easy to misread. Recall@1 of 0.374 is the maximum the metric can reach on this corpus
  (ties in the target), both treatments are at that maximum, and two of the five confirmatory positions can hardly
  be missed (all 8 moves tie in one, 13 of 14 in the other). A test now pins that reading; the fix itself (a top-1
  hit rate, tie-normalised recall, harder positions) belongs to a new corpus version, not to an edit of the frozen
  one.
- The README was updated to document the evaluation protocol and how to verify the freeze.

Not verified on 15 November: the inspector beyond opening it and loading the 30 fixtures (screenshot above), the
HydroChess alignment scripts, the overnight ladder scripts and the Azure plan.
