import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { folderOf, makeTar } from './tar';

const file = (path: string, data: BlobPart) => Object.defineProperty(new File([data], path.split('/').pop()!), 'webkitRelativePath', { value: path });

describe('makeTar', () => {
  it('makes a file that tar can unpack', async () => {
    const long = `my-template/${'deep/'.repeat(25)}end.txt`;
    const binary = new Uint8Array(1300).map((_, i) => i % 256);
    const folder = folderOf([file('my-template/a.pkr.hcl', 'source {}'), file('my-template/räksmörgås.bin', binary), file(long, 'x'.repeat(512)), file('my-template/empty', ''), file('my-template/.git/config', 'secret')]);
    expect(folder.name).toBe('my-template');
    const dir = mkdtempSync(join(tmpdir(), 'lanista-tar-'));
    try {
      writeFileSync(join(dir, 't.tar'), new Uint8Array(await makeTar(folder.files).arrayBuffer()));
      execFileSync('tar', ['-xf', 't.tar'], { cwd: dir });
      expect(readFileSync(join(dir, 'my-template/a.pkr.hcl'), 'utf8')).toBe('source {}');
      expect(new Uint8Array(readFileSync(join(dir, 'my-template/räksmörgås.bin')))).toEqual(binary);
      expect(readFileSync(join(dir, long), 'utf8')).toBe('x'.repeat(512));
      expect(readFileSync(join(dir, 'my-template/empty'), 'utf8')).toBe('');
      expect(execFileSync('tar', ['-tf', 't.tar'], { cwd: dir, encoding: 'utf8' })).not.toContain('.git');
    } finally {
      rmSync(dir, { recursive: true });
    }
  });
  it('refuses what does not fit', () => {
    expect(() => makeTar([])).toThrow('empty');
    expect(() => makeTar([{ path: `t/${'x'.repeat(120)}`, data: new Blob([]) }])).toThrow('too long');
  });
});
