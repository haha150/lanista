import { useState } from 'react';
import { encode } from 'uqr';
import type { ConnectInfo, ConnectMachine, GuacamoleStatus } from '../api/types';
import { Card, CopyButton, ErrorBox, Loading, Notice, download } from '../components';
import { useSession } from '../context';
import { GitLink } from './Git';
import { inGuacamole, openInTab } from '../guacamole';
import { useAction, useAsync, useInterval } from '../hooks';
import { makeZip } from '../zip';

/** How to reach a range from your own computer. `lanista connect` shows the same in a terminal. */
export function ConnectPage() {
  const { client } = useSession();
  const info = useAsync(() => client.connectInfo(), [client]);
  // Without an answer the page works as if there is no Guacamole
  const guacamole = useAsync(() => client.guacamole(), [client]);
  useInterval(() => {
    info.reload();
    guacamole.reload();
  }, 15000);

  return (
    <>
      <Card title="1. Connect your device">
        <p className="muted small">
          You only do this once per device. {info.data ? `Then ${info.data.network}, the network of range ${info.data.rangeID}, is reachable from it.` : null}
        </p>
        <div className="connect-ways">
          <WireGuard />
          {info.data?.tailnet ? <TailnetJoin name={info.data.tailnet} /> : null}
        </div>
      </Card>
      <Card title="2. Use your machines">
        <Loading show={info.loading && !info.data} />
        <ErrorBox error={info.error} />
        {info.data ? <Machines info={info.data} guacamole={guacamole.data?.state} /> : null}
      </Card>
      <GitLink />
      <p className="muted small">
        Without step 1, use “remote desktop here” and “SSH here”: they open in the browser. In a terminal, <code>lanista connect</code> shows this list and <code>lanista connect MACHINE</code> logs you in.
      </p>
    </>
  );
}

function WireGuard() {
  const { client } = useSession();
  const action = useAction();
  const [qr, setQR] = useState<string>();
  const get = async (then: (conf: string) => void) => {
    const conf = await action.run(() => client.wireguardConfig(), () => ' ');
    if (typeof conf === 'string' && conf) then(conf);
  };
  return (
    <div>
      <h3>With WireGuard</h3>
      <ol>
        <li>
          Install the{' '}
          <a href="https://www.wireguard.com/install/" target="_blank" rel="noreferrer">
            WireGuard app
          </a>
          .
        </li>
        <li>Import the file on a computer, or scan the QR code with a phone.</li>
        <li>Switch the connection on.</li>
      </ol>
      <div className="row wrap">
        <button className="primary" disabled={action.busy} onClick={() => get((c) => download('lanista.conf', c))}>
          Download file
        </button>
        <button disabled={action.busy} onClick={() => (qr ? setQR(undefined) : get(setQR))}>
          {qr ? 'Hide QR code' : 'Show QR code'}
        </button>
      </div>
      {qr ? (
        <>
          <QRCode text={qr} />
          <p className="muted small">The code contains your private key. Use the file and the code on one device at a time.</p>
        </>
      ) : null}
      <ErrorBox error={action.error} />
    </div>
  );
}

function QRCode({ text }: { text: string }) {
  const { data, size } = encode(text, { ecc: 'L', border: 3 });
  const path = data.flatMap((row, y) => row.map((on, x) => (on ? `M${x} ${y}h1v1h-1z` : ''))).join('');
  return (
    <svg className="qr" viewBox={`0 0 ${size} ${size}`} shapeRendering="crispEdges" role="img" aria-label="WireGuard QR code">
      <path d={path} fill="#000" />
    </svg>
  );
}

function TailnetJoin({ name }: { name: string }) {
  const { client } = useSession();
  const action = useAction();
  const [command, setCommand] = useState<string>();
  const join = async () => {
    const r = await action.run(() => client.joinTailnet(name), () => ' ');
    setCommand((r as { command: string } | undefined)?.command);
  };
  return (
    <div>
      <h3>Or with the tailnet {name}</h3>
      <ol>
        <li>
          Install the{' '}
          <a href="https://tailscale.com/download" target="_blank" rel="noreferrer">
            Tailscale app
          </a>
          . You need no account.
        </li>
        <li>Get a command and run it on that device.</li>
      </ol>
      <button className={command ? '' : 'primary'} disabled={action.busy} onClick={join}>
        {command ? 'Get another one' : 'Get the command'}
      </button>
      {command ? (
        <>
          <pre className="log">{command}</pre>
          <p className="muted small">
            It works once, within an hour. <CopyButton text={command} />
          </p>
        </>
      ) : null}
      <ErrorBox error={action.error} />
    </div>
  );
}

