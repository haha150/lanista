import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { LanistaClient } from './api/client';
import type { ConnectInfo, GuacamoleStatus } from './api/types';
import { SessionContext, type Session } from './context';
import { guacamoleAddress, openInTab } from './guacamole';
import { AdminPage } from './pages/Admin';
import { Machines } from './pages/Connect';

const answer = (body: unknown, status = 200) => vi.fn(async (_url: string, _init?: RequestInit) => new Response(JSON.stringify(body), { status }));

function render(page: ReactElement, isAdmin = false): string {
  const settings = { baseUrl: '', apiKey: 'k' };
  const session: Session = { client: new LanistaClient(settings, answer({})), settings, user: { userID: 'A', isAdmin } as Session['user'], updateSettings: () => {}, logout: () => {} };
  return renderToStaticMarkup(createElement(SessionContext.Provider, { value: session }, page));
}

describe('the client', () => {
  it('opens a machine of the chosen range on the server it talks to', async () => {
    const f = answer({ url: '/guacamole/?ticket=t#/client/x' });
    const c = new LanistaClient({ baseUrl: 'https://lanista:8080/', apiKey: 'k', rangeID: 'r1' }, f);
    expect(await c.openGuacamole(123, 'localuser')).toBe('https://lanista:8080/guacamole/?ticket=t#/client/x');
    expect(f.mock.calls[0][0]).toBe('https://lanista:8080/api/v2/guacamole/open?rangeID=r1');
    expect(JSON.parse(String(f.mock.calls[0][1]?.body))).toEqual({ proxmoxID: 123, user: 'localuser' });
  });
  it('gives the log piece by piece, and a smaller cursor for a new log', async () => {
    const c = new LanistaClient({ baseUrl: '', apiKey: 'k' }, answer({ result: 'abcdef' }));
    expect(await c.guacamoleLog(4)).toEqual({ result: 'ef', cursor: 6 });
    expect((await c.guacamoleLog(100)).cursor).toBe(6);
  });
});

describe('Connect', () => {
  const machine = { name: 'web', proxmoxID: 123, ip: '10.1.10.5', poweredOn: true, os: 'linux', logins: [{ user: 'one', password: 'p' }], ssh: 'one@10.1.10.5', rdpFile: '' };
  const page = (state?: GuacamoleStatus['state'], change = {}) => {
    const info: ConnectInfo = { rangeID: 'r1', network: '10.1.0.0/16', tailnet: '', usesKeys: false, machines: [{ ...machine, ...change }] };
    return render(createElement(Machines, { info, guacamole: state }));
  };
  it('uses the built-in viewer unless Guacamole runs', () => {
    const today = page();
    expect(today).toMatch(/<a [^>]*href="#\/remote\/123">SSH here<\/a>/);
    expect(today).not.toContain('Guacamole');
    for (const state of ['absent', 'deploying', 'unreachable', 'failed'] as const) expect(page(state)).toBe(today);
  });
  it('opens Guacamole when it runs, and keeps the built-in viewer', () => {
    const html = page('running');
    expect(html).toMatch(/<button[^>]*>SSH here<\/button>/);
    expect(html).toMatch(/href="#\/remote\/123">without Guacamole</);
    expect(html).toContain('Open Guacamole');
    expect(html).not.toContain('<select');
  });
  it('lets the user choose between several logins', () => {
    const html = page('running', { logins: [{ user: 'one', password: 'p' }, { user: 'two', password: 'p' }] });
    expect(html).toMatch(/<option[^>]*>one<\/option><option[^>]*>two<\/option>/);
  });
  it('uses the built-in viewer, which asks, when no login is known', () => {
    expect(page('running', { logins: [] })).toMatch(/<a [^>]*href="#\/remote\/123">SSH here<\/a>/);
  });
});

describe('the new tab', () => {
  const fakeTab = () => ({ opener: {}, location: { replace: vi.fn() }, close: vi.fn() });
  it('opens before the address is there, and does not get a hold of this page', async () => {
    const tab = fakeTab();
    const open = vi.fn(() => tab as unknown as Window);
    let give = (_: string) => {};
    const done = openInTab(() => new Promise((ok) => (give = ok)), open);
    expect(open).toHaveBeenCalled();
    expect(tab.opener).toBeNull();
    give('/guacamole/?ticket=t');
    await done;
    expect(tab.location.replace).toHaveBeenCalledWith('/guacamole/?ticket=t');
    expect(tab.close).not.toHaveBeenCalled();
  });
  it('closes again when there is no ticket, and passes the error on', async () => {
    const tab = fakeTab();
    await expect(openInTab(() => Promise.reject(new Error('not running')), () => tab as unknown as Window)).rejects.toThrow('not running');
    expect(tab.close).toHaveBeenCalled();
    expect(tab.location.replace).not.toHaveBeenCalled();
  });
  it('asks for no ticket when the browser blocks it', async () => {
    const address = vi.fn();
    await expect(openInTab(address, () => null)).rejects.toThrow('blocked');
    expect(address).not.toHaveBeenCalled();
  });
});

describe('share links', () => {
  const go = async (stored?: string, fail = false) => {
    const m = new Map(stored === undefined ? [] : [['guacamole-hash', stored]]);
    const storage = { getItem: (k: string) => m.get(k) ?? null, setItem: () => {}, removeItem: (k: string) => void m.delete(k) };
    const client = { openGuacamole: async () => (fail ? Promise.reject(new Error('no')) : '/guacamole/?ticket=t#/') };
    const address = await guacamoleAddress(client, storage).catch(() => 'error');
    return { address, left: m.size };
  };
  it('go on to the shared session once', async () => {
    expect(await go('#/?key=abc')).toEqual({ address: '/guacamole/?ticket=t#/?key=abc', left: 0 });
    expect(await go()).toEqual({ address: '/guacamole/?ticket=t#/', left: 0 });
  });
  it('only take a hash', async () => {
    for (const bad of ['', '#x', '@evil.example', 'https://evil.example/#/', ' #/']) expect(await go(bad)).toEqual({ address: '/guacamole/?ticket=t#/', left: 0 });
  });
  it('stay for the next try when it fails', async () => {
    expect(await go('#/?key=abc', true)).toEqual({ address: 'error', left: 1 });
  });
});

it('shows the Guacamole admin area to admins only', () => {
  expect(render(createElement(AdminPage), true)).toContain('<h2>Guacamole');
  expect(render(createElement(AdminPage))).not.toContain('Guacamole');
});
