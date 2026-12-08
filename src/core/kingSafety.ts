import {
  type AnalysisWindow,
  type Coord,
  KING_DELTAS,
  addCoord,
  coordInWindow,
  coordKey,
  coordsInWindow,
  isBoundarySquare,
  sameCoord,
} from './coordinates.js';
import { type Color, opposite } from './pieces.js';
import type { Position } from './position.js';
import { isSquareAttackedBy } from './rays.js';

export type SafeSquareKind = 'empty' | 'current-king' | 'capture';

export interface SafeSquare {
  readonly coord: Coord;
  readonly key: string;
  readonly kind: SafeSquareKind;
  readonly boundary: boolean;
}

export interface KingSafetyMap {
  readonly defender: Color;
  readonly attacker: Color;
  readonly king: Coord;
  readonly window: AnalysisWindow;
  readonly safeSquares: Map<string, SafeSquare>;
  readonly safeSquareCount: number;
  readonly immediateEscapeSquares: SafeSquare[];
  readonly currentSquareSafe: boolean;
}

export function isKingDestinationSafe(
  position: Position,
  defender: Color,
  square: Coord,
  window: AnalysisWindow,
): SafeSquare | null {
  if (!coordInWindow(square, window)) return null;

  const attacker = opposite(defender);
  const defenderKing = position.findKing(defender);
  const attackerKing = position.findKing(attacker);
  const occupant = position.get(square);

  if (occupant?.color === defender && !sameCoord(square, defenderKing.coord)) return null;
  if (sameCoord(square, attackerKing.coord)) return null;
  if (isSquareAttackedBy(position, square, attacker)) return null;
  if (attackerKing && KING_DELTAS.some((delta) => sameCoord(addCoord(attackerKing.coord, delta), square))) {
    return null;
  }

  if (sameCoord(square, defenderKing.coord)) {
    return {
      coord: square,
      key: coordKey(square),
      kind: 'current-king',
      boundary: isBoundarySquare(square, window),
    };
  }

  if (occupant?.color === attacker) {
    const protectedByOtherAttacker = isSquareAttackedBy(position, square, attacker, {
      ignoreCoord: square,
    });
    if (protectedByOtherAttacker) return null;
    return {
      coord: square,
      key: coordKey(square),
      kind: 'capture',
      boundary: isBoundarySquare(square, window),
    };
  }

  return {
    coord: square,
    key: coordKey(square),
    kind: 'empty',
    boundary: isBoundarySquare(square, window),
  };
}

export function calculateKingSafetyMap(
  position: Position,
  defender: Color,
  window: AnalysisWindow,
): KingSafetyMap {
  const king = position.findKing(defender);
  const safeSquares = new Map<string, SafeSquare>();

  for (const square of coordsInWindow(window)) {
    const safe = isKingDestinationSafe(position, defender, square, window);
    if (safe) safeSquares.set(safe.key, safe);
  }

  const immediateEscapeSquares = KING_DELTAS.map((delta) => addCoord(king.coord, delta))
    .map((square) => safeSquares.get(coordKey(square)))
    .filter((square): square is SafeSquare => Boolean(square));

  return {
    defender,
    attacker: opposite(defender),
    king: king.coord,
    window,
    safeSquares,
    safeSquareCount: safeSquares.size,
    immediateEscapeSquares,
    currentSquareSafe: safeSquares.has(coordKey(king.coord)),
  };
}

