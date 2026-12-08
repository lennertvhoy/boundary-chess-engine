import {
  type Coord,
  type CoordInput,
  asCoord,
  chebyshevDistance,
  coord,
  coordKey,
  formatCoord,
  gcd,
  sameCoord,
  subtractCoord,
} from './coordinates.js';
import {
  type Color,
  type Piece,
  type PlacedPiece,
  pieceFromSymbol,
  symbolFromPiece,
} from './pieces.js';

export interface CandidateMove {
  readonly id?: string;
  readonly from: Coord;
  readonly to: Coord;
  readonly note?: string;
}

export interface AppliedCandidate {
  readonly position: Position;
  readonly movedPiece?: Piece;
  readonly capturedPiece?: Piece;
  readonly warnings: string[];
  readonly semilegal: boolean;
}

export class Position {
  private readonly pieces: Map<string, Piece>;

  constructor(pieces: Iterable<[CoordInput | string, Piece]> = []) {
    this.pieces = new Map();
    for (const [square, piece] of pieces) {
      const key = typeof square === 'string' ? square : coordKey(square);
      this.pieces.set(key, { ...piece });
    }
  }

  static fromPieces(pieces: PlacedPiece[]): Position {
    return new Position(pieces.map((piece) => [piece.coord, piece]));
  }

  static fromCompactIcn(position: string): Position {
    const pieces: Array<[Coord, Piece]> = [];
    const tokens = position
      .split('|')
      .map((token) => token.trim())
      .filter(Boolean);

    for (const rawToken of tokens) {
      const token = rawToken.endsWith('+') ? rawToken.slice(0, -1) : rawToken;
      const match = /^([A-Za-z]+)(-?\d+),(-?\d+)$/.exec(token);
      if (!match) throw new Error(`Invalid compact position token: ${rawToken}`);
      const piece = pieceFromSymbol(match[1]);
      pieces.push([coord(match[2], match[3]), piece]);
    }

    return new Position(pieces);
  }

  clone(): Position {
    return new Position(this.pieces);
  }

  get(square: CoordInput): Piece | undefined {
    return this.pieces.get(coordKey(square));
  }

  has(square: CoordInput): boolean {
    return this.pieces.has(coordKey(square));
  }

  set(square: CoordInput, piece: Piece): void {
    this.pieces.set(coordKey(square), { ...piece });
  }

  remove(square: CoordInput): Piece | undefined {
    const key = coordKey(square);
    const piece = this.pieces.get(key);
    this.pieces.delete(key);
    return piece;
  }

  allPieces(): PlacedPiece[] {
    return [...this.pieces.entries()].map(([key, piece]) => {
      const [x, y] = key.split(',');
      return { ...piece, coord: coord(x, y) };
    });
  }

  piecesByColor(color: Color): PlacedPiece[] {
    return this.allPieces().filter((piece) => piece.color === color);
  }

  findKing(color: Color): PlacedPiece {
    const king = this.piecesByColor(color).find((piece) => piece.type === 'king');
    if (!king) throw new Error(`No ${color} king in position`);
    return king;
  }

  toCompactIcn(): string {
    return this.allPieces()
      .sort((a, b) => {
        const dy = Number(a.coord.y - b.coord.y);
        if (dy !== 0) return dy;
        return Number(a.coord.x - b.coord.x);
      })
      .map((piece) => `${symbolFromPiece(piece)}${formatCoord(piece.coord)}`)
      .join('|');
  }

