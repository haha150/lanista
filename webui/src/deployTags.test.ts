import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { groupTags, partText } from './deployTags';

describe('the steps of a deploy', () => {
  it('has an explanation for every one that the server has, and no others', () => {
    const rust = readFileSync('../crates/lanista-api/src/ranges.rs', 'utf8');
    const all = [...rust.split('const TAGS: &[&str] = &[')[1].split('];')[0].matchAll(/"([a-z-]+)"/g)].map((m) => m[1]).filter((t) => t !== 'all');
    expect(all.length).toBeGreaterThan(20);
    const shown = groupTags(all);
    expect(shown.map(([name]) => name)).not.toContain('Other');
    expect(shown.flatMap(([, tags]) => tags.map((t) => t.tag)).sort()).toEqual(all.filter((t) => t !== 'debug').sort());
  });
  it('shows a new one of the server without an explanation', () => {
    expect(groupTags(['network', 'new-one', 'generate-rdp'])).toEqual([
      ['Network', [expect.objectContaining({ tag: 'network' })]],
      ['Other', [{ tag: 'new-one', does: '' }]],
    ]);
  });
  it('says when VMs are not created', () => {
    expect(partText([], 2)).toBe('');
    expect(partText(['network'], 0)).toBe('Only these steps run: network.');
    expect(partText(['network'], 2)).toContain('2 VM(s)');
    expect(partText(['network', 'vm-deploy'], 2)).not.toContain('2 VM(s)');
  });
});
