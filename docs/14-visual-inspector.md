# Visual Inspector

Date: 2026-06-17

## Purpose

VERIFIED: `infinite-chess-inspector` is an egui/eframe desktop inspector for human-in-the-loop topology analysis.

It is designed to answer:

- where the king can still run;
- which squares are safe or unsafe in the finite window;
- which attack rays create or fail to create a cage;
- which candidate changes the connected king region;
- whether boundary leaks remain open;
- whether simple baselines disagree with topology.

## Run

```bash
cargo run -p infinite-chess-inspector -- --fixtures-dir src/fixtures
```

## Current UI

VERIFIED from build and code inspection:

- fixture selector;
- candidate ranking list;
- before/after toggle;
- window-radius control;
- topology weight controls;
- safe-square overlay;
- unsafe/attacked-square overlay;
- connected component colors;
- boundary leak outline;
- attack-ray overlay;
- candidate move arrow;
- metric panel with before/shown topology and baseline deltas;
- explanation trace panel;
- trace JSON export button.

## Visual Semantics

- Green and component-colored cells: safe king destinations.
- Red cells: unavailable or attacked squares in the finite analysis window.
- Yellow outlines: safe squares touching the artificial window boundary.
- Blue lines: attacking slider rays from the analyzing side.
- Orange arrow: selected candidate move.
- King pieces have a stronger yellow outline.

## Limitations

VERIFIED:

- The inspector builds as a native desktop binary.
- The first version does not include game playback from a full move list.
- It does not implement drag-to-edit positions.
- It does not prove mate or infinite-board containment.

UNKNOWN: Full GUI runtime behavior on all display backends remains unaccepted until Lennert opens and inspects it directly.