  applyCandidateMove(move: CandidateMove, sideToMove: Color): AppliedCandidate {
    const from = asCoord(move.from);
    const to = asCoord(move.to);
    const next = this.clone();
    const warnings: string[] = [];
    const movingPiece = next.get(from);

    if (!movingPiece) {
      return {
        position: next,
        warnings: [`No piece at ${formatCoord(from)}.`],
        semilegal: false,
      };
    }

    if (movingPiece.color !== sideToMove) {
      return {
        position: next,
        movedPiece: movingPiece,
        warnings: [
          `Piece at ${formatCoord(from)} is ${movingPiece.color}, not ${sideToMove}.`,
        ],
        semilegal: false,
      };
    }

    const destination = next.get(to);
    if (destination?.color === sideToMove) {
      return {
        position: next,
        movedPiece: movingPiece,
        warnings: [`Destination ${formatCoord(to)} is occupied by a friendly piece.`],
        semilegal: false,
      };
    }
    if (destination?.type === 'king') {
      return {
        position: next,
        movedPiece: movingPiece,
        capturedPiece: destination,
        warnings: [`Candidate ${formatCoord(from)}>${formatCoord(to)} captures a king; this prototype does not model royal-capture moves as legal chess moves.`],
        semilegal: false,
      };
    }

    const movementWarning = this.validateBasicMovement(from, to, movingPiece, destination);
    if (movementWarning) {
      return {
        position: next,
        movedPiece: movingPiece,
        capturedPiece: destination,
        warnings: [movementWarning],
        semilegal: false,
      };
    }

    const capturedPiece = destination;
    next.remove(from);
    next.remove(to);
    next.set(to, movingPiece);

    return {
      position: next,
      movedPiece: movingPiece,
      capturedPiece,
      warnings,
      semilegal: true,
    };
  }

  private validateBasicMovement(
    from: Coord,
    to: Coord,
    movingPiece: Piece,
    destination: Piece | undefined,
  ): string | null {
    const delta = subtractCoord(to, from);
    if (delta.x === 0n && delta.y === 0n) return 'Candidate has identical source and destination.';

    if (movingPiece.type === 'king') {
      return chebyshevDistance(from, to) === 1n
        ? null
        : `King cannot move from ${formatCoord(from)} to ${formatCoord(to)} in one step.`;
    }

    if (movingPiece.type === 'knight') {
      const ax = delta.x < 0n ? -delta.x : delta.x;
      const ay = delta.y < 0n ? -delta.y : delta.y;
      return (ax === 1n && ay === 2n) || (ax === 2n && ay === 1n)
        ? null
        : `Knight cannot move from ${formatCoord(from)} to ${formatCoord(to)}.`;
    }

    if (movingPiece.type === 'pawn') {
      const forward = movingPiece.color === 'white' ? 1n : -1n;
      const startRank = movingPiece.color === 'white' ? 2n : 7n;
      const oneForward = delta.x === 0n && delta.y === forward && !destination;
      if (oneForward) return null;

      const twoForward =
        delta.x === 0n &&
        delta.y === forward * 2n &&
        from.y === startRank &&
        !destination &&
        !this.has(coord(from.x, from.y + forward));
      if (twoForward) return null;

      const capture =
        (delta.x === 1n || delta.x === -1n) &&
        delta.y === forward &&
        Boolean(destination && destination.color !== movingPiece.color);
      return capture ? null : `Pawn candidate ${formatCoord(from)}>${formatCoord(to)} is not a basic pawn move.`;
    }

    const ax = delta.x < 0n ? -delta.x : delta.x;
    const ay = delta.y < 0n ? -delta.y : delta.y;
    const rookAligned = delta.x === 0n || delta.y === 0n;
    const bishopAligned = ax === ay;
    const validSlider =
      (movingPiece.type === 'rook' && rookAligned) ||
      (movingPiece.type === 'bishop' && bishopAligned) ||
      (movingPiece.type === 'queen' && (rookAligned || bishopAligned));

    if (!validSlider) {
      return `${movingPiece.type} cannot move from ${formatCoord(from)} to ${formatCoord(to)} by its basic movement.`;
    }

    const divisor = gcd(delta.x, delta.y);
    const step = coord(delta.x / divisor, delta.y / divisor);
    let cursor = coord(from.x + step.x, from.y + step.y);
    while (!sameCoord(cursor, to)) {
      if (this.has(cursor)) {
        return `Slider path from ${formatCoord(from)} to ${formatCoord(to)} is blocked at ${formatCoord(cursor)}.`;
      }
      cursor = coord(cursor.x + step.x, cursor.y + step.y);
    }

    return null;
  }
}
