# ICE-031C — Authority Freeze and Expanded De-Biased Holdout

Date: 2026-10-09. Frozen artifacts live in `authority/`.

## What changed relative to ICE-031B (docs/27)

The bounded target protocol (`ice031b_trusted_target_v1`) is unchanged. What
changed is the corpus and its authority status:

- The corpus is no longer hardcoded in Rust. It is a frozen data artifact,
  `authority/ice031c-holdout-corpus-v1.json`, pinned by SHA-256 in
  `authority/ice031c-corpus-pin.json`. `crates/infinite-chess-core/src/holdout_corpus.rs`
  embeds both via `include_str!`, recomputes the hash at load, and fails
  closed on drift, duplicate coordinates, or unknown vocabulary.
- Corpus shape: 5 bases (neutral-material-tie, harmful-topology-tactical-trap,
  clean-material-capture, clean-material-capture-black, pawn-capture-tactic)
  x per-base transform lists + 2 protocol negatives = 31 cases. Identity
  transforms are confirmatory; translations/reflections/color swaps are
  invariance negative controls excluded from primary metrics; the pawn base
  documents why reflection_y and deep down-translations are protocol-invalid
  for it (promotion-sensitive half-plane).
- The three material-decisive bases give exact non-constant target vectors,
  so recall@k and rank correlation have eligible confirmatory cases.
- `authority/ice031c-authority-manifest.json` freezes hashes of corpus, pin,
  implementation files, the four horizon fixtures (excluded exploratory
  stratum), and the frozen report (`authority/ice031c-frozen-report.json`),
  with the frozen envelope (depth 2, radius 4, cap 200, budget 20000, q1).
- Independent read-only adversarial review:
  APPROVE-WITH-NOTES; all findings dispositioned pre-freeze or documented as known limits.

## Authority boundary

"Independently owned" here means a frozen artifact that cannot drift with
implementation edits plus independent adversarial review of the freeze. It is
still repository-resident and local-only (uncommitted, unpushed, not
CI-verified). No external third-party corpus authority, solve-rate, efficacy,
or strength claim is made.

## What CI enforces (added 2026-11-15)

Until 2026-11-15 the freeze was checked by hand. Two test files now run with `cargo test --workspace`:

- `crates/infinite-chess-core/tests/frozen_authority_manifest.rs`: the seven frozen artifacts
  (corpus, pin, four excluded horizon fixtures, and frozen report) must match the
  manifest hashes; pin, manifest and the corpus bytes compiled into the library must agree.
- `crates/infinite-chess-cli/tests/frozen_report.rs`: the default `trusted-holdout` run must reproduce the frozen
  report byte for byte, on stdout and through `--output`.

Policy: frozen data artifacts never change. Implementation files may change with later slices as long as the
frozen report is reproduced; the `implementation` hashes in the manifest are a record of the freeze day and their
drift is printed by the test, not failed. A change that alters the report needs a new corpus/manifest version next
to v1, never an edit of v1.

`.gitattributes` disables line-ending conversion for `authority/` and `src/fixtures/`; with Git's
Windows default (`core.autocrlf=true`) the corpus bytes changed and the pin check refused to load.

See [docs/WALKTHROUGH.md](WALKTHROUGH.md) for how to read the frozen metrics and what the v1 corpus can and cannot show.
