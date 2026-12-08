import { describe, expect, it } from 'vitest';
import {
  chebyshevDistance,
  coord,
  coordKey,
  gcd,
  parseCoordKey,
  sameCoord,
  unitStepBetween,
  windowAround,
} from '../src/core/coordinates.js';

describe('coordinates', () => {
  it('creates stable equality keys for sparse board coordinates', () => {
    expect(coordKey(coord(-12, 34))).toBe('-12,34');
    expect(sameCoord(parseCoordKey('-12,34'), coord(-12n, 34n))).toBe(true);
  });

  it('computes line unit steps and distances', () => {
    expect(unitStepBetween(coord(-4, -2), coord(2, 4))).toEqual(coord(1, 1));
    expect(unitStepBetween(coord(2, 4), coord(-4, -2))).toEqual(coord(-1, -1));
    expect(chebyshevDistance(coord(-4, 1), coord(2, -3))).toBe(6n);
    expect(gcd(24n, -18n)).toBe(6n);
  });

  it('builds finite analysis windows around an unbounded-board coordinate', () => {
    expect(windowAround(coord(5, -2), 3)).toEqual({
      minX: 2n,
      maxX: 8n,
      minY: -5n,
      maxY: 1n,
    });
  });
});

