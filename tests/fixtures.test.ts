import { readdirSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { loadFixture } from '../src/core/fixtures.js';

describe('benchmark fixtures', () => {
  it('loads all JSON fixtures with kings and candidate actions', () => {
    const files = readdirSync('src/fixtures')
      .filter((file) => file.endsWith('.json'))
      .sort();

    expect(files.length).toBeGreaterThanOrEqual(8);

    for (const file of files) {
      const fixture = loadFixture(`src/fixtures/${file}`);
      expect(fixture.position.findKing('white')).toBeTruthy();
      expect(fixture.position.findKing('black')).toBeTruthy();
      expect(fixture.candidateMoves.length).toBeGreaterThan(0);
      expect(fixture.analysisWindow.minX).toBeLessThanOrEqual(fixture.analysisWindow.maxX);
    }
  });
});

