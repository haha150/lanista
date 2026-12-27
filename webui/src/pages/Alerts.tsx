import { useEffect, useState, type FormEvent } from 'react';
import type { Activity } from '../api/types';
import { Card, ErrorBox, fmtDate, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

const gigabytes = (bytes: number) => `${(bytes / 1e9).toFixed(0)} GB`;

/** Tells an admin on every page what is wrong. A new version has its own bar. */
export function AlertsBar() {
  const { client } = useSession();
  const { data } = useAsync(() => client.alerts(), [client]);
  const problems = data?.alerts.filter((a) => a.problem) ?? [];
  if (!problems.length) return null;
  return (
    <div className="alert">
      {problems.map((a) => (
        <div key={a.id}>⚠️ {a.text}</div>
      ))}
      <a href="#/admin">Details</a>
    </div>
  );
}

/** How full the disks are, and who gets a message about problems. */
export function AlertsCard() {
  const { client } = useSession();
  const alerts = useAsync(() => client.alerts(), [client]);
  const action = useAction();
  const [url, setUrl] = useState('');
  const a = alerts.data;

  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (await action.run(() => client.addAlertAddress(url.trim()))) setUrl('');
    alerts.reload();
  };
  const remove = async (id: string) => {
    await action.run(() => client.removeAlertAddress(id));
    alerts.reload();
  };
  return (
    <Card title="Alerts" actions={<button className="link" onClick={alerts.reload}>refresh</button>}>
      <Loading show={alerts.loading && !a} />
      <ErrorBox error={alerts.error} />
      {a ? (
        <>
          {a.alerts.length ? a.alerts.map((x) => <p key={x.id}>{`${x.problem ? '⚠️' : 'ℹ️'} ${x.text}`}</p>) : <p>There are no alerts.</p>}
          <table>
            <thead>
              <tr>
                <th>Disk</th>
                <th>Used</th>
                <th>Free</th>
                <th>Size</th>
              </tr>
            </thead>
            <tbody>
              {a.disks.map((d) => (
                <tr key={`${d.node}:${d.name}`}>
                  <td>{d.node ? `${d.name} on ${d.node}` : d.name}</td>
                  <td>
                    <meter min={0} max={100} high={a.diskWarningPercent || 100} value={d.percent} /> {d.percent}%
                  </td>
                  <td>{gigabytes(d.total - d.used)}</td>
                  <td>{gigabytes(d.total)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="small muted">
            {a.diskWarningPercent ? `There is an alert when a disk is ${a.diskWarningPercent}% full, ` : 'Alerts about full disks are off. There is one '}
            when the daily backup fails, and when there is a new version.
          </p>
          {a.addresses.length ? (
            <table>
              <tbody>
                {a.addresses.map((x) => (
                  <tr key={x.id}>
                    <td>{x.service}</td>
                    <td>{x.to}</td>
                    <td>
                      <button className="danger" disabled={action.busy} onClick={() => remove(x.id)}>
                        Remove
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <p>Nobody gets a message about them yet.</p>
          )}
          <form className="row wrap" onSubmit={add}>
            <input
              aria-label="Address for alerts"
              autoComplete="off"
              placeholder="smtp://user:password@mail.example.com:587/?fromAddress=…&toAddresses=…"
              size={60}
              value={url}
              onChange={(e) => setUrl(e.target.value)}
            />
            <button className="primary" disabled={action.busy || !url.trim()}>
              {action.busy ? 'Sending…' : 'Test and add'}
            </button>
            {a.addresses.length ? (
              <button type="button" disabled={action.busy} onClick={() => action.run(() => client.testAlerts())}>
                Send a test to all
              </button>
            ) : null}
          </form>
          <p className="small muted">
            E-mail, Discord, Slack, Teams, Telegram and more, with the same addresses as <code>notify.urls</code> in a range config.
          </p>
        </>
      ) : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}

/** Who did what. */
export function ActivityCard() {
  const { client } = useSession();
  const [user, setUser] = useState('');
  const [range, setRange] = useState('');
  const [filter, setFilter] = useState({ user: '', range: '' });
  const [older, setOlder] = useState<Activity[]>([]);
  const [end, setEnd] = useState(false);
  const first = useAsync(() => client.activity(filter), [client, filter]);
  const more = useAction();

  useEffect(() => {
    setOlder([]);
    setEnd(false);
  }, [first.data]);

  const all = [...(first.data ?? []), ...older];
  const last = all[all.length - 1];
  const showMore = async () => {
    await more.run(async () => {
      const next = await client.activity({ ...filter, before: last?.id });
      setOlder([...older, ...next]);
      setEnd(next.length < 50);
    });
  };
  return (
    <Card title="Activity" actions={<button className="link" onClick={first.reload}>refresh</button>}>
      <form
        className="row wrap"
        onSubmit={(e) => {
          e.preventDefault();
          setFilter({ user: user.trim(), range: range.trim() });
        }}
      >
        <input aria-label="User ID" placeholder="User ID" value={user} onChange={(e) => setUser(e.target.value)} />
        <input aria-label="Range ID" placeholder="Range ID" value={range} onChange={(e) => setRange(e.target.value)} />
        <button>Filter</button>
      </form>
      <Loading show={first.loading && !first.data} />
      <ErrorBox error={first.error || more.error} />
      {first.data && !all.length ? <p>Nothing yet.</p> : null}
      {all.length ? (
        <table>
          <thead>
            <tr>
              <th>Time</th>
              <th>User</th>
              <th>What</th>
              <th>Range</th>
              <th>Details</th>
            </tr>
          </thead>
          <tbody>
            {all.map((x) => (
              <tr key={x.id}>
                <td className="small">{fmtDate(x.time)}</td>
                <td>{x.forUser ? `${x.user} for ${x.forUser}` : x.user}</td>
                <td>{x.action}</td>
                <td>{x.range}</td>
                <td className="small">{x.details}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
      {all.length >= 50 && !end ? (
        <button disabled={more.busy} onClick={showMore}>
          Show older
        </button>
      ) : null}
      <p className="small muted">Every change through the web UI, the command line and the API, for a year.</p>
    </Card>
  );
}
