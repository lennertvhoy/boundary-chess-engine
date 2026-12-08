# Move-Cap and Evaluator Findings

## Is move_cap=50 too low?

**Yes, for window-8 / 20-ply analysis.** The overnight sweep showed move-cap hits were universal at `move_cap=50` in slow settings. This slice's targeted search sweep confirms that `move_cap=50` truncates the root move list on hard fixtures and that raising the cap changes the selected move in several cases.

At depth 2, `move_cap=100` was enough to avoid cap hits on all ten hard fixtures. At depth 3, cap hits still occurred at `move_cap=100` and sometimes at `200`.

## Does raising move cap improve move quality or only cost time?

**It changes moves; whether it improves quality is unproven.**

Fixtures where the best move changed when the cap was raised:

- `material-vs-containment-tradeoff` (depth 2 and depth 3)
- `mobility-region-tension` (depth 2 and depth 3)
- `example-containment` (depth 3 only)
- `component-split` (depth 3 only)

There is no ground-truth oracle in these fixtures, so "better" cannot be asserted. The only honest statement is that the lower cap was artificially removing candidates that the search could not evaluate.

Cost: doubling the cap from 50 to 100 roughly doubles nodes at depth 2; further increases add little. At depth 3 the cost is much steeper (up to ~4.5× from cap=50 to cap=400).

## Is depth-3 still not worth it?

**Still not worth it for routine analysis.** Depth-3 is 10–60× slower than depth-2 and continues to change moves as the cap grows. The eval cache saves ~40% of leaf evaluations under iterative deepening but does not reduce wall time because move generation and qsearch dominate. Until a cheaper evaluator makes depth-3 roughly 3× faster, it should remain an opt-in research profile.

## Does caching/cheap eval change the decision?

**The current eval cache does not change the depth-3 decision.** It preserves correctness and saves evaluation calls in iterative deepening, but the bottleneck is repeated move generation and attack-map computation, not repeated evaluation of identical positions. A cheaper evaluator (e.g., cached attack maps, material-only fast path) would be a stronger lever than the current cache.

## What should NA-012 be?

Two candidate next slices:

1. **Cheaper leaf evaluator spike.** Cache attack maps or add a material-only fast evaluator. Decision gate: depth-3 must become at least 3× faster before it can be promoted from an opt-in research profile.
2. **Full legal move generation (NA-005).** Implement castling, en passant, promotion so the engine can eventually play real games.

**Recommendation:** Run the cheaper-evaluator spike first. It is the direct follow-up to the NA-011 finding that the engine is evaluator-bound. If the spike fails the 3× gate, return to NA-005 with no time lost.

## Honest limits

- Adaptive caps do not guarantee finding the best move.
- The eval cache is unbounded during a single search.
- No engine-strength claim is made.
- No full legal move generation is claimed.
- No mate or forced-win claims are made.
