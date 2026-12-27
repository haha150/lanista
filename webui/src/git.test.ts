import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { LanistaClient } from './api/client';
import type { GitStatus } from './api/types';
import { SessionContext, type Session } from './context';
import { GitActions } from './pages/Git';

const settings = { baseUrl: '', apiKey: 'k' };

describe('the Git server', () => {
  const buttons = (change: Partial<GitStatus>) => {
    const status: GitStatus = { state: 'running', version: '19.6.4', error: '', url: 'https://lab:8082/', account: 'a', lastSync: '', accounts: 1, groups: 0, ...change };
    const session: Session = { client: new LanistaClient(settings), settings, user: { userID: 'A', isAdmin: true } as Session['user'], updateSettings: () => {}, logout: () => {} };
    const page = createElement(GitActions, { status, busy: false, act: async () => {} });
    const html = renderToStaticMarkup(createElement(SessionContext.Provider, { value: session }, page));
    return [...html.matchAll(/<button([^>]*)>([^<]*)/g)].map(([, attributes, text]) => text + (attributes.includes('disabled') ? ' (off)' : ''));
  };
  it('offers an update only when there is a newer patch', () => {
    expect(buttons({ state: 'absent' })).toEqual(['Deploy']);
    expect(buttons({})).toEqual(['Deploy again', 'Remove']);
    expect(buttons({ newVersion: '19.6.5' })).toEqual(['Update to 19.6.5', 'Deploy again', 'Remove']);
    expect(buttons({ newVersion: '19.6.5', state: 'failed' })).toEqual(['Update to 19.6.5', 'Deploy', 'Remove']);
    expect(buttons({ newVersion: '19.6.5', state: 'deploying' })).toEqual(['Deploying… (off)', 'Remove (off)']);
  });
  it('lets the server choose the version', async () => {
    const f = vi.fn(async (_url: string, _init?: RequestInit) => new Response('{"result":"ok"}'));
    await new LanistaClient(settings, f).updateGit();
    expect(f.mock.calls[0][0]).toBe('/api/v2/git/deploy');
    expect(JSON.parse(String(f.mock.calls[0][1]?.body))).toEqual({ update: true });
  });
});
