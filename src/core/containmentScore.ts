import { type AnalysisWindow, formatCoord } from './coordinates.js';
import { type Color, PIECE_VALUES, formatPiece, opposite } from './pieces.js';
import { type CandidateMove, type Position } from './position.js';
import { computeEscapeTopology, type EscapeTopology } from './escapeTopology.js';
import { isSquareAttackedBy } from './rays.js';

export interface ContainmentDeltas {
  readonly safeSquares: number;
  readonly kingReachableSafe: number;
  readonly kingEscapePorts: number;
  readonly reachableBoundary: number;
  readonly reachableComponents: number;
}

export interface CandidateContainmentAnalysis {
  readonly move: CandidateMove;
  readonly semilegal: boolean;
  readonly warnings: string[];
  readonly before: EscapeTopology;
  readonly after: EscapeTopology;
  readonly deltas: ContainmentDeltas;
  readonly containmentScore: number;
  readonly explanation: string[];
}

export interface RankedContainmentResult {
  readonly sideToAnalyze: Color;
  readonly defender: Color;
  readonly window: AnalysisWindow;
  readonly before: EscapeTopology;
  readonly candidates: CandidateContainmentAnalysis[];
}

function topologyDeltas(before: EscapeTopology, after: EscapeTopology): ContainmentDeltas {
  return {
    safeSquares: before.safety.safeSquareCount - after.safety.safeSquareCount,
    kingReachableSafe: before.kingReachableSafeCount - after.kingReachableSafeCount,
    kingEscapePorts: before.kingEscapePortCount - after.kingEscapePortCount,
    reachableBoundary: before.kingReachableBoundaryCount - after.kingReachableBoundaryCount,
    reachableComponents: before.kingReachableComponentIds.length - after.kingReachableComponentIds.length,
  };
}

function scoreDeltas(
  deltas: ContainmentDeltas,
  after: EscapeTopology,
  moveRiskPenalty: number,
  checkingMove: boolean,
  semilegal: boolean,
): number {
  if (!semilegal) return Number.NEGATIVE_INFINITY;

  const splitBonus =
    deltas.kingReachableSafe > 0 && deltas.reachableComponents < 0
      ? Math.abs(deltas.reachableComponents) * 6
      : 0;
  const stabilizationBonus =
    deltas.safeSquares >= 0 && deltas.kingReachableSafe >= 0 && deltas.reachableBoundary > 0 ? 3 : 0;
  const checkBonus = checkingMove ? 4 : 0;
  const boundaryLeakPenalty = after.kingReachableBoundaryCount > 0 ? 0 : -0;

  return (
    deltas.safeSquares +
    deltas.kingReachableSafe * 2 +
    deltas.kingEscapePorts * 5 +
    deltas.reachableBoundary * 3 +
    splitBonus +
    stabilizationBonus +
    checkBonus +
    boundaryLeakPenalty -
    moveRiskPenalty
  );
}

function riskPenaltyForMove(position: Position, move: CandidateMove, sideToAnalyze: Color): number {
  const movingPiece = position.get(move.from);
  if (!movingPiece) return 0;
  const defender = opposite(sideToAnalyze);
  const defenderKing = position.findKing(defender);
  const value = PIECE_VALUES[movingPiece.type];
  const nextToDefenderKing =
    Math.max(
      Number(move.to.x > defenderKing.coord.x ? move.to.x - defenderKing.coord.x : defenderKing.coord.x - move.to.x),
      Number(move.to.y > defenderKing.coord.y ? move.to.y - defenderKing.coord.y : defenderKing.coord.y - move.to.y),
    ) === 1;

  if (!nextToDefenderKing) return 0;
  const applied = position.applyCandidateMove(move, sideToAnalyze);
  if (!applied.semilegal) return 0;
  const protectedByAttacker = isSquareAttackedBy(applied.position, move.to, sideToAnalyze, {
    ignoreCoord: move.to,
  });
  return protectedByAttacker ? 0 : Math.ceil(value / 100);
}

function explainCandidate(
  move: CandidateMove,
  sideToAnalyze: Color,
  position: Position,
  deltas: ContainmentDeltas,
  score: number,
  semilegal: boolean,
  warnings: string[],
  checkingMove: boolean,
): string[] {
  const piece = position.get(move.from);
  const label = move.id ? `${move.id}: ` : '';
  const lines: string[] = [];
  if (!semilegal) {
    return [`${label}${formatCoord(move.from)}>${formatCoord(move.to)} is not semilegal: ${warnings.join(' ')}`];
  }

  lines.push(
    `${label}${piece ? formatPiece(piece) : `${sideToAnalyze} piece`} ${formatCoord(move.from)}>${formatCoord(
      move.to,
    )} scored ${score}.`,
  );
  lines.push(
    `safe squares ${deltaText(deltas.safeSquares)}, king-reachable region ${deltaText(
      deltas.kingReachableSafe,
    )}, immediate escape ports ${deltaText(deltas.kingEscapePorts)}, boundary leaks ${deltaText(
      deltas.reachableBoundary,
    )}.`,
  );
  if (deltas.reachableComponents < 0) {
    lines.push('It splits the defender king into more disconnected safe-region components.');
  }
  if (checkingMove) {
    lines.push('It also attacks the defender king in the resulting position.');
  }
  if (move.note) lines.push(move.note);
  return lines;
}

function deltaText(delta: number): string {
  if (delta === 0) return 'unchanged';
  return delta > 0 ? `reduced by ${delta}` : `increased by ${Math.abs(delta)}`;
}

export function analyzeContainmentCandidate(
  position: Position,
  sideToAnalyze: Color,
  window: AnalysisWindow,
  move: CandidateMove,
): CandidateContainmentAnalysis {
  const defender = opposite(sideToAnalyze);
  const before = computeEscapeTopology(position, defender, window);
  const applied = position.applyCandidateMove(move, sideToAnalyze);
  const after = computeEscapeTopology(applied.position, defender, window);
  const deltas = topologyDeltas(before, after);
  const checkingMove = isSquareAttackedBy(applied.position, applied.position.findKing(defender).coord, sideToAnalyze);
  const riskPenalty = riskPenaltyForMove(position, move, sideToAnalyze);
  const containmentScore = scoreDeltas(deltas, after, riskPenalty, checkingMove, applied.semilegal);

  return {
    move,
    semilegal: applied.semilegal,
    warnings: applied.warnings,
    before,
    after,
    deltas,
    containmentScore,
    explanation: explainCandidate(
      move,
      sideToAnalyze,
      position,
      deltas,
      containmentScore,
      applied.semilegal,
      applied.warnings,
      checkingMove,
    ),
  };
}

export function rankContainmentMoves(
  position: Position,
  sideToAnalyze: Color,
  window: AnalysisWindow,
  candidateMoves: CandidateMove[],
): RankedContainmentResult {
  const defender = opposite(sideToAnalyze);
  const before = computeEscapeTopology(position, defender, window);
  const candidates = candidateMoves
    .map((move) => analyzeContainmentCandidate(position, sideToAnalyze, window, move))
    .sort((a, b) => b.containmentScore - a.containmentScore);

  return {
    sideToAnalyze,
    defender,
    window,
    before,
    candidates,
  };
}

