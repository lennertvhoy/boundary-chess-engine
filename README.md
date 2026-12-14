# BoundaryChessEngine

> **Research Case Study & Archival Notice:** This repository is an archived Rust research lab built to test whether king-escape topology improves move selection in Infinite Chess. Its primary teaching takeaway (walked through in [docs/WALKTHROUGH.md](docs/WALKTHROUGH.md)) is measurement discipline: how to run a falsifiable evaluation protocol with SHA-256-frozen fixtures (`ICE-031C`, a frozen benchmark snapshot ID), explicit `UNKNOWN` refusals instead of fabricated fallback scores, and independent certificate verifiers, then publish honestly when the data comes back inconclusive. The 294 passing tests verify the methodology, protocol freeze, and certificate checker; they do not establish heuristic superiority.

Rust-first research engine for **Infinite Chess**, focused on artificial boundaries, king escape topology, containment scoring, static escape certificates, and reproducible finite-window evaluation.

![BoundaryChessEngine desktop inspector showing connected safe regions, yellow-outlined boundary leaks, attack rays, and ranked candidate moves](docs/assets/inspector.png)

## Why this exists

Infinite Chess removes natural board edges, so a lone defender king can flee indefinitely unless attacking pieces construct an artificial cage. Standard heuristics assume fixed board corners and edges; here, mating pressure is studied through the shape of the king's safe escape region inside a configurable analysis window.

- **Escape topology over ad-hoc heuristics:** Scores candidate moves by whether they shrink the king's connected safe component, close immediate escape ports, seal finite-window boundary leaks, or split escape corridors, with an explanation trace for every score.
- **Proof objects alongside scores:** Emits tri-state static escape certificates (`finite component`, `infinite static ray escape`, or `unknown`) with typed witnesses checked by an independent verifier.
- **Beyond-window tactics without pretending completeness:** Truncated slider rays are modeled as typed symbolic families whose critical events (captures, checks, line intersections, king contact) can be materialized and searched beyond the window.
- **Measurement built to falsify itself:** A SHA-256-pinned holdout corpus (`authority/`) and a separate bounded reference target let CI verify that numbers cannot silently drift, and report `UNKNOWN` with an explicit blocker rather than fabricating fallback scores.

## Quick start

**Prerequisites:** Stable Rust toolchain (`rustc` + `cargo`, Edition 2024). Node.js 22+ is only needed if you run the frozen TypeScript parity checks.

```bash
# Run the full Rust workspace test suite (core, CLI, manifest freeze, and byte-identical report tests)
cargo test --workspace

# Inspect containment scoring and explanation traces on a single fixture
cargo run -p infinite-chess-cli -- analyze src/fixtures/example-containment.json

# Generate and independently verify a static escape certificate
cargo run -p infinite-chess-cli -- escape-cert src/fixtures/rook-sac-cage.json --defender black

# Run the SHA-256-pinned trusted-holdout evaluation protocol
cargo run -p infinite-chess-cli -- trusted-holdout

# Adjudicate all 30 benchmark fixtures and validate FiniteStandard perft (legal-move node count test) parity
cargo run -p infinite-chess-cli -- adjudicate --fixtures-dir src/fixtures --depth 2 --window 8 --move-cap 200
cargo run -p infinite-chess-cli -- perft-suite --fixtures-dir src/fixtures/perft

# Launch the interactive egui visual inspector
cargo run -p infinite-chess-inspector -- --fixtures-dir src/fixtures
```

For a five-minute guided tour with expected output for every command, see [docs/WALKTHROUGH.md](docs/WALKTHROUGH.md).

## How it works

Rust is the canonical implementation path for all engine work. The original TypeScript prototype stays in `src/` and `tests/` as a frozen reference and parity oracle.

```mermaid
flowchart LR
    fixtures["src/fixtures (30 benchmark + 8 perft)"] --> core
    auth["authority/ (SHA-256 frozen corpus & report)"] --> core
    ts["src/ & tests/ (Frozen TS parity oracle)"] -. parity .-> core

    subgraph workspace["Rust Workspace (Edition 2024)"]
        core["crates/infinite-chess-core"]
        cli["crates/infinite-chess-cli"]
        ui["crates/infinite-chess-inspector"]
        core --> cli
        core --> ui
    end

    cli --> traces["JSON / JSONL traces & verified certificates"]
    ui --> view["Interactive window overlay & weight tuning"]
```

### Workspace layout

