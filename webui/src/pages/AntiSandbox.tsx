import { useState } from 'react';
import type { HiddenMachine } from '../api/types';
import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync, useInterval } from '../hooks';

const STATES: Record<string, string> = { off: 'normal VM', working: 'working', on: 'looks like a PC', error: 'failed' };

export function AntiSandboxPage() {
  const { client } = useSession();
  const state = useAsync(() => client.antisandbox(), [client]);
  const action = useAction();
  const [chosen, setChosen] = useState<string[]>([]);
  const [profile, setProfile] = useState('');
  const [owner, setOwner] = useState('');
  const [organization, setOrganization] = useState('');
  const [dropFiles, setDropFiles] = useState(true);
  const [browserData, setBrowserData] = useState(true);

  const machines = state.data?.machines ?? [];
  const profiles = state.data?.profiles ?? [];
  const working = machines.some((m) => m.state === 'working');
  useInterval(state.reload, 4000, working);
  // A VM that went wrong is only free again when it is in its old state
  const free = (m: HiddenMachine) => m.state === 'off' || (m.state === 'error' && !m.step);
  const wanted = machines.filter((m) => free(m) && chosen.includes(m.name)).map((m) => m.name);

  const enable = async () => {
    await action.run(() => client.enableAntisandbox({ machines: wanted, profile: profile || undefined, owner: owner.trim(), organization: organization.trim(), dropFiles, browserData }));
    setChosen([]);
    state.reload();
  };
  const disable = async (name: string) => {
    if (!window.confirm(`${name} goes back to the snapshot from before anti-sandbox. Everything that happened in it since then is lost. Continue?`)) return;
    await action.run(() => client.disableAntisandbox([name]));
    state.reload();
  };

  return (
    <>
      <Card title="Make Windows VMs look like real PCs">
        <p className="muted small">
          Some malware does nothing when it notices that it runs in a VM. This gives a VM the hardware of a PC, and removes the drivers and programs of a VM. Do it last: deploys leave these VMs alone afterwards. It takes a few minutes, and the VMs
          restart several times.
        </p>
        <Loading show={state.loading && !state.data} />
        <ErrorBox error={state.error} />
        {state.data && machines.length === 0 ? <p className="muted">There are no VMs yet. Deploy the range first.</p> : null}
        {machines.length > 0 ? (
          <table>
            <thead>
              <tr>
                <th>VM</th>
                <th>State</th>
                <th>What is still visible</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {machines.map((m) => (
                <tr key={m.proxmoxID}>
                  <td>
                    <label>
                      <input
                        type="checkbox"
                        disabled={!free(m) || working}
                        checked={free(m) && chosen.includes(m.name)}
                        onChange={() => setChosen((c) => (c.includes(m.name) ? c.filter((n) => n !== m.name) : [...c, m.name]))}
                      />{' '}
                      {m.name}
                    </label>
                  </td>
                  <td className="small">
                    <span className="badge">{STATES[m.state] ?? m.state}</span> {m.state === 'on' ? profiles.find((p) => p.name === m.profile)?.description : null}
                    {m.state === 'working' ? m.step : null}
                    {m.error ? <div className="alert error small">{m.error}</div> : null}
                  </td>
                  <td className="small">
                    {m.remaining.map((r) => (
                      <div key={r}>{r}</div>
                    ))}
                    {m.notes.map((n) => (
                      <div key={n} className="muted">
                        Did not work: {n}
                      </div>
                    ))}
                  </td>
                  <td>
                    {m.state === 'on' || (m.state === 'error' && m.step) ? (
                      <button disabled={action.busy || working} onClick={() => disable(m.name)}>
                        Turn off
                      </button>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : null}
        <div className="row wrap">
          <label className="small">
            Looks like{' '}
            <select value={profile} onChange={(e) => setProfile(e.target.value)}>
              {profiles.map((p, i) => (
                <option key={p.name} value={i ? p.name : ''}>
                  {p.description}
                </option>
              ))}
            </select>
          </label>
          <input placeholder="owner (default: a made-up name)" value={owner} maxLength={60} onChange={(e) => setOwner(e.target.value)} />
          <input placeholder="organization (optional)" value={organization} maxLength={60} onChange={(e) => setOrganization(e.target.value)} />
          <label className="small">
            <input type="checkbox" checked={dropFiles} onChange={(e) => setDropFiles(e.target.checked)} /> documents and pictures
          </label>
          <label className="small">
            <input type="checkbox" checked={browserData} onChange={(e) => setBrowserData(e.target.checked)} /> browser history
          </label>
          <button className="primary" disabled={action.busy || working || !wanted.length} onClick={enable}>
            Turn on{wanted.length ? ` for ${wanted.length} VM(s)` : ''}
          </button>
        </div>
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>
    </>
  );
}
