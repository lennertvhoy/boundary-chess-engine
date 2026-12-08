import { describe, expect, it } from 'vitest';
import { rankContainmentMoves } from '../src/core/containmentScore.js';
import { loadFixture } from '../src/core/fixtures.js';

describe('containment scoring', () => {
  it('ranks a topology-improving containment move over drift and invalid royal capture', () => {
    const fixture = loadFixture('src/fixtures/example-containment.json');
    const result = rankContainmentMoves(
      fixture.position,
      fixture.sideToAnalyze,
      fixture.analysisWindow,
      fixture.candidateMoves,
    );

    expect(result.candidates[0].move.id).toBe('close-north-gate');
    expect(result.candidates[0].deltas.kingReachableSafe).toBeGreaterThan(0);
    expect(result.candidates.at(-1)?.semilegal).toBe(false);
    expect(result.candidates.at(-1)?.containmentScore).toBe(Number.NEGATIVE_INFINITY);
  });
});

