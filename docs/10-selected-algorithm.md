# Selected Algorithm

Date: 2026-06-17

## Research Question

What is the non-obvious algorithmic leverage point in Infinite Chess that humans are likely bad at, classical chess engines do not directly solve, and a small project can prototype before training a large model?

## Candidate Wedges

| Candidate | Why Infinite Chess specific | Human weakness | Computation needed | 1-2 week testability | Data dependency | How it fails | Cheapest falsifier |
|---|---|---|---|---|---|---|---|
| King escape topology | No board edge means mate depends on escape-region collapse. | Misjudging whether a king can run forever. | Attack maps, finite windows, safe-square graph components. | High. | Low. | Overvalues local cages that leak outside the window. | Fails to rank obvious cage moves over drift in curated positions. |
| Artificial-edge construction | Strong moves create walls/corridors that replace board edges. | Underseeing quiet wall-building moves. | Ray barriers, gate squares, boundary leak counting. | High. | Low. | Creates pretty walls that do not affect the reachable king component. | Boundary leak count does not improve on artificial-edge fixtures. |
| Ray-graph domination | Infinite sliders create long x-rays and blocker-sensitive domination. | Missing far ray intersections and blocker changes. | Organized line graph, intersection scoring, blocker deltas. | High. | Low. | Produces phantom threats if the king can sidestep. | Ray score rises while escape topology remains unchanged. |
| Finite tactical bubble extraction | Practical tactics live in finite bubbles around kings/promotion fronts. | Poorly separating relevant local tactics from infinite noise. | Window selection, attack closure, candidate extraction. | Medium. | Low. | Bubble too small misses a quiet long move. | A composed fixture requires an outside-window first move. |
| Proof-carrying mate-net search | Mate-in-n is decidable, so bounded mate nets can be searched with proof numbers. | Missing quiet mate-net moves. | PN/DFPN, candidate filter, transposition table. | Medium. | Low. | Candidate filter unsound or search explodes. | Solves fewer mate positions than plain alpha-beta at equal time. |
| Sparse influence-field evaluation | Influence gradients replace fixed piece-square tables on an edgeless board. | Overvaluing material and undervaluing spatial control. | Attack density over sparse windows, distance fields. | High. | Low. | Becomes generic mobility with new names. | Does not improve ranking over material+mobility baseline. |
| Containment-first search ordering | Search strongest candidate moves first when they shrink the defender's connected safe region. | Humans and alpha-beta both waste time on material moves. | Topology scoring, move ordering hooks. | High after a move generator exists. | Low. | Bad ordering hides tactics or material losses. | Increases node count or misses known tactical solutions. |
| Human blunder mining | Exploit recurring human errors in escape/cage positions. | Real-player blind spots. | Legal data collection, clustering, labels. | Low now. | High. | Illegal/unavailable data or overfits small sample. | No consented dataset can be obtained. |

## Selected Primary Thesis

We believe an Infinite Chess engine can gain a non-human advantage by evaluating **king escape topology**: a move is strategically promising when it reduces the opponent king's connected safe region, closes boundary leaks, or splits escape corridors faster than it gives up material or initiative. Classical engines inherit board-edge mating intuition; Infinite Chess requires constructing artificial edges from rays, blockers, and controlled gates. The first falsifiable prototype should therefore score semilegal candidate actions by the delta they create in a finite safe-square graph around the defender king, while explicitly reporting remaining boundary leaks so it does not claim mate.

## Why This Thesis Was Chosen

- It is specific to Infinite Chess: the absence of natural board edges makes escape topology central.
- It can be tested without human game data.
- It exposes a concrete object: safe squares, connected components, boundary leak count, and immediate king escape ports.
- It can become a move-ordering or evaluation layer later without replacing legal move generation or search.
- It improves on a naive "king legal move count" by measuring the connected region reachable through multiple king moves inside a window.

## Falsifiable Prototype Claim

Given curated positions with candidate actions, a topology layer should rank moves that shrink or split the defender king's reachable safe region above quiet drift, fake royal captures, and local checks that leave boundary leaks.

## Falsifiers

- The selected move frequently increases the king-reachable region on containment fixtures.
- False-positive fixtures show high scores for undefended adjacent sacrifices without a trace that exposes the risk.
- Open-boundary fixtures report strong containment despite many boundary leaks.
- Adding the layer to a future search worsens solve rate or move ordering against a baseline.

## Prototype Boundary

The current implementation is a research layer, not a full chess engine. It uses sparse standard-piece coordinates, basic movement/obstruction semilegal checks for candidate actions, finite analysis windows, attack maps, king safe-square maps, connected components, boundary leak counts, and a containment score. It does not generate all legal moves, prove checkmate, play games, use live-site automation, or claim human-beating strength.

