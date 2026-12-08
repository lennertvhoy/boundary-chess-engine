export type Color = 'white' | 'black';

export type PieceType = 'king' | 'queen' | 'rook' | 'bishop' | 'knight' | 'pawn';

export interface Piece {
  readonly type: PieceType;
  readonly color: Color;
}

export interface PlacedPiece extends Piece {
  readonly coord: import('./coordinates.js').Coord;
}

const WHITE_SYMBOLS: Record<PieceType, string> = {
  king: 'K',
  queen: 'Q',
  rook: 'R',
  bishop: 'B',
  knight: 'N',
  pawn: 'P',
};

const BLACK_SYMBOLS: Record<PieceType, string> = {
  king: 'k',
  queen: 'q',
  rook: 'r',
  bishop: 'b',
  knight: 'n',
  pawn: 'p',
};

const SYMBOL_TO_TYPE: Record<string, PieceType> = {
  K: 'king',
  Q: 'queen',
  R: 'rook',
  B: 'bishop',
  N: 'knight',
  P: 'pawn',
};

export const PIECE_VALUES: Record<PieceType, number> = {
  pawn: 100,
  knight: 320,
  bishop: 330,
  rook: 500,
  queen: 900,
  king: 20000,
};

export function opposite(color: Color): Color {
  return color === 'white' ? 'black' : 'white';
}

export function pieceFromSymbol(symbol: string): Piece {
  if (symbol.length !== 1) {
    throw new Error(`Unsupported piece symbol for first prototype: ${symbol}`);
  }
  const upper = symbol.toUpperCase();
  const type = SYMBOL_TO_TYPE[upper];
  if (!type) throw new Error(`Unsupported piece symbol: ${symbol}`);
  return { type, color: symbol === upper ? 'white' : 'black' };
}

export function symbolFromPiece(piece: Piece): string {
  return piece.color === 'white' ? WHITE_SYMBOLS[piece.type] : BLACK_SYMBOLS[piece.type];
}

export function formatPiece(piece: Piece): string {
  return `${piece.color} ${piece.type}`;
}

