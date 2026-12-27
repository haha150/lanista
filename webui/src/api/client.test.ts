import { describe, expect, it, vi } from 'vitest';
import { ApiError, LanistaClient, splitUser, allowSummary, allowTarget, errorMessage, installFailures, parseLinkRule, parseVars, serverTime, signInWithPassword, vmsByVlan, type FetchLike } from './client';
import type { VM } from './types';
import { clearSettings, loadSettings, saveSettings, type StorageLike } from './settings';

interface Call {
  url: string;
  init: RequestInit;
}

function mockFetch(status: number, body: unknown, calls: Call[] = []): FetchLike {
  return vi.fn(async (url: string, init?: RequestInit) => {
    calls.push({ url, init: init ?? {} });
    const text = body === undefined ? '' : typeof body === 'string' ? body : JSON.stringify(body);
    return new Response(text, { status, statusText: status === 200 ? 'OK' : 'ERR' });
  });
}

const KEY = 'alice.0123456789abcdef';

describe('auth and URL building', () => {
  it('sends the API key as X-API-KEY on every request', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: 'https://lanista:8080/', apiKey: KEY }, mockFetch(200, { result: 'ok' }, calls));
    await c.version();
    expect(calls).toHaveLength(1);
    expect(calls[0].url).toBe('https://lanista:8080/api/v2/');
    expect((calls[0].init.headers as Record<string, string>)['X-API-KEY']).toBe(KEY);
  });

  it('uses same-origin relative URLs when baseUrl is empty', () => {
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, {}));
    expect(c.url('/range')).toBe('/api/v2/range');
  });

  it('adds rangeID only to range-scoped calls', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY, rangeID: 'r1' }, mockFetch(200, [], calls));
    await c.getRange().catch(() => undefined);
    await c.templates();
    expect(calls[0].url).toBe('/api/v2/range?rangeID=r1');
    expect(calls[1].url).toBe('/api/v2/templates');
  });
});

describe('roles', () => {
  it('lists the usable roles once', async () => {
    const items = [
      { name: 'org.web', type: 'role' }, { name: 'org.web', type: 'role' }, { name: 'a.b', type: 'collection' },
      { name: 'lae.proxmox', type: 'role', core: true }, { name: 'org.db', type: 'role' },
    ];
    expect(await new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, items)).roles()).toEqual(['org.db', 'org.web']);
    expect(await new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, null)).roles()).toEqual([]);
  });
});

describe('Ansible roles and collections', () => {
  const calls = async (use: (c: LanistaClient) => Promise<unknown>, body: unknown = { result: 'ok' }) => {
    const f = mockFetch(200, body);
    await use(new LanistaClient({ baseUrl: '', apiKey: KEY }, f));
    const [url, init] = (f as unknown as { mock: { calls: [string, RequestInit][] } }).mock.calls[0];
    return { url: String(url), init };
  };
  it('adds and removes with the field the server expects', async () => {
    const role = await calls((c) => c.changeAnsibleItem('role', 'install', 'org.web', { version: '1.2', global: true }));
    expect(role.url).toContain('/ansible/role');
    expect(JSON.parse(String(role.init.body))).toEqual({ role: 'org.web', action: 'install', version: '1.2', global: true });
    const collection = await calls((c) => c.changeAnsibleItem('collection', 'remove', 'org.pack'));
    expect(collection.url).toContain('/ansible/collection');
    expect(JSON.parse(String(collection.init.body))).toEqual({ collection: 'org.pack', action: 'remove' });
  });
  it('uploads a role under its file name', async () => {
    const { init } = await calls((c) => c.uploadRole(new File(['x'], 'my_role.tar.gz'), { force: true }));
    const form = init.body as FormData;
    expect((form.get('file') as File).name).toBe('my_role.tar.gz');
    expect([form.get('force'), form.get('global')]).toEqual(['true', 'false']);
  });
  it('shows why a role could not be moved', async () => {
    await expect(calls((c) => c.moveRole('org.web', true), { success: null, errors: [{ role: 'org.web', error: 'exists' }] })).rejects.toThrow('org.web: exists');
  });
});

