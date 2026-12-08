import { describe, expect, it } from 'vitest';
import { coord, coordKey, windowAround } from '../src/core/coordinates.js';
import { calculateKingSafetyMap } from '../src/core/kingSafety.js';
import { Position } from '../src/core/position.js';

describe('king safety maps', () => {
  it('excludes occupied friendly squares and attacked squares from the defender safe region', () => {
    const position = Position.fromPieces([
      { type: 'king', color: 'black', coord: coord(0, 0) },
      { type: 'king', color: 'white', coord: coord(6, 6) },
      { type: 'rook', color: 'white', coord: coord(0, 2) },
      { type: 'pawn', color: 'black', coord: coord(1, 0) },
    ]);
    const safety = calculateKingSafetyMap(position, 'black', windowAround(coord(0, 0), 2));

    expect(safety.safeSquares.has(coordKey(coord(0, 1)))).toBe(false);
    expect(safety.safeSquares.has(coordKey(coord(1, 0)))).toBe(false);
    expect(safety.safeSquares.has(coordKey(coord(-1, -1)))).toBe(true);
    expect(safety.immediateEscapeSquares.length).toBeGreaterThan(0);
  });
});

