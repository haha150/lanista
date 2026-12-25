// Packs a folder that was chosen in the browser into a tar file, because the server takes templates and roles as one.

export interface TarFile {
  /** With the folder's name in front, like webkitRelativePath: my-template/setup/run.ps1 */
  path: string;
  data: Blob;
}

const BLOCK = 512;

function header(path: string, size: number): Uint8Array {
  const bytes = new TextEncoder().encode(path);
  let split = 0;
  if (bytes.length > 100) {
    // A long path is stored in two parts, separated at a slash.
    split = bytes.findIndex((b, i) => b === 47 && bytes.length - i - 1 <= 100);
    if (split < 1 || split > 155) throw new Error(`The path is too long: ${path}`);
  }
  const h = new Uint8Array(BLOCK);
  const text = (at: number, s: string) => h.set(new TextEncoder().encode(s), at);
  const octal = (at: number, length: number, n: number) => text(at, n.toString(8).padStart(length - 1, '0'));
  h.set(split ? bytes.slice(split + 1) : bytes, 0);
  octal(100, 8, 0o644);
  octal(108, 8, 0);
  octal(116, 8, 0);
  octal(124, 12, size);
  octal(136, 12, Math.floor(Date.now() / 1000));
  text(148, '        ');
  text(156, '0');
  text(257, 'ustar\0' + '00');
  if (split) h.set(bytes.slice(0, split), 345);
  octal(148, 7, h.reduce((sum, b) => sum + b, 0));
  h[154] = 0;
  return h;
}

export function makeTar(files: TarFile[]): Blob {
  if (files.length === 0) throw new Error('The folder is empty.');
  const parts: BlobPart[] = [];
  for (const f of files) {
    parts.push(header(f.path, f.data.size) as BlobPart, f.data, new Uint8Array((BLOCK - (f.data.size % BLOCK)) % BLOCK));
  }
  parts.push(new Uint8Array(2 * BLOCK));
  return new Blob(parts);
}

/** The files of `<input type="file" webkitdirectory>`, without Git's own. */
export function folderOf(list: FileList | File[]): { name: string; files: TarFile[] } {
  const files = [...list].map((f) => ({ path: f.webkitRelativePath || f.name, data: f as Blob })).filter((f) => !f.path.split('/').includes('.git'));
  return { name: files[0]?.path.split('/')[0] ?? '', files };
}