describe('ISO upload', () => {
  it('sends pieces, goes on where the server is after a failure, and confirms the size', async () => {
    const stored: string[] = [];
    const size = () => stored.join('').length;
    let broken = true;
    const done: unknown[] = [];
    const fetch = async (url: string, init?: RequestInit) => {
      if (url.endsWith('/complete')) {
        done.push(JSON.parse(String(init?.body)));
        return new Response('{"result":"local:iso/a.iso"}');
      }
      const offset = Number(new URL(url, 'http://x').searchParams.get('offset'));
      if (offset === -1) return new Response(JSON.stringify({ size: size() }));
      const data = await (init?.body as Blob).text();
      if (offset === 4 && broken) {
        broken = false;
        stored.push(data.slice(0, 2)); // half of the piece arrived
        throw new Error('connection lost');
      }
      if (offset !== size()) return new Response(JSON.stringify({ error: 'offset', size: size() }), { status: 409 });
      stored.push(data);
      return new Response(JSON.stringify({ size: size() }));
    };
    const seen: number[] = [];
    await new LanistaClient({ baseUrl: '', apiKey: KEY }, fetch).uploadISO(new File(['0123456789'], 'a.iso'), (n) => seen.push(n), 4);
    expect(stored.join('')).toBe('0123456789');
    expect(seen).toEqual([4, 6, 10]);
    expect(done).toEqual([{ size: 10 }]);
  });
  it('stops at once when the server refuses', async () => {
    const f = mockFetch(403, { error: 'only admins' });
    await expect(new LanistaClient({ baseUrl: '', apiKey: KEY }, f).uploadISO(new File(['0'], 'a.iso'), () => {})).rejects.toThrow('only admins');
  });
});

describe('error handling', () => {
  it('throws ApiError with the server {error} message', async () => {
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(401, { error: 'Invalid API key' }));
    const err = await c.whoami().catch((e) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err.status).toBe(401);
    expect(err.message).toBe('Invalid API key');
    expect(err.notAvailable).toBe(false);
  });

  it('reads PocketBase-style {message} errors', () => {
    expect(errorMessage({ status: 400, message: 'Something went wrong.', data: {} }, 'x')).toBe('Something went wrong.');
    expect(errorMessage(undefined, 'fallback')).toBe('fallback');
    expect(errorMessage('plain text', 'fallback')).toBe('plain text');
  });

  it('marks 404 as not available', async () => {
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(404, { error: 'not found' }));
    const err = await c.snapshots().catch((e) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err.notAvailable).toBe(true);
  });

  it('wraps network failures as ApiError status 0', async () => {
    const failing: FetchLike = async () => {
      throw new TypeError('Failed to fetch');
    };
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, failing);
    const err = await c.version().catch((e) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err.status).toBe(0);
    expect(err.message).toContain('Failed to fetch');
  });

  it('falls back to HTTP status text when the body is empty', async () => {
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(500, undefined));
    const err = await c.version().catch((e) => e);
    expect(err.message).toBe('HTTP 500 ERR');
  });
});

