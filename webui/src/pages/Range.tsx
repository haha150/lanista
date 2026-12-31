import { useCallback, useEffect, useState, type FormEvent } from 'react';
import type { Expiry, Range } from '../api/types';
import { allowSummary, serverTime } from '../api/client';
import { Card, confirmByTyping, ErrorBox, Loading, LogHistory, LogViewer, Notice, StateBadge } from '../components';
import { useSession } from '../context';
import { partText } from '../deployTags';
import { useAction, useAsync, useInterval } from '../hooks';
import { DeployTags } from './DeployTags';

const BUSY_STATES = ['DEPLOYING', 'DESTROYING'];

function fmtDate(s?: string): string {
  if (!s || s.startsWith('0001-')) return 'never';
  const d = new Date(s);
  return isNaN(d.getTime()) ? s : d.toLocaleString();
}

export function RangePage() {
  const { client } = useSession();
  const range = useAsync(() => client.getRange(), [client]);
  const action = useAction();
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [alsoKept, setAlsoKept] = useState(false);
  const [tags, setTags] = useState<string[]>([]);
  const [limit, setLimit] = useState('');
  const [except, setExcept] = useState(false);
  const [force, setForce] = useState(false);
  const [updating, setUpdating] = useState(false);

  const r: Range | undefined = range.data;
  const busy = !!r?.rangeState && BUSY_STATES.includes(r.rangeState.toUpperCase());
  // refresh the range state while a deploy is running
  useInterval(range.reload, 5000, busy);

  const machines = selected.size ? [...selected] : ['all'];
  const target = selected.size ? `${selected.size} selected VM(s)` : 'all VMs';
  // Ticked VMs count for every button of the page
  const only = selected.size ? [...selected].join(',') : limit.trim();
  const exclude = except ? [...selected] : [];
  const runRoles = () =>
    act(() => client.deploy({ tags: 'user-defined-roles', limit: selected.size ? only : '', force }), `Run the Ansible roles of ${target} again, with the settings that are in the saved config?`);
  const updateWindows = () =>
    act(async () => {
      const machines = (await client.connectInfo()).machines.filter((m) => m.os === 'windows' && m.poweredOn && (!selected.size || selected.has(m.name)));
      if (!machines.length) throw new Error('None of these is a Windows VM that is on.');
      await client.updateWindows(machines.map((m) => m.name));
      setUpdating(true);
      return { result: `Installing updates on ${machines.map((m) => m.name).join(', ')}. The deploy log below shows when it is done. Do not deploy before that.` };
    }, `Install all Windows updates on ${target}? This can take an hour or more, and the VMs restart by themselves.`);
  const act = async (fn: () => Promise<unknown>, confirmText?: string) => {
    if (confirmText && !window.confirm(confirmText)) return;
    await action.run(fn);
    range.reload();
  };

  const toggle = (name: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(name)) n.delete(name);
      else n.add(name);
      return n;
    });

  const fetchLogs = useCallback((cursor: number) => client.rangeLogs(cursor), [client]);
  const vms = r?.VMs ?? [];

  return (
    <>
      <Card
        title={
          r ? (
            <>
              {r.name || r.rangeID} <StateBadge state={r.rangeState} />
            </>
          ) : (
            'Range'
          )
        }
        actions={
          <>
            <button className="link" onClick={range.reload}>
              refresh
            </button>
            {busy ? (
              <button className="danger" disabled={action.busy} onClick={() => act(() => client.abortDeploy(), 'Abort the running deploy?')}>
                Abort deploy
              </button>
            ) : null}
            <button
              className="primary"
              disabled={action.busy || busy}
              onClick={() => act(() => client.deploy({ tags: tags.join(','), limit: exclude.length ? '' : only, exclude, force }), ['Deploy the range?', partText(tags), only && `${exclude.length ? 'All except' : 'Only on'}: ${only.split(',').join(', ')}`].filter(Boolean).join('\n\n'))}
            >
              {busy ? 'Deploying…' : tags.length || only ? 'Deploy only a part' : 'Deploy'}
            </button>
          </>
        }
      >
        <Loading show={range.loading && !r} />
        <ErrorBox error={range.error} />
        {r?.expiry?.soon ? (
          <div className="alert error" role="alert">
            <b>{r.expiry.message}.</b> To keep the VMs, change the end date below.
          </div>
        ) : null}
        {r?.expiry?.error ? <ErrorBox error={`Lanista could not delete the VMs: ${r.expiry.error}`} /> : null}
        {r ? (
          <dl className="stats">
            <div>
              <dt>Range</dt>
              <dd>{r.rangeID}</dd>
            </div>
            <div>
              <dt>Network</dt>
              <dd>10.{r.rangeNumber}.0.0/16</dd>
            </div>
            <div>
              <dt>VMs on</dt>
              <dd>
                {vms.filter((v) => v.poweredOn).length} of {vms.length}
              </dd>
            </div>
            <div>
              <dt>Last deploy</dt>
              <dd>{fmtDate(r.lastDeployment)}</dd>
            </div>
            <div>
              <dt>Testing mode</dt>
              <dd>{r.testingEnabled ? <span className="badge warn">on</span> : 'off'}</dd>
            </div>
            {r.expiry ? (
              <div>
                <dt>End date</dt>
                <dd>{serverTime(r.expiry.expiresAt)}</dd>
              </div>
            ) : null}
          </dl>
        ) : null}
        <div className="row wrap">
          {r?.testingEnabled ? (
            <>
              <button disabled={action.busy} onClick={() => act(() => client.testingStop(false), 'Stop testing mode? This reverts the VMs to the snapshots from when testing started, so everything done in them since then is lost.')}>
                Stop testing
              </button>
              <button
                className="danger"
                disabled={action.busy}
                onClick={() =>
                  act(
                    () => client.testingStop(true),
                    'Force-stop testing? This may leak telemetry/signatures if your VMs are dirty.',
                  )
                }
              >
                Force stop testing
              </button>
            </>
          ) : (
            <button
              disabled={action.busy}
              onClick={() => act(() => client.testingStart(), 'Start testing mode (snapshot VMs and block internet)?')}
            >
              Start testing
            </button>
          )}
        </div>
        <details className="small">
          <summary className="muted">Choose what to deploy</summary>
          <DeployTags value={tags} onChange={setTags} />
          <div className="row wrap">
            {selected.size ? (
              <>
                <span>You ticked {selected.size} VM(s) below:</span>
                <label>
                  <input type="radio" name="ticked" checked={!except} onChange={() => setExcept(false)} /> deploy only these
                </label>
                <label>
                  <input type="radio" name="ticked" checked={except} onChange={() => setExcept(true)} /> deploy all others, and leave these alone
                </label>
              </>
            ) : vms.length ? (
              <span>To deploy only some VMs, tick them below, or write their names:</span>
            ) : null}
            {selected.size ? null : <input aria-label="Only these VMs" placeholder="for example web*" value={limit} onChange={(e) => setLimit(e.target.value)} />}
            <label>
              <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> even in testing mode
            </label>
          </div>
        </details>
        {action.busy ? <p className="muted small">Working… Shutting down can take a few minutes.</p> : null}
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>

      {r?.testingEnabled ? <AllowedCard range={r} reload={range.reload} /> : null}

      <Card title={`VMs (${vms.length})`} actions={selected.size ? <button className="link" onClick={() => setSelected(new Set())}>clear selection</button> : null}>
        {vms.length > 0 ? (
          <div className="row wrap">
            <button disabled={action.busy} onClick={() => act(() => client.powerOn(machines))}>
              Power on {target}
            </button>
            <button disabled={action.busy} onClick={() => act(() => client.shutDown(machines), `Shut down ${target}?`)}>
              Shut down
            </button>
            <button disabled={action.busy} onClick={() => act(() => client.restart(machines), `Restart ${target}?`)}>
              Restart
            </button>
            <button
              className="danger"
              disabled={action.busy}
              title="Like pulling the plug. For VMs that hang."
              onClick={() => act(() => client.powerOff(machines), `Power off ${target} without shutting down? This can damage data. Use it for VMs that hang.`)}
            >
              Force off
            </button>
            <button disabled={action.busy || busy} title="After you changed a role or its settings. Nothing else is deployed." onClick={runRoles}>
              Run roles again
            </button>
            <button disabled={action.busy || busy || r?.testingEnabled} title="Installs all updates on the Windows VMs" onClick={updateWindows}>
              Windows updates
            </button>
            {selected.size ? (
              <button
                className="danger"
                disabled={action.busy || busy}
                onClick={() => {
                  const chosen = vms.filter((vm) => selected.has(vm.name));
                  void act(async () => {
                    for (const vm of chosen) await client.destroyVM(vm.proxmoxID);
                    setSelected(new Set());
                    return { result: `Deleted ${chosen.map((vm) => vm.name).join(', ')}. The next deploy creates them again unless you remove them from the config.` };
                  }, `Delete ${chosen.map((vm) => vm.name).join(', ')} with everything on it?`);
                }}
              >
                Delete
              </button>
            ) : null}
          </div>
        ) : null}
        {vms.length === 0 ? (
          <p className="muted">
            No VMs yet. Put a range together in the <a href="#/builder">Builder</a>, then deploy it.
          </p>
        ) : (
          <table>
            <thead>
              <tr>
                <th />
                <th>Name</th>
                <th>Proxmox ID</th>
                <th>IP</th>
                <th>Power</th>
                {vms.some((v) => v.node) ? <th>Node</th> : null}
                <th>CPU</th>
                <th>RAM</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {vms.map((vm) => (
                <tr key={vm.proxmoxID || vm.name}>
                  <td>
                    <input type="checkbox" aria-label={`Choose ${vm.name}`} checked={selected.has(vm.name)} onChange={() => toggle(vm.name)} />
                  </td>
                  <td>
                    <b>{vm.name}</b>
                    {vm.isRouter ? <span className="badge small">router</span> : null}
                  </td>
                  <td>{vm.proxmoxID}</td>
                  <td>{vm.ip && vm.ip !== 'null' ? vm.ip : '–'}</td>
                  <td>
                    <span className={`dot ${vm.poweredOn ? 'on' : 'off'}`} /> {vm.offline ? 'node off' : vm.poweredOn ? 'on' : 'off'}
                  </td>
                  {vms.some((v) => v.node) ? <td>{vm.node}</td> : null}
                  <td>{vm.cpu}</td>
                  <td>{vm.ram} GB</td>
                  <td>{vm.poweredOn ? <a href={`#/console/${vm.proxmoxID}`}>console</a> : null}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      <AutoShutdownCard />
      <ScheduleCard changed={range.reload} />
      <ExpiryCard changed={range.reload} />

      <Card title="Deploy logs">
        <LogViewer fetchChunk={fetchLogs} follow={busy || updating} />
        <LogHistory name="deploys" list={() => client.rangeLogHistory()} open={(id) => client.rangeLogByID(id)} />
      </Card>

      {r?.rangeID && vms.length > 0 ? (
        <Card title="Start over">
          <p className="small">
            Deletes the VMs in {r.rangeID} with everything on them. The range and its config stay, so you can deploy again. VMs that the config
            says to keep stay too, with the router.
          </p>
          <label className="check small">
            <input type="checkbox" checked={alsoKept} onChange={(e) => setAlsoKept(e.target.checked)} /> <span>Also delete the VMs to keep</span>
          </label>
          <button
            className="danger"
            disabled={action.busy || busy}
            onClick={() => {
              const id = r.rangeID ?? '';
              if (confirmByTyping(`Delete the VMs of range ${id}${alsoKept ? ', also those to keep' : ''}?`, id)) void act(() => client.destroyRangeVMs(id, alsoKept));
            }}
          >
            Delete all VMs
          </button>
        </Card>
      ) : null}
    </>
  );
}

function AllowedCard({ range, reload }: { range: Range; reload: () => void }) {
  const { client } = useSession();
  const action = useAction();
  const [target, setTarget] = useState('');
  const allowed = [...(range.allowedDomains ?? []), ...(range.allowedIPs ?? [])].filter(Boolean);
  const run = async (fn: () => Promise<string>) => {
    await action.run(fn, (r) => r as string);
    reload();
  };
  const allow = async (e: FormEvent) => {
    e.preventDefault();
    await run(async () => allowSummary(await client.testingAllow(target), 'Allowed'));
    setTarget('');
  };
  return (
    <Card title="Allowed during testing">
      <p className="muted small">Testing mode blocks the internet. The VMs can still reach what is listed here.</p>
      {allowed.length ? (
        <ul>
          {allowed.map((a) => (
            <li key={a}>
              {a}{' '}
              <button className="link" disabled={action.busy} aria-label={`remove ${a}`} onClick={() => run(async () => allowSummary(await client.testingDeny(a), 'Blocked again'))}>
                remove
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p>Nothing.</p>
      )}
      <form className="row wrap" onSubmit={allow}>
        <input placeholder="example.com or 192.0.2.10" value={target} onChange={(e) => setTarget(e.target.value)} required />
        <button type="submit" disabled={action.busy}>
          {action.busy ? 'Working…' : 'Allow'}
        </button>
      </form>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}

function AutoShutdownCard() {
  const { client } = useSession();
  const cur = useAsync(() => client.autoShutdown(), [client]);
  const action = useAction();
  const [value, setValue] = useState('');
  const t = cur.data?.autoShutdownTimeout;
  const save = async (v: string) => {
    await action.run(() => client.setAutoShutdown(v), () => 'Saved');
    cur.reload();
  };
  return (
    <Card title="Auto-shutdown">
      <ErrorBox error={cur.error} />
      {t ? (
        <>
          <p className="small">
            Shuts down this range after it has been idle for: <b>{t.effective}</b>{' '}
            <span className="muted">({t.rangeOverride ? 'set for this range' : 'server default'}; server default: {t.serverDefault})</span>
          </p>
          <div className="row wrap">
            <input placeholder="e.g. 4h, 90m, 0 = never" value={value} onChange={(e) => setValue(e.target.value)} />
            <button disabled={action.busy || !value.trim()} onClick={() => save(value.trim())}>
              Set
            </button>
            <button disabled={action.busy || !t.rangeOverride} onClick={() => save('')}>
              Use server default
            </button>
          </div>
        </>
      ) : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}

const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];

function ScheduleCard({ changed }: { changed: () => void }) {
  const { client } = useSession();
  const cur = useAsync(() => client.schedule(), [client]);
  const action = useAction();
  const [start, setStart] = useState('');
  const [stop, setStop] = useState('');
  const [days, setDays] = useState(DAYS);
  const s = cur.data;
  const active = !!(s?.start || s?.stop);
  useEffect(() => {
    if (!s) return;
    setStart(s.start);
    setStop(s.stop);
    setDays(s.days.length ? s.days : DAYS);
  }, [s]);
  const run = async (fn: () => Promise<unknown>, done: string) => {
    await action.run(fn, () => done);
    cur.reload();
    changed();
  };
  const toggle = (day: string) => setDays(DAYS.filter((d) => (d === day) !== days.includes(d)));
  return (
    <Card title="Schedule">
      <ErrorBox error={cur.error} />
      {s ? (
        <>
          <p className="small">
            {s.message}.{' '}
            <span className="muted">
              {s.nextStart ? `Next on: ${serverTime(s.nextStart)}. ` : ''}
              {s.nextStop ? `Next off: ${serverTime(s.nextStop)}. ` : ''}
              VMs that you turn on or off yourself in between stay as they are.
            </span>
          </p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void run(() => client.setSchedule(start, stop, days), 'Saved');
            }}
          >
            <div className="row wrap">
              <label>
                On at <input type="time" value={start} onChange={(e) => setStart(e.target.value)} />
              </label>
              <label>
                Off at <input type="time" value={stop} onChange={(e) => setStop(e.target.value)} />
              </label>
              <span className="muted small">Leave one empty to do only the other.</span>
            </div>
            <div className="row wrap">
              {DAYS.map((day) => (
                <label key={day}>
                  <input type="checkbox" checked={days.includes(day)} onChange={() => toggle(day)} /> {day}
                </label>
              ))}
            </div>
            <div className="row wrap">
              <button type="submit" disabled={action.busy || (!start && !stop) || !days.length}>
                Save schedule
              </button>
              <button type="button" disabled={action.busy || !active} onClick={() => run(() => client.removeSchedule(), 'The schedule is off')}>
                Turn off
              </button>
            </div>
          </form>
        </>
      ) : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}

function ExpiryCard({ changed }: { changed: () => void }) {
  const { client } = useSession();
  const cur = useAsync(() => client.expiry(), [client]);
  const action = useAction();
  const [at, setAt] = useState('');
  const e = cur.data;
  const reload = () => {
    cur.reload();
    changed();
  };
  const set = async () => {
    // The server says what would be deleted, and that exact time is set
    const plan = await action.run(() => client.expiry(at), () => '');
    if (plan === undefined) return;
    const { message, expiresAt } = plan as Expiry;
    if (!window.confirm(`${message}.\n\nSet this end date?`)) return;
    if (await action.run(() => client.setExpiry(expiresAt), () => 'The end date is set')) setAt('');
    reload();
  };
  const remove = async () => {
    await action.run(() => client.removeExpiry(), () => 'The end date is removed');
    reload();
  };
  return (
    <Card title="End date">
      <ErrorBox error={cur.error} />
      {e ? (
        <>
          <p className="small">
            {e.message}. {e.expiresAt ? null : <span className="muted">With an end date, a range that is only needed for some days does not take up space forever.</span>}
          </p>
          <form
            className="row wrap"
            onSubmit={(event) => {
              event.preventDefault();
              void set();
            }}
          >
            <label>
              Delete all VMs at <input type="datetime-local" value={at} onChange={(event) => setAt(event.target.value)} required />
            </label>
            <span className="muted small">time of the server ({e.timeZone})</span>
            <button type="submit" className="danger" disabled={action.busy || !at}>
              Set end date
            </button>
            <button type="button" disabled={action.busy || !e.expiresAt} onClick={remove}>
              Remove end date
            </button>
          </form>
        </>
      ) : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
