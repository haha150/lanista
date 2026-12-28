import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, it } from 'vitest';
import { makeZip } from './zip';

it('makes a zip file that other programs can read', () => {
  const dir = mkdtempSync(join(tmpdir(), 'zip-'));
  try {
    const path = join(dir, 'a.zip');
    writeFileSync(path, makeZip([{ name: 'DEV-win11.rdp', text: 'full address:s:10.2.10.21\r\n' }, { name: 'Å.rdp', text: 'ö' }]));
    const read = 'import sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None; print([(n,z.read(n).decode()) for n in z.namelist()])';
    const env = { ...process.env, PYTHONIOENCODING: 'utf-8' };
    expect(execFileSync('python3', ['-c', read, path], { env }).toString().trim()).toBe(String.raw`[('DEV-win11.rdp', 'full address:s:10.2.10.21\r\n'), ('Å.rdp', 'ö')]`);
  } finally {
    rmSync(dir, { recursive: true });
  }
});