| Path | Role |
|---|---|
| `crates/infinite-chess-core` | Sparse coordinate lattice, Infinite Chess Notation (ICN) codec, rays/attacks, king safety map, escape topology, static escape certificates + verifier, symbolic critical-event moves, antisymmetric negamax/quiescence/transposition-table (TT) search, `FiniteStandard` legal moves & perft (legal-move node count test), feature/linear evaluator, and trusted-target holdout harness. |
| `crates/infinite-chess-cli` | CLI for `analyze`, `escape-cert`, `adjudicate`, `benchmark`, `search`, `perft`, `perft-suite`, `match`/`ladder`/`sweep`, and `trusted-holdout`. |
| `crates/infinite-chess-inspector` | `eframe`/`egui` desktop inspector displaying safe/unsafe squares, color-coded connected components, boundary leaks, attack rays, live weight sliders, and JSON trace export. |
| `authority/` | Frozen ICE-031C holdout corpus (`31` cases), corpus pin, authority manifest, and byte-frozen `trusted-holdout` JSON report enforced by CI tests. |
| `src/` & `tests/` | Frozen TypeScript reference prototype (`vitest` + `tsc`) retained for parity verification, plus shared JSON benchmark and perft fixtures. |
| `docs/` | Research notes, algorithm specs, perft validation, HydroChess prior-art notes, and protocol freeze documentation. |

### Key documentation

- [Five-Minute Walkthrough](docs/WALKTHROUGH.md): end-to-end demo commands and expected output.
- [Research Reconstruction](docs/09-research-reconstruction.md) & [Selected Algorithm](docs/10-selected-algorithm.md): escape topology thesis and scoring design.
- [Benchmark Design](docs/11-benchmark-design.md) & [Baseline Comparison](docs/12-baseline-comparison.md): fixture design and baseline comparators.
- [Rust Engine Lab](docs/13-rust-engine-lab.md), [Visual Inspector](docs/14-visual-inspector.md), & [Trace Format](docs/15-trace-format.md): workspace and trace schema details.
- [Legal Move Generation and Perft Validation](docs/25-legal-move-perft-validation.md): `FiniteStandard` completeness verification.
- [Trusted Target Protocol (ICE-031B, benchmark protocol snapshot ID)](docs/27-ice031b-trusted-target-protocol.md) & [Authority Freeze (ICE-031C, frozen benchmark snapshot ID)](docs/28-ice031c-authority-freeze.md): protocol semantics, manifest hashes, and known corpus limits.
- [HydroChess Prior-Art & Interface Notes](docs/21-hydrochess-prior-art-and-benchmark-plan.md): planned comparison notes (not executed).

## Status and limits

**Verified snapshot:**
- **Rust workspace suite:** `294` tests passing (`259` core unit tests, `5` `frozen_authority_manifest` checks, `26` `cli_smoke` tests, and `4` `frozen_report` tests), formatting clean, and `clippy -D warnings` clean. These verify the protocol, freeze, and certificate checker, not heuristic playing strength.
- **Legality & certificates:** Window-bounded candidates are legality-classified (movement, obstruction, own-king exposure); `FiniteStandard` mode has complete legal move generation validated by perft; `escape-cert` runs an independent verifier on every emitted certificate.
- **Frozen ICE-031C evaluation (`authority/ice031c-authority-manifest.json`):** CI enforces that all seven frozen data artifacts match their SHA-256 hashes and that `trusted-holdout --json` reproduces `authority/ice031c-frozen-report.json` byte for byte:

```bash
cargo test -p infinite-chess-core --test frozen_authority_manifest
cargo test -p infinite-chess-cli --test frozen_report
cargo run -q -p infinite-chess-cli -- trusted-holdout --json | head -c -1 | sha256sum
# d9089d2d236b4cde719bf3e9e5ccaa96afb9fdb07a382cf5a9151720e162c8e0
```

**Honest reading of the frozen evaluation:** On the 5 confirmatory synthetic positions (out of 31 total: 5 confirmatory, 24 shift/mirror/color-swap invariance cases, and 2 protocol-negative cases), both the topology-aware treatment and the control rank a target-best move first every time. The printed `recall@1` of `0.374` is the mathematical ceiling on this corpus because it divides by the count of tied best moves (`8, 13, 3, 3, 1`), not a 37 % hit rate. The control's rank correlation with the bounded reference target is slightly higher (`0.731` vs `0.663` over 4 eligible cases, two of which are color mirrors). This corpus does **not** show that topology evaluation improves move selection, and it is too small to show that it does not. See [docs/28-ice031c-authority-freeze.md](docs/28-ice031c-authority-freeze.md).

**What this repository does not claim:**
- It is **not** a full playing engine and makes no playing-strength claim.
- It does **not** generate all legal moves on the unbounded board (`InfiniteResearch` mode is bounded by the analysis window; only `FiniteStandard` mode is complete).
- It does **not** prove checkmate.
- It does **not** beat HydroChess or human players (a HydroChess benchmark is documented as future work, not executed).
- It does **not** automate live-site play or use scraped community data.

## Development and verification

```bash
# Rust checks (canonical path; mirrors .github/workflows/ci.yml)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Frozen TypeScript parity oracle (sanity checks only)
npm ci
npm test
npm run typecheck
```

## License and attribution

Licensed under the **GNU Affero General Public License v3.0 or later** ([LICENSE](LICENSE), SPDX: `AGPL-3.0-or-later`).

The official [infinitechess.org](https://infinitechess.org/) reference rules and codebase are licensed under AGPL-3.0; this repository preserves that copyleft license posture and upstream attribution.