describe('endpoint wrappers', () => {
  it('whoami returns the first element of GET /user', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient(
      { baseUrl: '', apiKey: KEY },
      mockFetch(200, [{ userID: 'alice', name: 'Alice', isAdmin: true }], calls),
    );
    const u = await c.whoami();
    expect(u.userID).toBe('alice');
    expect(u.isAdmin).toBe(true);
    expect(calls[0].url).toBe('/api/v2/user');
    expect(calls[0].init.method).toBe('GET');
  });

  it('buildTemplates omits vars when empty and sends them when set', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, { result: 'started' }, calls));
    await c.buildTemplates({ templates: ['debian-12-x64-server-template'], vars: {} });
    await c.buildTemplates({ templates: ['win11'], parallel: 2, vars: { iso_url: 'http://x/y.iso' } });
    expect(calls[0].init.method).toBe('POST');
    expect(calls[0].url).toBe('/api/v2/templates');
    expect(JSON.parse(calls[0].init.body as string)).toEqual({ templates: ['debian-12-x64-server-template'] });
    expect(JSON.parse(calls[1].init.body as string)).toEqual({
      templates: ['win11'],
      parallel: 2,
      vars: { iso_url: 'http://x/y.iso' },
    });
    expect((calls[1].init.headers as Record<string, string>)['Content-Type']).toBe('application/json');
  });

  it('putConfig uploads multipart file + force', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY, rangeID: 'r1' }, mockFetch(200, { result: 'ok' }, calls));
    await c.putConfig('lanista: []\n', true);
    const form = calls[0].init.body as FormData;
    expect(calls[0].init.method).toBe('PUT');
    expect(calls[0].url).toBe('/api/v2/range/config?rangeID=r1');
    expect(form).toBeInstanceOf(FormData);
    expect(form.get('force')).toBe('true');
    const file = form.get('file') as File;
    expect(await file.text()).toBe('lanista: []\n');
    // Content-Type must be left to fetch so the multipart boundary is set
    expect((calls[0].init.headers as Record<string, string>)['Content-Type']).toBeUndefined();
  });

  it('rangeLogs passes the cursor and returns the next one', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, { result: 'line\n', cursor: 42 }, calls));
    const chunk = await c.rangeLogs(10);
    expect(calls[0].url).toBe('/api/v2/range/logs?cursor=10');
    expect(chunk).toEqual({ result: 'line\n', cursor: 42 });
  });

  it('powerOff defaults to all machines', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, { result: 'ok' }, calls));
    await c.powerOff();
    expect(calls[0].init.method).toBe('PUT');
    expect(JSON.parse(calls[0].init.body as string)).toEqual({ machines: ['all'] });
  });

  it('getConfig unwraps the YAML string', async () => {
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, { result: 'lanista:\n  - vm_name: a\n' }));
    expect(await c.getConfig()).toBe('lanista:\n  - vm_name: a\n');
  });
});

describe('parseVars', () => {
  it('parses KEY=VALUE lines, ignoring blanks and comments', () => {
    expect(parseVars('a=1\n\n# c\n b = x=y \n')).toEqual({ a: '1', b: 'x=y' });
  });
  it('rejects malformed lines', () => {
    expect(() => parseVars('novalue')).toThrow(/Line 1/);
  });
});

describe('settings storage', () => {
  function memStorage(): StorageLike {
    const m = new Map<string, string>();
    return {
      getItem: (k) => m.get(k) ?? null,
      setItem: (k, v) => void m.set(k, v),
      removeItem: (k) => void m.delete(k),
    };
  }
  it('round-trips and clears', () => {
    const s = memStorage();
    expect(loadSettings(s)).toBeNull();
    saveSettings({ baseUrl: 'https://h:8080', apiKey: KEY }, s);
    expect(loadSettings(s)).toEqual({ baseUrl: 'https://h:8080', apiKey: KEY, rangeID: undefined });
    clearSettings(s);
    expect(loadSettings(s)).toBeNull();
  });
});

