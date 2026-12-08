export type CoordScalar = bigint | number | string;

export interface Coord {
  readonly x: bigint;
  readonly y: bigint;
}

export type CoordTuple = readonly [CoordScalar, CoordScalar];

export type CoordInput = Coord | CoordTuple | { readonly x: CoordScalar; readonly y: CoordScalar };

export interface AnalysisWindow {
  readonly minX: bigint;
  readonly maxX: bigint;
  readonly minY: bigint;
  readonly maxY: bigint;
}

export const KING_DELTAS: readonly Coord[] = [
  { x: -1n, y: 1n },
  { x: 0n, y: 1n },
  { x: 1n, y: 1n },
  { x: -1n, y: 0n },
  { x: 1n, y: 0n },
  { x: -1n, y: -1n },
  { x: 0n, y: -1n },
  { x: 1n, y: -1n },
];

export function coord(x: CoordScalar, y: CoordScalar): Coord {
  return { x: BigInt(x), y: BigInt(y) };
}

export function asCoord(input: CoordInput): Coord {
  if ('x' in input) return coord(input.x, input.y);
  return coord(input[0], input[1]);
}

export function coordKey(c: CoordInput): string {
  const parsed = asCoord(c);
  return `${parsed.x},${parsed.y}`;
}

export function parseCoordKey(key: string): Coord {
  const match = /^(-?\d+),(-?\d+)$/.exec(key.trim());
  if (!match) throw new Error(`Invalid coordinate key: ${key}`);
  return coord(match[1], match[2]);
}

export function sameCoord(a: CoordInput, b: CoordInput): boolean {
  const left = asCoord(a);
  const right = asCoord(b);
  return left.x === right.x && left.y === right.y;
}

export function addCoord(a: CoordInput, b: CoordInput): Coord {
  const left = asCoord(a);
  const right = asCoord(b);
  return coord(left.x + right.x, left.y + right.y);
}

export function subtractCoord(a: CoordInput, b: CoordInput): Coord {
  const left = asCoord(a);
  const right = asCoord(b);
  return coord(left.x - right.x, left.y - right.y);
}

export function chebyshevDistance(a: CoordInput, b: CoordInput): bigint {
  const delta = subtractCoord(a, b);
  const ax = delta.x < 0n ? -delta.x : delta.x;
  const ay = delta.y < 0n ? -delta.y : delta.y;
  return ax > ay ? ax : ay;
}

export function manhattanDistance(a: CoordInput, b: CoordInput): bigint {
  const delta = subtractCoord(a, b);
  const ax = delta.x < 0n ? -delta.x : delta.x;
  const ay = delta.y < 0n ? -delta.y : delta.y;
  return ax + ay;
}

export function sign(value: bigint): bigint {
  if (value === 0n) return 0n;
  return value > 0n ? 1n : -1n;
}

export function gcd(a: bigint, b: bigint): bigint {
  let x = a < 0n ? -a : a;
  let y = b < 0n ? -b : b;
  while (y !== 0n) {
    const next = x % y;
    x = y;
    y = next;
  }
  return x;
}

export function unitStepBetween(from: CoordInput, to: CoordInput): Coord | null {
  const delta = subtractCoord(to, from);
  if (delta.x === 0n && delta.y === 0n) return null;
  const divisor = gcd(delta.x, delta.y);
  return coord(delta.x / divisor, delta.y / divisor);
}

export function windowAround(center: CoordInput, radius: CoordScalar): AnalysisWindow {
  const c = asCoord(center);
  const r = BigInt(radius);
  if (r < 0n) throw new Error(`Analysis window radius must be non-negative: ${radius}`);
  return {
    minX: c.x - r,
    maxX: c.x + r,
    minY: c.y - r,
    maxY: c.y + r,
  };
}

export function coordInWindow(c: CoordInput, window: AnalysisWindow): boolean {
  const parsed = asCoord(c);
  return (
    parsed.x >= window.minX &&
    parsed.x <= window.maxX &&
    parsed.y >= window.minY &&
    parsed.y <= window.maxY
  );
}

export function isBoundarySquare(c: CoordInput, window: AnalysisWindow): boolean {
  const parsed = asCoord(c);
  return (
    parsed.x === window.minX ||
    parsed.x === window.maxX ||
    parsed.y === window.minY ||
    parsed.y === window.maxY
  );
}

export function coordsInWindow(window: AnalysisWindow): Coord[] {
  const squares: Coord[] = [];
  for (let y = window.minY; y <= window.maxY; y += 1n) {
    for (let x = window.minX; x <= window.maxX; x += 1n) {
      squares.push(coord(x, y));
    }
  }
  return squares;
}

export function formatCoord(c: CoordInput): string {
  const parsed = asCoord(c);
  return `${parsed.x},${parsed.y}`;
}
