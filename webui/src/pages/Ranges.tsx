import { useState, type FormEvent } from 'react';
import type { AccessibleRange, Range } from '../api/types';
import { serverTime } from '../api/client';
import { Card, confirmByTyping, ErrorBox, Loading, Notice, StateBadge } from '../components';
import { RANGES_CHANGED, useSession } from '../context';
import { useAction, useAsync } from '../hooks';

type Row = AccessibleRange & Partial<Range>;

export function RangesPage() {
  const { client, user, settings, updateSettings } = useSession();
  const ranges = useAsync<Row[]>(() => (user.isAdmin ? client.listAllRanges() : client.accessibleRanges()), [client, user.isAdmin]);
  const blueprints = useAsync(() => client.blueprints(), [client]);
  const standard = useAsync(() => client.defaultRange(), [client]);
  const action = useAction();
  const [form, setForm] = useState({ rangeID: '', name: '', owner: user.userID, blueprintID: '' });
  const [sharing, setSharing] = useState<string>();

  const changed = () => {
    ranges.reload();
    window.dispatchEvent(new Event(RANGES_CHANGED));
  };
  const open = (rangeID: string) => {
    updateSettings({ rangeID });
    window.location.hash = '#/range';
  };
  const create = async (e: FormEvent) => {
    e.preventDefault();
    const id = form.rangeID.trim();
    const r = await action.run(() =>
      client.createRange({ rangeID: id, name: form.name.trim() || id, userID: form.owner.trim() ? [form.owner.trim()] : undefined, blueprintID: form.blueprintID || undefined }),
    );
    if (r) setForm({ ...form, rangeID: '', name: '', blueprintID: '' });
    changed();
  };
  const remove = async (id: string) => {
    if (!confirmByTyping(`Delete range ${id} with its config and all its VMs?`, id)) return;
    const r = await action.run(() => client.deleteRange(id));
    if (r && settings.rangeID === id) updateSettings({ rangeID: undefined });
    changed();
  };
  const set = (k: keyof typeof form) => (e: { target: { value: string } }) => setForm((f) => ({ ...f, [k]: e.target.value }));

  return (
    <>
      <Card title={user.isAdmin ? 'All ranges' : 'Your ranges'} actions={<button className="link" onClick={ranges.reload}>refresh</button>}>
        <Loading show={ranges.loading && !ranges.data} />
        <ErrorBox error={ranges.error} />
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
        {action.busy ? <p className="muted small">Working…</p> : null}
        {ranges.data?.length ? (
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>Range</th>
                  <th>Network</th>
                  {user.isAdmin ? <th>State</th> : null}
                  {user.isAdmin ? <th>VMs</th> : null}
                  <th />
                </tr>
              </thead>
              <tbody>
                {ranges.data.map((r) => {
                  const id = r.rangeID ?? '';
                  return (
                    <tr key={id}>
                      <td>
                        <b>{id}</b> {standard.data === id ? <span className="badge ok">default</span> : null}
                        {r.name ? <div className="muted small">{r.name}</div> : null}
                        {r.expiry ? (
                          <div className={r.expiry.soon ? 'error-text small' : 'muted small'} title={r.expiry.message}>
                            VMs are deleted: {serverTime(r.expiry.expiresAt)}
                          </div>
                        ) : null}
                      </td>
                      <td>10.{r.rangeNumber}.0.0/16</td>
                      {user.isAdmin ? <td>
                        <StateBadge state={r.rangeState} />
                      </td> : null}
                      {user.isAdmin ? <td>{r.numberOfVMs}</td> : null}
                      <td className="nowrap">
                        <button onClick={() => open(id)}>Open</button>{' '}
                        <button onClick={() => setSharing(sharing === id ? undefined : id)}>Who has access</button>{' '}
                        {standard.data !== undefined && standard.data !== id ? (
                          <button
                            disabled={action.busy}
                            title="Commands and pages use the default range when you don't choose one"
                            onClick={async () => {
                              await action.run(() => client.setDefaultRange(id), () => `${id} is now your default range`);
                              standard.reload();
                              changed();
                            }}
                          >
                            Make default
                          </button>
                        ) : null}{' '}
                        <button className="danger" disabled={action.busy} onClick={() => remove(id)}>
                          Delete
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : ranges.data ? (
          <p className="muted">None yet.</p>
        ) : null}
      </Card>

      {sharing ? <AccessCard key={sharing} rangeID={sharing} /> : null}

      <Card title="New range">
        <form className="row wrap" onSubmit={create}>
          <input placeholder="ID, e.g. ad-lab" value={form.rangeID} onChange={set('rangeID')} required pattern="[A-Za-z][A-Za-z0-9_\-]*" title="Starts with a letter; letters, digits, dashes and underscores" />
          <input placeholder="Name (optional)" value={form.name} onChange={set('name')} />
          {user.isAdmin ? <input placeholder="For user ID" value={form.owner} onChange={set('owner')} /> : null}
          <label className="small">
            Start with
            <select value={form.blueprintID} onChange={set('blueprintID')}>
              <option value="">the example config</option>
              {(blueprints.data ?? []).map((b) => (
                <option key={b.blueprintID} value={b.blueprintID}>
                  {b.name || b.blueprintID}
                </option>
              ))}
            </select>
          </label>
          <button className="primary" type="submit" disabled={action.busy}>
            Create
          </button>
        </form>
      </Card>
    </>
  );
}

function AccessCard({ rangeID }: { rangeID: string }) {
  const { client, user } = useSession();
  const users = useAsync(() => client.rangeUsers(rangeID), [client, rangeID]);
  const action = useAction();
  const [who, setWho] = useState('');
  const run = async (fn: () => Promise<unknown>) => {
    await action.run(fn);
    users.reload();
  };
  return (
    <Card title={`Who has access to ${rangeID}`}>
      <Loading show={users.loading && !users.data} />
      <ErrorBox error={users.error} />
      <ul>
        {(users.data ?? []).map((u) => (
          <li key={u.userID}>
            {u.userID} {u.name ? `– ${u.name}` : ''} <span className="muted small">{u.accessType}</span>{' '}
            {user.isAdmin && u.accessType?.toLowerCase().includes('direct') ? (
              <button className="link" disabled={action.busy} onClick={() => window.confirm(`Take away ${u.userID}'s access to ${rangeID}?`) && run(() => client.unshareRange(rangeID, u.userID))}>
                remove
              </button>
            ) : null}
          </li>
        ))}
      </ul>
      {user.isAdmin ? (
        <form
          className="row wrap"
          onSubmit={(e) => {
            e.preventDefault();
            void run(() => client.shareRange(rangeID, who.trim())).then(() => setWho(''));
          }}
        >
          <input placeholder="User ID" value={who} onChange={(e) => setWho(e.target.value)} required />
          <button type="submit" disabled={action.busy}>
            Give access
          </button>
          <span className="muted small">To share with a group, use the Groups page.</span>
        </form>
      ) : (
        <p className="muted small">Ask an admin to share it with others.</p>
      )}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