describe('lanista features', () => {
  it('creates a link in the selected range', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY, rangeID: 'RA' }, mockFetch(201, { link: {} }, calls));
    await c.addLink('RB', [parseLinkRule('a', '10:20:TCP:22,8000-8100')], false);
    expect(calls[0].url).toBe('/api/v2/links?rangeID=RA');
    expect(JSON.parse(String(calls[0].init.body))).toEqual({
      peerRangeID: 'RB',
      rules: [{ from: 'a', vlanSrc: '10', vlanDst: '20', protocol: 'tcp', ports: '22,8000-8100' }],
      allowInTesting: false,
    });
  });

  it('rejects malformed link rules', () => {
    for (const bad of ['', '10', ':20', '10:']) expect(() => parseLinkRule('a', bad)).toThrow();
    expect(parseLinkRule('b', 'all:10')).toEqual({ from: 'b', vlanSrc: 'all', vlanDst: '10', protocol: 'all', ports: '' });
  });

  it('groups VMs by VLAN and leaves the router out', () => {
    const vm = (name: string, ip: string, isRouter = false) => ({ name, ip, isRouter }) as VM;
    const got = vmsByVlan([vm('r', '192.0.2.102', true), vm('b', '10.2.20.5'), vm('a', '10.2.10.5'), vm('x', '')]);
    expect(got.map((g) => [g.vlan, g.vms.map((v) => v.name)])).toEqual([['10', ['a']], ['20', ['b']], ['?', ['x']]]);
  });

  it('splits a Windows login into domain and user', () => {
    expect(splitUser('LAB\\ali')).toEqual({ domain: 'LAB', user: 'ali' });
    expect(splitUser('ali@lab.local')).toEqual({ user: 'ali@lab.local' });
  });

  it('asks for a ticket for remote desktop', async () => {
    const f = vi.fn().mockResolvedValue(new Response('{"ticket":"T"}', { status: 200, headers: { 'Content-Type': 'application/json' } }));
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY, rangeID: 'R1' }, f);
    expect(await c.connectSession(105, 'rdp', { user: 'LAB\\ali', password: 'pw' })).toBe('T');
    const [url, init] = f.mock.calls[0];
    expect(url).toContain('/range/connect?rangeID=R1');
    expect(init.method).toBe('POST');
    expect(JSON.parse(init.body)).toEqual({ proxmoxID: 105, kind: 'rdp', user: 'LAB\\ali', password: 'pw' });
  });

  it('builds the console websocket URL for both same-origin and remote servers', () => {
    const f = mockFetch(200, {});
    expect(new LanistaClient({ baseUrl: '', apiKey: KEY }, f).consoleURL('a+b', 'https://h:8080')).toBe(
      'wss://h:8080/api/v2/vm/console/view?ticket=a%2Bb',
    );
    expect(new LanistaClient({ baseUrl: 'https://l:1/', apiKey: KEY }, f).consoleURL('t', 'https://h')).toBe('wss://l:1/api/v2/vm/console/view?ticket=t');
  });
});

describe('password sign-in', () => {
  it('returns the token and sends it instead of an API key', async () => {
    const calls: Call[] = [];
    const token = await signInWithPassword('https://lanista:8080/', 'ALI', 'pw', mockFetch(200, { token: 'tok' }, calls));
    expect(token).toBe('tok');
    expect(calls[0].url).toBe('https://lanista:8080/api/collections/users/auth-with-password');
    await new LanistaClient({ baseUrl: '', apiKey: '', token }, mockFetch(200, {}, calls)).connectInfo();
    expect(calls[1].init.headers).toEqual({ Accept: 'application/json', Authorization: 'tok' });
  });

  it('explains a wrong password and passes on the reason for a pause', async () => {
    await expect(signInWithPassword('', 'ALI', 'x', mockFetch(400, { message: 'Failed to authenticate.' }))).rejects.toThrow('Wrong user ID or password');
    await expect(signInWithPassword('', 'ALI', 'x', mockFetch(429, { message: 'Too many wrong passwords.' }))).rejects.toThrow('Too many wrong passwords.');
  });

  it('remembers a token', () => {
    const m = new Map<string, string>();
    const storage: StorageLike = { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => void m.set(k, v), removeItem: (k) => void m.delete(k) };
    saveSettings({ baseUrl: '', apiKey: '', token: 'tok' }, storage);
    expect(loadSettings(storage)).toEqual({ baseUrl: '', apiKey: '', token: 'tok', rangeID: undefined });
  });
});

