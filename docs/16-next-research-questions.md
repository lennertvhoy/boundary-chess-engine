# Next Research Questions

Date: 2026-06-17

## Immediate Questions

1. Does topology ranking stay stable across window radii 3 through 8?
2. Which fixtures flip when adjacent-piece tactical safety is weighted more heavily?
3. Can full legal move generation remove the worst false positives without destroying useful topology signal?
4. Which disagreement fixtures should be promoted into golden tests?
5. Can topology improve move ordering inside a shallow search, rather than as a standalone scorer?

## Falsifiers

- If topology keeps preferring obviously loose queen moves after tactical-safety integration, revise or reject the score.
- If window-radius changes flip most rankings, topology needs scale-aware uncertainty rather than a single score.
- If legal move generation removes most high-scoring candidates, the current fixture design is too semilegal and must be rebuilt.
- If simple material/mobility baselines match or beat topology after more fixtures, topology may be ornamental rather than useful.

## Next Implementation Slices

- Window sensitivity CLI report.
- Legal move generation spike for Classical standard pieces.
- Tactical safety baseline: attacked moved piece, defended moved piece, king recapture, hanging high-value piece.
- Inspector position-editing and trace playback.
- Search integration experiment with topology as move-ordering only.

## Safety Boundaries

VERIFIED:

- No live rated play automation is allowed.
- No stealth site interaction is allowed.
- No community data scraping is allowed without verified permission.
- No strength claim is allowed without direct measurement.

UNKNOWN: Official HydroChess internals and public practice-position provenance still need deeper review before imported benchmark claims.
