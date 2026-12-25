import { useState, type FormEvent } from 'react';
import { parseLinkRule, vmsByVlan } from '../api/client';
import type { LinkProbe, LinkResult, LinkRule, RangeLink } from '../api/types';
import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

function describe(r: LinkRule, l: RangeLink): string {
  const [src, dst] = r.from === 'a' ? [l.rangeA, l.rangeB] : [l.rangeB, l.rangeA];
  const vlan = (v: string) => (v === 'all' ? 'any VLAN' : `VLAN ${v}`);
  return `${src} ${vlan(r.vlanSrc)} → ${dst} ${vlan(r.vlanDst)}: ${r.protocol || 'all'}${r.ports ? `/${r.ports}` : ''}`;
}

const summary = (r: unknown): string => {
  const res = r as LinkResult;
  const head = res.link ? `Link ${res.link.status}` : (res.result ?? 'Done');
  return [head, ...(res.apply ?? [])].join('\n');
};

export function NetworkPage() {
  const { client } = useSession();
  const range = useAsync(() => client.getRange(), [client]);
  const links = useAsync(() => client.links(), [client]);
  const action = useAction();
  const testing = useAction();
  const [probes, setProbes] = useState<LinkProbe[]>();
  const [peer, setPeer] = useState('');
  const [rule, setRule] = useState('');
  const [direction, setDirection] = useState<'out' | 'in' | 'both'>('out');
  const [allowInTesting, setAllow] = useState(false);

  const r = range.data;
  const vlans = vmsByVlan(r?.VMs ?? []);
  const router = (r?.VMs ?? []).find((v) => v.isRouter);

  const run = async (fn: () => Promise<unknown>) => {
    await action.run(fn, summary);
    links.reload();
  };

  const test = async (id: string) => {
    setProbes(undefined);
    const r = await testing.run(
      () => client.testLink(id),
      (x) => ((x as { failed: number }).failed ? 'Some checks do not match the rules' : 'The link behaves as its rules say'),
    );
    setProbes((r as { probes: LinkProbe[] } | undefined)?.probes);
  };

  const add = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => {
      const sides: ('a' | 'b')[] = direction === 'both' ? ['a', 'b'] : [direction === 'out' ? 'a' : 'b'];
      const specs = rule.split(/\s+/).filter(Boolean);
      const rules = specs.flatMap((s) => sides.map((side) => parseLinkRule(side, s)));
      return client.addLink(peer.trim(), rules, allowInTesting);
    });
  };

  return (
    <>
      <Card title="Network map">
        <Loading show={range.loading && !r} />
        <ErrorBox error={range.error} />
        {r ? (
          <div className="map">
            <div className="map-node">
              <b>{router?.name ?? 'router (not deployed)'}</b>
              <div className="muted small">
                <span className={`dot ${router?.poweredOn ? 'on' : 'off'}`} /> 192.0.2.{100 + r.rangeNumber}
              </div>
            </div>
            <div className="map-vlans">
              {vlans.length === 0 ? <p className="muted">No VMs yet.</p> : null}
              {vlans.map((v) => (
                <div className="map-vlan" key={v.vlan}>
                  <div className="muted small">{v.vlan === '?' ? 'No range IP' : `VLAN ${v.vlan} · 10.${r.rangeNumber}.${v.vlan}.0/24`}</div>
                  {v.vms.map((vm) => (
                    <div className="map-node" key={vm.name}>
                      <span className={`dot ${vm.poweredOn ? 'on' : 'off'}`} /> {vm.name}
                      <div className="muted small">{vm.ip || 'no IP'}</div>
                    </div>
                  ))}
                </div>
              ))}
            </div>
          </div>
        ) : null}
      </Card>

      <Card title="Links to other ranges" actions={<button className="link" onClick={links.reload}>refresh</button>}>
        <p className="muted small">Ranges are isolated. A link opens only the traffic listed here; the other range must agree.</p>
        <ErrorBox error={links.error} />
        {links.data?.length ? (
          <table>
            <thead>
              <tr>
                <th>Ranges</th>
                <th>Status</th>
                <th>In testing mode</th>
                <th>Allowed traffic</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {links.data.map((l) => (
                <tr key={l.id}>
                  <td>
                    {l.rangeA} ↔ {l.rangeB}
                  </td>
                  <td>
                    <span className={`badge ${l.status === 'active' ? 'ok' : 'warn'}`}>
                      {l.status === 'active' ? 'active' : `needs ${l.approvedA ? l.rangeB : l.rangeA}`}
                    </span>
                  </td>
                  <td>{l.allowInTesting ? 'allowed' : 'blocked'}</td>
                  <td className="small">
                    {(l.rules ?? []).map((x, i) => (
                      <div key={i}>{describe(x, l)}</div>
                    ))}
                  </td>
                  <td>
                    {l.status !== 'active' ? (
                      <button disabled={action.busy} onClick={() => run(() => client.approveLink(l.id))}>
                        Approve
                      </button>
                    ) : (
                      <button disabled={testing.busy} onClick={() => test(l.id)}>
                        {testing.busy ? 'Testing…' : 'Test'}
                      </button>
                    )}{' '}
                    <button
                      className="danger"
                      disabled={action.busy}
                      onClick={() => window.confirm(`Remove the link between ${l.rangeA} and ${l.rangeB}?`) && run(() => client.removeLink(l.id))}
                    >
                      Remove
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : links.data ? (
          <p className="muted">No links.</p>
        ) : null}

        <Notice message={testing.message} />
        <ErrorBox error={testing.error} />
        {probes ? (
          <ul className="small">
            {probes.map((p, i) => (
              <li key={i}>
                <span className={`badge ${p.got === 'untested' ? '' : p.ok ? 'ok' : 'state-error'}`}>{p.got === 'untested' ? 'skipped' : p.ok ? 'ok' : 'failed'}</span>{' '}
                {p.from} → {p.to}, {p.protocol}
                {p.port ? `/${p.port}` : ''}: expected {p.expected}, got {p.got}
                {p.note ? ` (${p.note})` : ''}
              </li>
            ))}
          </ul>
        ) : null}

        <form className="row wrap" onSubmit={add}>
          <input placeholder="Other range's ID" value={peer} onChange={(e) => setPeer(e.target.value)} required />
          <select value={direction} onChange={(e) => setDirection(e.target.value as typeof direction)} aria-label="Direction">
            <option value="out">this range → other</option>
            <option value="in">other → this range</option>
            <option value="both">both directions</option>
          </select>
          <input placeholder="Rules, e.g. 10:20:tcp:22 all:30:icmp" value={rule} onChange={(e) => setRule(e.target.value)} required size={34} />
          <label className="small">
            <input type="checkbox" checked={allowInTesting} onChange={(e) => setAllow(e.target.checked)} /> allow in testing mode
          </label>
          <button className="primary" type="submit" disabled={action.busy}>
            {action.busy ? 'Working…' : 'Add link'}
          </button>
        </form>
        <p className="muted small">
          Rule format: <code>source VLAN:destination VLAN[:protocol[:ports]]</code>. Updating the routers can take a minute.
        </p>
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>

      <TailscaleCard />
    </>
  );
}

function TailscaleCard() {
  const { client } = useSession();
  const t = useAsync(() => client.tailscale(), [client]);
  const s = t.data;
  const pending = s ? s.advertisedRoutes.filter((r) => !s.approvedRoutes.includes(r)) : [];
  return (
    <Card title="Tailscale" actions={<button className="link" onClick={t.reload}>refresh</button>}>
      <Loading show={t.loading && !s} />
      <ErrorBox error={t.error} />
      {s && !s.configured ? <p className="muted">Not set up. Add router.tailscale to the range config.</p> : null}
      {s?.configured ? (
        <dl className="facts">
          <dt>State</dt>
          <dd>
            <span className={`badge ${s.state === 'Running' ? 'ok' : 'warn'}`}>{s.state}</span>
          </dd>
          <dt>Machine</dt>
          <dd>
            {s.hostName} {s.ips.join(', ')}
          </dd>
          <dt>Routes</dt>
          <dd>
            {s.advertisedRoutes.join(', ') || 'none'}
            {s.state === 'Running' && pending.length ? (
              <div className="alert muted">Not approved in the tailnet yet: {pending.join(', ')}</div>
            ) : null}
          </dd>
          <dt>Exit node</dt>
          <dd>{s.exitNode ? 'offered' : 'no'}</dd>
          {s.health.map((h) => (
            <dd key={h}>{h}</dd>
          ))}
        </dl>
      ) : null}
    </Card>
  );
}
