import { useState, type FormEvent } from 'react';
import type { GoldenRange } from '../api/types';
import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync, useInterval } from '../hooks';

export function GoldenPage() {
  const { client, user, settings } = useSession();
  const list = useAsync(() => client.golden(), [client]);
  const action = useAction();
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  useInterval(list.reload, 10000, !!list.data?.some((g) => g.status === 'creating'));

  const run = async (fn: () => Promise<unknown>, msg?: (r: unknown) => string | undefined) => {
    await action.run(fn, msg);
    list.reload();
  };
  const create = (e: FormEvent) => {
    e.preventDefault();
    void run(
      () => client.createGolden(name.trim(), description.trim()),
      (r) => ['Saving. Keep the VMs off until it is ready.', ...(r as GoldenRange).warnings].join('\n'),
    );
  };
  const target = settings.rangeID ?? 'your default range';

  return (
    <Card title="Golden ranges">
      <p className="muted small">
        Save a deployed range and deploy copies of it in minutes. Everybody on this server can use golden ranges, like templates.
      </p>
      <Loading show={list.loading && !list.data} />
      <ErrorBox error={list.error} />
      {list.data?.length ? (
        <table>
          <thead>
            <tr>
              <th>Name</th>
              <th>Status</th>
              <th>VMs</th>
              <th>Saved from</th>
              <th>By</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {list.data.map((g) => (
              <tr key={g.name}>
                <td>
                  {g.name}
                  <div className="muted small">{g.description}</div>
                </td>
                <td>
                  <span className={`badge ${g.status === 'ready' ? 'ok' : g.status === 'error' ? 'state-error' : 'warn'}`}>{g.status}</span>
                  {g.error ? <div className="small">{g.error}</div> : null}
                </td>
                <td>{g.vms.length}</td>
                <td>{g.sourceRange}</td>
                <td>{g.createdBy}</td>
                <td>
                  <button
                    disabled={action.busy || g.status !== 'ready'}
                    onClick={() => window.confirm(`Replace the config of ${target} with golden range ${g.name}?`) && run(() => client.applyGolden(g.name))}
                  >
                    Use
                  </button>{' '}
                  {user.isAdmin || g.createdBy === user.userID ? (
                    <button
                      className="danger"
                      disabled={action.busy}
                      onClick={() => window.confirm(`Delete golden range ${g.name} and its templates?`) && run(() => client.deleteGolden(g.name))}
                    >
                      Delete
                    </button>
                  ) : null}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : list.data ? (
        <p className="muted">None yet.</p>
      ) : null}
      <form className="row wrap" onSubmit={create}>
        <input placeholder="Name, e.g. corp-lab" value={name} onChange={(e) => setName(e.target.value)} required pattern="[a-z0-9]([a-z0-9-]{0,22}[a-z0-9])?" title="1-24 lowercase letters, digits, dashes" />
        <input placeholder="Description" value={description} onChange={(e) => setDescription(e.target.value)} />
        <button className="primary" type="submit" disabled={action.busy}>
          Save {target}
        </button>
      </form>
      <p className="muted small">The range must be deployed, and its VMs powered off.</p>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
