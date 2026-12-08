#!/usr/bin/env node
import { formatCoord } from '../core/coordinates.js';
import { loadFixture } from '../core/fixtures.js';
import { rankContainmentMoves } from '../core/containmentScore.js';

function main(): void {
  const fixturePath = process.argv[2];
  if (!fixturePath) {
    console.error('Usage: npm run analyze -- <fixture.json>');
    process.exit(1);
  }

  const fixture = loadFixture(fixturePath);
  const result = rankContainmentMoves(
    fixture.position,
    fixture.sideToAnalyze,
    fixture.analysisWindow,
    fixture.candidateMoves,
  );
  const defenderKing = fixture.position.findKing(result.defender);

  console.log(`Fixture: ${fixture.name}`);
  console.log(`Category: ${fixture.category}`);
  console.log(`Side to analyze: ${result.sideToAnalyze}`);
  console.log(`Defender king: ${result.defender} at ${formatCoord(defenderKing.coord)}`);
  console.log(
    `Analysis window: x=${result.window.minX}..${result.window.maxX}, y=${result.window.minY}..${result.window.maxY}`,
  );
  console.log(`Safe-square count before: ${result.before.safety.safeSquareCount}`);
  console.log(
    `Escape components before: ${result.before.components.length}; king-reachable=${result.before.kingReachableComponentIds.length}; king-region=${result.before.kingReachableSafeCount}; escape-ports=${result.before.kingEscapePortCount}; boundary-leaks=${result.before.kingReachableBoundaryCount}`,
  );
  console.log('');
  console.log('Candidate moves:');

  for (const candidate of result.candidates) {
    console.log(
      `- ${candidate.move.id ?? '(unnamed)'} ${formatCoord(candidate.move.from)}>${formatCoord(
        candidate.move.to,
      )}`,
    );
    console.log(`  semilegal: ${candidate.semilegal}`);
    console.log(`  safe-square count after: ${candidate.after.safety.safeSquareCount}`);
    console.log(
      `  escape components after: ${candidate.after.components.length}; king-reachable=${candidate.after.kingReachableComponentIds.length}; king-region=${candidate.after.kingReachableSafeCount}; escape-ports=${candidate.after.kingEscapePortCount}; boundary-leaks=${candidate.after.kingReachableBoundaryCount}`,
    );
    console.log(
      `  deltas: safe=${candidate.deltas.safeSquares}, king-region=${candidate.deltas.kingReachableSafe}, ports=${candidate.deltas.kingEscapePorts}, boundary=${candidate.deltas.reachableBoundary}, reachable-components=${candidate.deltas.reachableComponents}`,
    );
    console.log(`  containment score: ${candidate.containmentScore}`);
    for (const line of candidate.explanation) {
      console.log(`  trace: ${line}`);
    }
  }

  if (fixture.expected?.qualitative) {
    console.log('');
    console.log(`Expected qualitative behavior: ${fixture.expected.qualitative}`);
  }
}

main();

