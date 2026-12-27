import { useEffect, useRef, useState, type FormEvent } from 'react';
import type { Invite, NewInvite, Signup } from '../api/types';
import { Card, CopyButton, ErrorBox, fmtDate, Loading, Notice, StateBadge } from '../components';
import { useSession } from '../context';
import { useAction, useAsync, useInterval } from '../hooks';

/** Inside of the VPN. New people have no VPN yet. */
const VPN_ADDRESS = '198.51.100.1';

/** The address that the admin uses works for others too, except the one inside of the VPN. */
export function inviteLink(invite: Pick<Invite, 'token' | 'link'>, at: Pick<Location, 'origin' | 'hostname'> = window.location): string {
  return at.hostname === VPN_ADDRESS ? invite.link : `${at.origin}/ui/#/signup/${invite.token}`;
}

export function limitsText(i: Pick<Invite, 'quotaRAM' | 'quotaCPU' | 'quotaVMs' | 'quotaRanges'>): string {
  const parts = [i.quotaRAM && `${i.quotaRAM} GB RAM`, i.quotaCPU && `${i.quotaCPU} CPU`, i.quotaVMs && `${i.quotaVMs} VMs`, i.quotaRanges && `${i.quotaRanges} ranges`];
  return parts.filter(Boolean).join(', ');
}

const EMPTY: NewInvite = { name: '', group: '', maxUses: 0, expiresIn: '', approve: true, quotaRAM: 0, quotaCPU: 0, quotaVMs: 0, quotaRanges: 0 };
const LIMITS: ['quotaRAM' | 'quotaCPU' | 'quotaVMs' | 'quotaRanges', string][] = [
  ['quotaRAM', 'RAM (GB)'],
  ['quotaCPU', 'CPU'],
  ['quotaVMs', 'VMs'],
  ['quotaRanges', 'Ranges'],
];