describe('managing VMs and ranges', () => {
  it('deletes exactly the range that was asked for, not the selected one', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY, rangeID: 'selected' }, mockFetch(200, { result: 'ok' }, calls));
    await c.deleteRange('other');
    await c.destroyRangeVMs('other');
    expect(calls.map((x) => `${x.init.method} ${x.url}`)).toEqual(['DELETE /api/v2/range?rangeID=other&force=true', 'DELETE /api/v2/range/other/vms?rangeID=other']);
  });

  it('makes a user an admin, and takes it away', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, { result: 'ok' }, calls));
    await c.setAdmin('BOB', true);
    await c.setAdmin('BOB', false);
    expect(calls.map((x) => `${x.init.method} ${x.url} ${x.init.body as string}`)).toEqual([
      'PUT /api/v2/user/BOB/admin {"isAdmin":true}',
      'PUT /api/v2/user/BOB/admin {"isAdmin":false}',
    ]);
  });

  it('sets the schedule and the end date of the selected range', async () => {
    const calls: Call[] = [];
    const c = new LanistaClient({ baseUrl: '', apiKey: KEY, rangeID: 'r1' }, mockFetch(200, {}, calls));
    await c.setSchedule('', '20:00', ['mon']);
    await c.removeSchedule();
    await c.expiry();
    await c.expiry('2027-01-08T18:00');
    await c.setExpiry('2027-01-08T18:00:00+01:00');
    await c.removeExpiry();
    expect(calls.map((x) => `${x.init.method} ${x.url} ${(x.init.body as string | undefined) ?? ''}`.trim())).toEqual([
      'PUT /api/v2/range/schedule?rangeID=r1 {"start":"","stop":"20:00","days":["mon"]}',
      'DELETE /api/v2/range/schedule?rangeID=r1',
      'GET /api/v2/range/expiry?rangeID=r1',
      'GET /api/v2/range/expiry?at=2027-01-08T18%3A00&rangeID=r1',
      'PUT /api/v2/range/expiry?rangeID=r1 {"at":"2027-01-08T18:00:00+01:00"}',
      'DELETE /api/v2/range/expiry?rangeID=r1',
    ]);
  });

  it('shows the time of the server, whatever the browser has', () => {
    expect(serverTime('2027-01-08T18:00:00+11:00')).toBe('2027-01-08 18:00');
    expect(serverTime(undefined)).toBe('');
  });

  it('escapes blueprint IDs from sources, which have a slash', async () => {
    const calls: Call[] = [];
    await new LanistaClient({ baseUrl: '', apiKey: KEY }, mockFetch(200, {}, calls)).applyBlueprint('src/goad');
    expect(calls[0].url).toBe('/api/v2/blueprints/src%2Fgoad/apply');
  });

  it('tells names and addresses apart for testing mode', () => {
    expect(allowTarget(' 192.0.2.10 ')).toEqual({ ips: ['192.0.2.10'] });
    expect(allowTarget('10.0.0.0/8')).toEqual({ ips: ['10.0.0.0/8'] });
    expect(allowTarget('example.com (192.0.2.1)')).toEqual({ domains: ['example.com'] });
    expect(allowTarget('https://example.com/a/b')).toEqual({ domains: ['example.com'] });
  });

  it('reports what failed', () => {
    expect(allowSummary({ allowed: ['a'], errors: [{ item: 'b', reason: 'no' }] }, 'Allowed')).toBe('Allowed: a\nb: no');
    expect(() => allowSummary({ errors: [{ item: 'b', reason: 'no' }] }, 'Allowed')).toThrow('b: no');
    expect(installFailures({ templateResults: [{ name: 't', ok: true }], blueprintResults: { ansibleResults: [{ name: 'r', ok: false, error: 'gone' }] }, localAnsibleResults: { roleResults: null, collectionResults: [{ name: 'c', ok: false, message: 'bad' }] } })).toEqual(['c: bad', 'r: gone']);
  });
});
