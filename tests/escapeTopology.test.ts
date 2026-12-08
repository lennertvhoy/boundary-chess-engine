import { describe, expect, it } from 'vitest';
import { loadFixture } from '../src/core/fixtures.js';
import { computeEscapeTopology } from '../src/core/escapeTopology.js';

describe('escape topology', () => {
  it('computes connected safe-region components and boundary leak counts', () => {
    const fixture = loadFixture('src/fixtures/example-containment.json');
    const topology = computeEscapeTopology(fixture.position, 'black', fixture.analysisWindow);

    expect(topology.safety.safeSquareCount).toBeGreaterThan(0);
    expect(topology.components.length).toBeGreaterThan(1);
    expect(topology.kingReachableSafeCount).toBeGreaterThan(0);
    expect(topology.kingReachableBoundaryCount).toBeGreaterThan(0);
  });
});