/** Links with which people make their own account. */
export function InvitesCard() {
  const { client } = useSession();
  const invites = useAsync(() => client.invites(), [client]);
  const groups = useAsync(() => client.groups(), [client]);
  const action = useAction();
  const [form, setForm] = useState(EMPTY);
  const set = <K extends keyof NewInvite>(key: K, value: NewInvite[K]) => setForm((f) => ({ ...f, [key]: value }));
  const number = (text: string) => Math.max(0, Math.floor(Number(text)) || 0);

  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (!(await action.run(() => client.addInvite({ ...form, name: form.name.trim() }), () => 'The link is made. Copy it from the list below, and send it to your people.'))) return;
    setForm(EMPTY);
    invites.reload();
  };
  const remove = async (i: Invite) => {
    if (!window.confirm(`Delete the invite link ${i.name || i.id}? Nobody can use it any more. Accounts that were made with it stay.`)) return;
    await action.run(() => client.deleteInvite(i.id));
    invites.reload();
  };

  return (
    <Card title="Invite links" actions={<button className="link" onClick={invites.reload}>refresh</button>}>
      <p className="muted small">People who open the link choose their own name and password, and get an account with a range. They must be able to reach this server.</p>
      <form onSubmit={add}>
        <div className="row wrap">
          <input aria-label="Name of the link" placeholder="Name, e.g. team" value={form.name} onChange={(e) => set('name', e.target.value)} maxLength={64} required />
          <label>
            Group
            <select value={form.group} onChange={(e) => set('group', e.target.value)}>
              <option value="">none</option>
              {(groups.data ?? []).map((g) => (
                <option key={g.name}>{g.name}</option>
              ))}
            </select>
          </label>
          <label>
            Valid for
            <select value={form.expiresIn} onChange={(e) => set('expiresIn', e.target.value)}>
              <option value="">always</option>
              <option value="1d">1 day</option>
              <option value="7d">7 days</option>
              <option value="30d">30 days</option>
            </select>
          </label>
          <label>
            People
            <input type="number" min={0} style={{ width: '8em' }} placeholder="no limit" value={form.maxUses || ''} onChange={(e) => set('maxUses', number(e.target.value))} />
          </label>
          <label>
            <input type="checkbox" checked={form.approve} onChange={(e) => set('approve', e.target.checked)} /> An admin must approve
          </label>
        </div>
        <details className="small">
          <summary className="muted">Limits for each person</summary>
          <div className="row wrap">
            {LIMITS.map(([key, label]) => (
              <label key={key}>
                {label}
                <input type="number" min={0} style={{ width: '7em' }} placeholder="default" value={form[key] || ''} onChange={(e) => set(key, number(e.target.value))} />
              </label>
            ))}
          </div>
        </details>
        <p className="muted small">
          {form.approve
            ? 'Nothing is made until you approve somebody.'
            : form.expiresIn
              ? 'Everybody who gets the link has an account at once.'
              : 'Everybody who gets the link has an account at once. Links get passed on: keep the approval on for one that is always valid.'}
        </p>
        <button className="primary" type="submit" disabled={action.busy}>
          Make link
        </button>
      </form>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
      <Loading show={invites.loading && !invites.data} />
      <ErrorBox error={invites.error} />
      {invites.data?.length ? (
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>Name</th>
                <th>Group</th>
                <th>Used</th>
                <th>Valid until</th>
                <th>Approval</th>
                <th>Limits</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {invites.data.map((i) => (
                <tr key={i.id}>
                  <td>{i.name}</td>
                  <td>{i.group}</td>
                  <td>{i.maxUses ? `${i.used} of ${i.maxUses}` : i.used}</td>
                  <td className="small">
                    {i.expiresAt ? fmtDate(i.expiresAt) : 'always'}
                    {i.valid ? null : <div className="muted">not valid any more</div>}
                  </td>
                  <td>{i.approve ? 'yes' : 'no'}</td>
                  <td className="small">{limitsText(i)}</td>
                  <td>
                    <span className="row">
                      {i.valid ? <CopyButton text={inviteLink(i)} label="Copy link" /> : null}
                      <button className="danger" disabled={action.busy} onClick={() => remove(i)}>
                        Delete
                      </button>
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
    </Card>
  );
}

/** Those that an admin has to look at, or that Lanista works on. */
export const open = (all: Signup[]) => all.filter((s) => s.state === 'waiting' || s.state === 'approved' || s.state === 'failed');

/** Only there when somebody waits. `onCreated` runs when accounts were made. */
export function SignupsCard({ onCreated }: { onCreated: () => void }) {
  const { client } = useSession();
  const signups = useAsync(() => client.signups(), [client]);
  const action = useAction();
  const list = open(signups.data ?? []);
  const making = list.filter((s) => s.state === 'approved').length;
  useInterval(signups.reload, making ? 3000 : 30000);
  const before = useRef(0);
  useEffect(() => {
    if (making < before.current) onCreated();
    before.current = making;
  }, [making, onCreated]);

  const act = async (run: () => Promise<unknown>) => {
    await action.run(run);
    signups.reload();
  };
  if (!list.length && !action.message && !action.error) return null;
  return (
    <Card title="Waiting for approval">
      {list.length ? (
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>User ID</th>
                <th>Name</th>
                <th>Link</th>
                <th>Group</th>
                <th>Since</th>
                <th>State</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {list.map((s) => (
                <tr key={s.userID}>
                  <td>{s.userID}</td>
                  <td>{s.name}</td>
                  <td>{s.invite}</td>
                  <td>{s.group}</td>
                  <td className="small">{fmtDate(s.created)}</td>
                  <td>
                    <StateBadge state={s.state === 'approved' ? 'creating' : s.state} />
                    {s.error ? <div className="small pre">{s.error}</div> : null}
                  </td>
                  <td>
                    {s.state === 'approved' ? null : (
                      <span className="row">
                        <button className="primary" disabled={action.busy} onClick={() => act(() => client.approveSignup(s.userID))}>
                          {s.state === 'failed' ? 'Try again' : 'Approve'}
                        </button>
                        <button
                          className="danger"
                          disabled={action.busy}
                          onClick={() => window.confirm(`Reject ${s.name} (${s.userID})?`) && void act(() => client.rejectSignup(s.userID))}
                        >
                          Reject
                        </button>
                      </span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p className="muted">Nobody is waiting.</p>
      )}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
