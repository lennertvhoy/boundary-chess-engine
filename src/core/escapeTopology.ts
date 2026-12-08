import {
  type AnalysisWindow,
  type Coord,
  KING_DELTAS,
  addCoord,
  coordInWindow,
  coordKey,
} from './coordinates.js';
import type { Color } from './pieces.js';
import type { Position } from './position.js';
import { type KingSafetyMap, calculateKingSafetyMap } from './kingSafety.js';

export interface EscapeComponent {
  readonly id: number;
  readonly size: number;
  readonly touchesBoundary: boolean;
  readonly boundarySquareCount: number;
  readonly sampleSquares: string[];
}

export interface EscapeTopology {
  readonly safety: KingSafetyMap;
  readonly components: EscapeComponent[];
  readonly componentBySquare: Map<string, number>;
  readonly kingReachableComponentIds: number[];
  readonly kingReachableSafeCount: number;
  readonly kingReachableBoundaryCount: number;
  readonly kingEscapePortCount: number;
}

function neighbors(square: Coord, window: AnalysisWindow): Coord[] {
  return KING_DELTAS.map((delta) => addCoord(square, delta)).filter((next) =>
    coordInWindow(next, window),
  );
}

export function computeEscapeTopology(
  position: Position,
  defender: Color,
  window: AnalysisWindow,
): EscapeTopology {
  const safety = calculateKingSafetyMap(position, defender, window);
  const visited = new Set<string>();
  const componentBySquare = new Map<string, number>();
  const components: EscapeComponent[] = [];

  for (const safeSquare of safety.safeSquares.values()) {
    if (visited.has(safeSquare.key)) continue;

    const queue = [safeSquare.coord];
    const keys: string[] = [];
    let boundarySquareCount = 0;

    visited.add(safeSquare.key);

    for (let index = 0; index < queue.length; index += 1) {
      const current = queue[index];
      const key = coordKey(current);
      keys.push(key);
      const safe = safety.safeSquares.get(key);
      if (safe?.boundary) boundarySquareCount += 1;

      for (const next of neighbors(current, window)) {
        const nextKey = coordKey(next);
        if (!safety.safeSquares.has(nextKey) || visited.has(nextKey)) continue;
        visited.add(nextKey);
        queue.push(next);
      }
    }

    const componentId = components.length;
    for (const key of keys) componentBySquare.set(key, componentId);

    components.push({
      id: componentId,
      size: keys.length,
      touchesBoundary: boundarySquareCount > 0,
      boundarySquareCount,
      sampleSquares: keys.slice(0, 12),
    });
  }

  const kingKey = coordKey(safety.king);
  const reachableIds = new Set<number>();
  const currentComponent = componentBySquare.get(kingKey);
  if (currentComponent !== undefined) reachableIds.add(currentComponent);

  for (const escapeSquare of safety.immediateEscapeSquares) {
    const id = componentBySquare.get(escapeSquare.key);
    if (id !== undefined) reachableIds.add(id);
  }

  const kingReachableComponentIds = [...reachableIds].sort((a, b) => a - b);
  const reachableComponents = kingReachableComponentIds.map((id) => components[id]);

  return {
    safety,
    components,
    componentBySquare,
    kingReachableComponentIds,
    kingReachableSafeCount: reachableComponents.reduce((sum, component) => sum + component.size, 0),
    kingReachableBoundaryCount: reachableComponents.reduce(
      (sum, component) => sum + component.boundarySquareCount,
      0,
    ),
    kingEscapePortCount: safety.immediateEscapeSquares.length,
  };
}

