import { readFileSync } from 'node:fs';
import { type AnalysisWindow, type CoordInput, asCoord, coord, windowAround } from './coordinates.js';
import { type Color, pieceFromSymbol } from './pieces.js';
import { type CandidateMove, Position } from './position.js';

export interface JsonFixturePiece {
  readonly piece: string;
  readonly at: CoordInput;
}

export interface JsonFixtureMove {
  readonly id?: string;
  readonly from: CoordInput;
  readonly to: CoordInput;
  readonly note?: string;
}

export interface BenchmarkFixture {
  readonly name: string;
  readonly category: string;
  readonly sideToAnalyze: Color;
  readonly analysisWindow: AnalysisWindow;
  readonly position: Position;
  readonly candidateMoves: CandidateMove[];
  readonly expected?: {
    readonly bestMoveId?: string;
    readonly qualitative?: string;
  };
  readonly notes?: string;
}

interface FixtureFile {
  readonly name: string;
  readonly category: string;
  readonly sideToAnalyze: Color;
  readonly analysisWindow?: {
    readonly center?: CoordInput;
    readonly radius: number | string;
  };
  readonly position:
    | {
        readonly compact: string;
      }
    | {
        readonly pieces: JsonFixturePiece[];
      };
  readonly candidateMoves: JsonFixtureMove[];
  readonly expected?: {
    readonly bestMoveId?: string;
    readonly qualitative?: string;
  };
  readonly notes?: string;
}

export function parseFixture(raw: FixtureFile): BenchmarkFixture {
  const position =
    'compact' in raw.position
      ? Position.fromCompactIcn(raw.position.compact)
      : Position.fromPieces(
          raw.position.pieces.map((piece) => ({
            ...pieceFromSymbol(piece.piece),
            coord: asCoord(piece.at),
          })),
        );

  const defenderKing = position.findKing(raw.sideToAnalyze === 'white' ? 'black' : 'white');
  const analysisWindow = raw.analysisWindow
    ? windowAround(raw.analysisWindow.center ?? defenderKing.coord, raw.analysisWindow.radius)
    : windowAround(defenderKing.coord, 4);

  return {
    name: raw.name,
    category: raw.category,
    sideToAnalyze: raw.sideToAnalyze,
    analysisWindow,
    position,
    candidateMoves: raw.candidateMoves.map((move) => ({
      id: move.id,
      from: asCoord(move.from),
      to: asCoord(move.to),
      note: move.note,
    })),
    expected: raw.expected,
    notes: raw.notes,
  };
}

export function loadFixture(path: string): BenchmarkFixture {
  const parsed = JSON.parse(readFileSync(path, 'utf8')) as FixtureFile;
  return parseFixture(parsed);
}

export function makeMove(id: string, from: CoordInput, to: CoordInput, note?: string): CandidateMove {
  return { id, from: asCoord(from), to: asCoord(to), note };
}

export function makePiece(piece: string, at: CoordInput): JsonFixturePiece {
  return { piece, at: coord(asCoord(at).x, asCoord(at).y) };
}