export function Machines({ info, guacamole }: { info: ConnectInfo; guacamole?: GuacamoleStatus['state'] }) {
  const { client } = useSession();
  const action = useAction();
  if (!info.machines.length) {
    return (
      <p className="muted">
        There are none yet. <a href="#/config">Edit the config</a> and <a href="#/range">deploy the range</a>.
      </p>
    );
  }
  const getKey = () =>
    action.run(
      async () => download(`${info.rangeID}-machine-credentials.zip`, await client.machineCredentials()),
      () => 'Downloaded. Unzip it, and add -i ssh/lanista_ed25519 to the ssh command.',
    );
  const desktops = info.machines.filter((m) => m.rdpFile);
  const getDesktops = () => download(`${info.rangeID}-rdp.zip`, new Blob([makeZip(desktops.map((m) => ({ name: `${m.name}.rdp`, text: m.rdpFile })))]), 'application/zip');
  const getHosts = () =>
    action.run(
      async () => download(`${info.rangeID}-hosts.txt`, await client.etcHosts()),
      () => 'Downloaded. Add its lines to /etc/hosts, or on Windows to C:\\Windows\\System32\\drivers\\etc\\hosts, to use names instead of addresses.',
    );
  const open = (vmid?: number, user?: string) =>
    action.run(
      () => openInTab(() => client.openGuacamole(vmid, user)),
      () => 'Opened in a new tab.',
    );
  return (
    <>
      {guacamole === 'running' ? (
        <div className="row wrap">
          <button disabled={action.busy} onClick={() => open()}>
            Open Guacamole
          </button>
          <span className="muted small">All your machines in one place, in a new tab.</span>
        </div>
      ) : null}
      {info.usesKeys ? (
        <div className="row wrap">
          <span>This range uses an SSH key instead of passwords.</span>
          <button disabled={action.busy} onClick={getKey}>
            Download SSH key
          </button>
        </div>
      ) : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
      <div className="table-scroll">
        <table className="stack">
          <thead>
            <tr>
              <th>Machine</th>
              <th>Address</th>
              <th>Login and password</th>
              <th>Connect</th>
            </tr>
          </thead>
          <tbody>
            {info.machines.map((m) => (
              <MachineRow key={m.proxmoxID} m={m} open={inGuacamole(guacamole, m) ? (user) => open(m.proxmoxID, user) : undefined} busy={action.busy} />
            ))}
          </tbody>
        </table>
      </div>
      <div className="row wrap small">
        {desktops.length > 1 ? (
          <button className="link" onClick={getDesktops}>
            all remote desktop files
          </button>
        ) : null}
        <button className="link" disabled={action.busy} onClick={getHosts}>
          names of the machines for your hosts file
        </button>
      </div>
      <p className="muted small">These are the logins Lanista sets up. Passwords changed on a machine are not known here.</p>
    </>
  );
}

/** open: opens the machine in Guacamole. Without it, the link goes to the built-in viewer. */
function MachineRow({ m, open, busy }: { m: ConnectMachine; open?: (user: string) => void; busy: boolean }) {
  const [chosen, setChosen] = useState('');
  const user = m.logins.find((l) => l.user === chosen)?.user ?? m.logins[0]?.user;
  const here = m.rdpFile ? 'remote desktop here' : 'SSH here';
  return (
    <tr>
      <td>
        <span className={`dot ${m.poweredOn ? 'on' : 'off'}`} title={m.poweredOn ? 'on' : 'off'} /> {m.name}
      </td>
      <td className="nowrap">{m.ip ? <>{m.ip} <CopyButton text={m.ip} /></> : <span className="muted">unknown</span>}</td>
      <td>
        {m.logins.length ? (
          <div className="logins">
            {m.logins.map((l) => (
              <Login key={l.user} user={l.user} password={l.password} />
            ))}
          </div>
        ) : (
          <span className="muted">unknown</span>
        )}
      </td>
      <td>
        {m.poweredOn ? (
          <>
            {open ? (
              <>
                <div className="row wrap here">
                  <button className="link nowrap" disabled={busy} onClick={() => open(user)}>
                    {here}
                  </button>
                  {m.logins.length > 1 ? (
                    <label className="small">
                      as{' '}
                      <select aria-label={`Log in to ${m.name} as`} value={user} onChange={(e) => setChosen(e.target.value)}>
                        {m.logins.map((l) => (
                          <option key={l.user}>{l.user}</option>
                        ))}
                      </select>
                    </label>
                  ) : null}
                </div>
                <div>
                  <a className="nowrap small" href={`#/remote/${m.proxmoxID}`}>
                    without Guacamole
                  </a>
                </div>
              </>
            ) : m.ip && m.os ? (
              <div>
                <a className="nowrap" href={`#/remote/${m.proxmoxID}`}>
                  {here}
                </a>
              </div>
            ) : null}
            {m.rdpFile ? (
              <button className="link" onClick={() => download(`${m.name}.rdp`, m.rdpFile, 'application/x-rdp')}>
                remote desktop file
              </button>
            ) : null}
            {m.ssh ? (
              <div className="nowrap">
                <code>ssh {m.ssh}</code> <CopyButton text={`ssh ${m.ssh}`} />
              </div>
            ) : null}
            <a className="nowrap" href={`#/console/${m.proxmoxID}`}>
              console
            </a>
          </>
        ) : (
          <span className="muted">
            Powered off. <a href="#/range">Turn it on</a>
          </span>
        )}
      </td>
    </tr>
  );
}

function Login({ user, password }: { user: string; password: string }) {
  return (
    <>
      <code>{user}</code>
      {password ? (
        <span className="nowrap">
          <code>{password}</code> <CopyButton text={password} />
        </span>
      ) : (
        <span className="muted">SSH key</span>
      )}
    </>
  );
}
