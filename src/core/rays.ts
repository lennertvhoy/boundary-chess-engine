import {
  type Coord,
  type CoordInput,
  KING_DELTAS,
  addCoord,
  asCoord,
  chebyshevDistance,
  coord,
  sameCoord,
  sign,
  subtractCoord,
} from './coordinates.js';
import type { Color, PieceType, PlacedPiece } from './pieces.js';
import type { Position } from './position.js';

export interface AttackOptions {
  readonly ignoreCoord?: CoordInput;
}

const KNIGHT_DELTAS: readonly Coord[] = [
  coord(-2, 1),
  coord(-1, 2),
  coord(1, 2),
  coord(2, 1),
  coord(-2, -1),
  coord(-1, -2),
  coord(1, -2),
  coord(2, -1),
];

const ROOK_DIRECTIONS = [coord(1, 0), coord(-1, 0), coord(0, 1), coord(0, -1)];
const BISHOP_DIRECTIONS = [
  coord(1, 1),
  coord(-1, -1),
  coord(1, -1),
  coord(-1, 1),
];

export function sliderDirections(type: PieceType): readonly Coord[] {
  if (type === 'rook') return ROOK_DIRECTIONS;
  if (type === 'bishop') return BISHOP_DIRECTIONS;
  if (type === 'queen') return [...ROOK_DIRECTIONS, ...BISHOP_DIRECTIONS];
  return [];
}

export function pathClear(
  position: Position,
  from: CoordInput,
  to: CoordInput,
  step: CoordInput,
  options: AttackOptions = {},
): boolean {
  let cursor = addCoord(from, step);
  const target = asCoord(to);
  const delta = asCoord(step);

  while (!sameCoord(cursor, target)) {
    if (!options.ignoreCoord || !sameCoord(cursor, options.ignoreCoord)) {
      if (position.has(cursor)) return false;
    }
    cursor = coord(cursor.x + delta.x, cursor.y + delta.y);
  }

  return true;
}

function sliderStepIfAttacks(type: PieceType, from: CoordInput, target: CoordInput): Coord | null {
  const delta = subtractCoord(target, from);
  if (delta.x === 0n && delta.y === 0n) return null;

  const absX = delta.x < 0n ? -delta.x : delta.x;
  const absY = delta.y < 0n ? -delta.y : delta.y;
  const rookAligned = delta.x === 0n || delta.y === 0n;
  const bishopAligned = absX === absY;

  if (type === 'rook' && !rookAligned) return null;
  if (type === 'bishop' && !bishopAligned) return null;
  if (type === 'queen' && !rookAligned && !bishopAligned) return null;
  if (!['rook', 'bishop', 'queen'].includes(type)) return null;

  return coord(sign(delta.x), sign(delta.y));
}

export function attacksSquare(
  position: Position,
  attacker: PlacedPiece,
  target: CoordInput,
  options: AttackOptions = {},
): boolean {
  if (options.ignoreCoord && sameCoord(attacker.coord, options.ignoreCoord)) return false;
  if (sameCoord(attacker.coord, target)) return false;

  const delta = subtractCoord(target, attacker.coord);

  if (attacker.type === 'king') return chebyshevDistance(attacker.coord, target) === 1n;

  if (attacker.type === 'knight') {
    return KNIGHT_DELTAS.some((knightDelta) => sameCoord(knightDelta, delta));
  }

  if (attacker.type === 'pawn') {
    const forward = attacker.color === 'white' ? 1n : -1n;
    return delta.y === forward && (delta.x === 1n || delta.x === -1n);
  }

  const step = sliderStepIfAttacks(attacker.type, attacker.coord, target);
  if (!step) return false;
  return pathClear(position, attacker.coord, target, step, options);
}

export function isSquareAttackedBy(
  position: Position,
  target: CoordInput,
  attackingColor: Color,
  options: AttackOptions = {},
): boolean {
  return position
    .piecesByColor(attackingColor)
    .some((attacker) => attacksSquare(position, attacker, target, options));
}

export function attackedSquaresInWindow(
  position: Position,
  attackingColor: Color,
  squares: readonly Coord[],
): Set<string> {
  const attacked = new Set<string>();
  for (const square of squares) {
    if (isSquareAttackedBy(position, square, attackingColor)) {
      attacked.add(`${square.x},${square.y}`);
    }
  }
  return attacked;
}

export { KING_DELTAS, KNIGHT_DELTAS };

