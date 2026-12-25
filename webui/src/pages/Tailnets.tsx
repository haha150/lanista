import { useState, type FormEvent } from 'react';
import type { Tailnet } from '../api/types';
import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

export function TailnetsPage() {
  const { client, user } = useSession();
  const list = useAsync(() => client.tailnets(), [client]);
  const action = useAction();
  const [name, setName] = useState('');
  const [shared, setShared] = useState(true);

  const create = async (e: FormEvent) => {
    e.preventDefault();
    await action.run(() => client.createTailnet(name.trim(), shared), () => 'Tailnet created');
    list.reload();
  };

  return (
    <>
      <Card title="Tailnets">
        <p className="muted small">
          Private networks run by this server. Install the normal Tailscale app; no account is needed. You reach the ranges you have access to.
          A range joins with <code>router.tailscale: {'{enabled: true, tailnet: name}'}</code>.
        </p>
        <Loading show={list.loading && !list.data} />
        <ErrorBox error={list.error} />
        {list.data && !list.data.length ? <p className="muted">{user.isAdmin ? 'None yet.' : 'None for your ranges.'}</p> : null}
        {user.isAdmin ? (
          <form className="row wrap" onSubmit={create}>
            <input placeholder="Name, e.g. team" value={name} onChange={(e) => setName(e.target.value)} required pattern="[a-z][a-z0-9-]{0,18}[a-z0-9]" title="2-20 lowercase letters, digits, dashes" />
            <label className="small">
              <input type="checkbox" checked={shared} onChange={(e) => setShared(e.target.checked)} /> every range may join
            </label>
            <button className="primary" type="submit" disabled={action.busy}>
              {action.busy ? 'Creating…' : 'Create tailnet'}
            </button>
          </form>
        ) : null}
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>
      {list.data?.map((t) => <TailnetCard key={t.name} t={t} onChange={list.reload} />)}
    </>
  );
}

function TailnetCard({ t, onChange }: { t: Tailnet; onChange: () => void }) {
  const { client, user } = useSession();
  const devices = useAsync(() => client.tailnetDevices(t.name), [client, t.name]);
  const action = useAction();
  const [command, setCommand] = useState<string>();
  const [ranges, setRanges] = useState(t.rangeIDs.join(', '));
  const [service, setService] = useState('');
  const [ports, setPorts] = useState('');

  const join = async (svc?: string) => {
    const r = await action.run(() => client.joinTailnet(t.name, svc), () => undefined);
    setCommand((r as { command: string } | undefined)?.command);
  };
  const save = async (next: Tailnet) => {
    await action.run(() => client.saveTailnet(next), () => 'Saved');
    onChange();
  };
  const remove = async (fn: () => Promise<unknown>, question: string, then: () => void) => {
    if (!window.confirm(question)) return;
    await action.run(fn);
    then();
  };

  return (
    <Card
      title={t.name}
      actions={
        <>
          <button className="primary" disabled={action.busy} onClick={() => join()}>
            Add my device
          </button>
          {user.isAdmin ? (
            <button className="danger" disabled={action.busy} onClick={() => remove(() => client.deleteTailnet(t.name), `Delete tailnet ${t.name} and disconnect all its devices?`, onChange)}>
              Delete
            </button>
          ) : null}
        </>
      }
    >
      {command ? (
        <div className="alert ok">
          Run this on the device within an hour (it works once):
          <pre className="log">{command}</pre>
        </div>
      ) : null}
      <p className="small">
        Ranges that may join: <b>{t.shared ? 'all' : t.rangeIDs.join(', ') || 'none yet'}</b>
      </p>
      {user.isAdmin ? (
        <div className="row wrap">
          <label className="small">
            <input type="checkbox" checked={t.shared} disabled={action.busy} onChange={(e) => save({ ...t, shared: e.target.checked })} /> every range
          </label>
          {!t.shared ? (
            <>
              <input placeholder="Range IDs" aria-label="Range IDs" value={ranges} onChange={(e) => setRanges(e.target.value)} />
              <button disabled={action.busy} onClick={() => save({ ...t, rangeIDs: ranges.split(/[\s,]+/).filter(Boolean) })}>
                Set ranges
              </button>
            </>
          ) : null}
        </div>
      ) : null}
      {t.services.map((s) => (
        <div className="row" key={s.name}>
          <span>
            Service <b>{s.name}</b>: {s.protocol}/{s.ports}, {s.allowInTesting ? 'also in testing mode' : 'not in testing mode'}
          </span>
          {user.isAdmin ? (
            <>
              <button className="link" disabled={action.busy} onClick={() => join(s.name)}>
                add the machine
              </button>
              <button className="link" disabled={action.busy} onClick={() => save({ ...t, services: t.services.filter((x) => x.name !== s.name) })}>
                remove
              </button>
            </>
          ) : null}
        </div>
      ))}
      {user.isAdmin ? (
        <form
          className="row wrap"
          onSubmit={(e) => {
            e.preventDefault();
            void save({ ...t, services: [...t.services.filter((x) => x.name !== service), { name: service, protocol: 'tcp', ports, allowInTesting: false }] });
          }}
        >
          <input placeholder="Shared service, e.g. files" value={service} onChange={(e) => setService(e.target.value.trim())} required />
          <input placeholder="TCP ports, e.g. 445" value={ports} onChange={(e) => setPorts(e.target.value)} required />
          <button type="submit" disabled={action.busy}>
            Add service
          </button>
        </form>
      ) : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error ?? devices.error} />
      <table>
        <thead>
          <tr>
            <th>Device</th>
            <th>Kind</th>
            <th>Owner</th>
            <th>Address</th>
            <th>Networks</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {(devices.data ?? []).map((d) => (
            <tr key={d.id}>
              <td>
                <span className={`dot ${d.online ? 'on' : 'off'}`} /> {d.name}
              </td>
              <td>{d.kind}</td>
              <td>{d.owner}</td>
              <td>{d.ips[0]}</td>
              <td>{d.routes.join(', ')}</td>
              <td>
                {d.kind === 'user' || user.isAdmin ? (
                  <button className="link" disabled={action.busy} onClick={() => remove(() => client.removeTailnetDevice(t.name, d.id), `Remove ${d.name} from ${t.name}?`, devices.reload)}>
                    remove
                  </button>
                ) : null}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Card>
  );
}
