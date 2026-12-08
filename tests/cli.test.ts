import { execFileSync } from 'node:child_process';
import { describe, expect, it } from 'vitest';

describe('CLI smoke behavior', () => {
  it('prints containment analysis for a fixture', () => {
    const output = execFileSync(
      'npm',
      ['run', '-s', 'analyze', '--', 'src/fixtures/example-containment.json'],
      { encoding: 'utf8' },
    );

    expect(output).toContain('Side to analyze: white');
    expect(output).toContain('Safe-square count before:');
    expect(output).toContain('Candidate moves:');
    expect(output).toContain('containment score:');
    expect(output).toContain('trace:');
  });
});

