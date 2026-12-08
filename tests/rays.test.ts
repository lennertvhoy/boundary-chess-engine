import { describe, expect, it } from 'vitest';
import { coord } from '../src/core/coordinates.js';
import { Position } from '../src/core/position.js';
import { attacksSquare, isSquareAttackedBy, pathClear } from '../src/core/rays.js';

describe('attack rays and piece attacks', () => {
  it('blocks sliding attacks on occupied intermediate squares', () => {
    const blocked = Position.fromPieces([
      { type: 'rook', color: 'white', coord: coord(0, 0) },
      { type: 'pawn', color: 'white', coord: coord(0, 2) },
      { type: 'king', color: 'black', coord: coord(0, 4) },
      { type: 'king', color: 'white', coord: coord(5, 5) },
    ]);
    const rook = blocked.piecesByColor('white').find((piece) => piece.type === 'rook')!;

    expect(pathClear(blocked, coord(0, 0), coord(0, 4), coord(0, 1))).toBe(false);
    expect(attacksSquare(blocked, rook, coord(0, 4))).toBe(false);
  });

  it('recognizes unblocked rook, bishop, knight, and pawn attacks', () => {
    const position = Position.fromPieces([
      { type: 'rook', color: 'white', coord: coord(0, 0) },
      { type: 'bishop', color: 'white', coord: coord(3, 3) },
      { type: 'knight', color: 'white', coord: coord(-2, -1) },
      { type: 'pawn', color: 'black', coord: coord(2, 2) },
      { type: 'king', color: 'white', coord: coord(8, 8) },
      { type: 'king', color: 'black', coord: coord(0, 4) },
    ]);

    expect(isSquareAttackedBy(position, coord(0, 4), 'white')).toBe(true);
    expect(isSquareAttackedBy(position, coord(2, 1), 'white')).toBe(false);
    expect(isSquareAttackedBy(position, coord(0, 0), 'black')).toBe(false);
    expect(isSquareAttackedBy(position, coord(4, 4), 'white')).toBe(true);
    expect(isSquareAttackedBy(position, coord(0, 4), 'white', { ignoreCoord: coord(0, 0) })).toBe(false);
    expect(isSquareAttackedBy(position, coord(0, 1), 'white')).toBe(true);
    expect(isSquareAttackedBy(position, coord(1, 1), 'black')).toBe(true);
  });
});
