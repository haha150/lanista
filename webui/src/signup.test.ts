import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { LanistaClient } from './api/client';
import type { Signup, SignupState } from './api/types';
import { inviteLink, limitsText, open } from './pages/Invites';
import { SignUpState } from './pages/SignUp';
import { clearTicket, loadTicket, passwordProblem, saveTicket } from './signup';

describe('invite links', () => {
  it('uses the address of the admin, but not the one inside of the VPN', () => {
    const invite = { token: 'a.b', link: 'https://192.0.2.1:8080/ui/#/signup/a.b' };
    expect(inviteLink(invite, { origin: 'https://lab.example', hostname: 'lab.example' })).toBe('https://lab.example/ui/#/signup/a.b');
    expect(inviteLink(invite, { origin: 'https://198.51.100.1:8080', hostname: '198.51.100.1' })).toBe(invite.link);
  });
  it('shows only the limits that are set', () => {
    expect(limitsText({ quotaRAM: 16, quotaCPU: 0, quotaVMs: 5, quotaRanges: 0 })).toBe('16 GB RAM, 5 VMs');
    expect(limitsText({ quotaRAM: 0, quotaCPU: 0, quotaVMs: 0, quotaRanges: 0 })).toBe('');
  });
  it('calls the server, without a secret in the address', async () => {
    const f = vi.fn(async (_url: string, _init?: RequestInit) => new Response('{}'));
    const c = new LanistaClient({ baseUrl: '', apiKey: '' }, f);
    await c.checkInvite('a.b');
    await c.signUp('a.b', 'JD', 'Jane Doe', 'a password');
    await c.signupStatus('t.s');
    await c.approveSignup('JD');
    await c.rejectSignup('JD');
    await c.deleteInvite('a');
    expect(f.mock.calls.map(([url, init]) => `${init?.method} ${url} ${(init?.body as string | undefined) ?? ''}`.trim())).toEqual([
      'POST /api/v2/signup/check {"invite":"a.b"}',
      'POST /api/v2/signup {"invite":"a.b","userID":"JD","name":"Jane Doe","password":"a password"}',
      'POST /api/v2/signup/status {"ticket":"t.s"}',
      'POST /api/v2/signups/JD/approve',
      'POST /api/v2/signups/JD/reject',
      'DELETE /api/v2/invites/a',
    ]);
    expect(Object.keys(f.mock.calls[0][1]?.headers ?? {})).not.toContain('X-API-KEY');
  });
  it('lists only what an admin has to look at', () => {
    const states: SignupState[] = ['waiting', 'approved', 'done', 'failed', 'rejected'];
    expect(open(states.map((state) => ({ state }) as Signup)).map((s) => s.state)).toEqual(['waiting', 'approved', 'failed']);
  });
});

describe('signing up', () => {
  it('remembers the ticket of one link', () => {
    const store = new Map<string, string>();
    const storage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), removeItem: (k: string) => void store.delete(k) };
    expect(loadTicket('a.b', storage)).toBe('');
    saveTicket({ invite: 'a.b', ticket: 't.s' }, storage);
    expect(loadTicket('a.b', storage)).toBe('t.s');
    expect(loadTicket('c.d', storage)).toBe('');
    clearTicket(storage);
    expect(loadTicket('a.b', storage)).toBe('');
    storage.setItem('lanista.signup', '{');
    expect(loadTicket('a.b', storage)).toBe('');
  });
  it('checks the password like the server, which counts bytes', () => {
    expect(passwordProblem('short', 'short')).toContain('at least 8');
    expect(passwordProblem('ä'.repeat(36), 'ä'.repeat(36))).toContain('too long');
    expect(passwordProblem('a password', 'a passwort')).toContain('not the same');
    expect(passwordProblem('a password', 'a password')).toBe('');
  });
  it('offers what fits the state', () => {
    const buttons = (state: SignupState) => {
      const html = renderToStaticMarkup(createElement(SignUpState, { state, userID: 'JD', signIn: () => {}, startOver: () => {} }));
      return [...html.matchAll(/<button[^>]*>([^<]*)/g)].map((m) => m[1]);
    };
    expect([buttons('waiting'), buttons('approved'), buttons('done'), buttons('rejected'), buttons('failed')]).toEqual([[], [], ['Sign in'], ['Try again'], []]);
  });
});
