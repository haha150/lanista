import { useEffect, useRef, useState } from 'react';
import type { UserInteraction } from '@devolutions/iron-remote-desktop';
import type { ConnectLogin, ConnectMachine } from '../api/types';
import { splitUser } from '../api/client';
import { Card, ErrorBox, Loading } from '../components';
import { useSession } from '../context';
import { useAsync } from '../hooks';
import { useKeepRangeOn } from './Console';

/** Remote desktop (Windows) or SSH (everything else) in the browser, without WireGuard. */
export function RemotePage({ vmid }: { vmid: number }) {
  const { client } = useSession();
  const info = useAsync(() => client.connectInfo(), [client]);
  const machine = info.data?.machines.find((m) => m.proxmoxID === vmid);
  useKeepRangeOn();
  return (
    <>
      <Loading show={info.loading && !info.data} />
      <ErrorBox error={info.error ?? (info.data && !machine ? new Error('This range has no such machine.') : undefined)} />
      {machine ? <Remote machine={machine} hasKey={info.data?.usesKeys ?? false} /> : null}
    </>
  );
}

function Remote({ machine, hasKey }: { machine: ConnectMachine; hasKey: boolean }) {
  const kind = machine.rdpFile || (machine.os === 'windows' && !hasKey) ? 'rdp' : 'ssh';
  const known = machine.logins.filter((l) => l.password || (kind === 'ssh' && hasKey));
  const [login, setLogin] = useState<ConnectLogin>(known[0] ?? { user: '', password: '' });
  const [other, setOther] = useState(!known.length);
  const [session, setSession] = useState(known.length ? { login: known[0], n: 0 } : undefined);
  const [status, setStatus] = useState('');
  const [error, setError] = useState<unknown>();
  const report = useRef((s: string, e?: unknown) => {
    setStatus(s);
    setError(e);
  }).current;
  const connect = (l: ConnectLogin) => setSession((s) => ({ login: l, n: (s?.n ?? 0) + 1 }));
  const View = kind === 'rdp' ? Desktop : Terminal;
  return (
    <Card title={`${kind === 'rdp' ? 'Remote desktop' : 'SSH'}: ${machine.name}${status ? ` (${status})` : ''}`} actions={<a href="#/connect">Back to Connect</a>}>
      <form
        className="row wrap"
        onSubmit={(e) => {
          e.preventDefault();
          connect(login);
        }}
      >
        <label>
          Log in as{' '}
          <select
            value={other ? '' : login.user}
            onChange={(e) => {
              const l = known.find((k) => k.user === e.target.value);
              setOther(!l);
              setLogin(l ?? { user: '', password: '' });
              if (l) connect(l);
            }}
          >
            {known.map((l) => (
              <option key={l.user}>{l.user}</option>
            ))}
            <option value="">another user…</option>
          </select>
        </label>
        {other ? (
          <>
            <input required aria-label="User" placeholder={kind === 'rdp' ? 'DOMAIN\\user' : 'user'} autoComplete="off" value={login.user} onChange={(e) => setLogin({ ...login, user: e.target.value })} />
            <input required type="password" aria-label="Password" placeholder="password" autoComplete="off" value={login.password} onChange={(e) => setLogin({ ...login, password: e.target.value })} />
          </>
        ) : null}
        <button>{session ? 'Reconnect' : 'Connect'}</button>
      </form>
      <ErrorBox error={error} />
      {session ? <View key={session.n} vmid={machine.proxmoxID} login={session.login} report={report} /> : null}
    </Card>
  );
}

interface ViewProps {
  vmid: number;
  login: ConnectLogin;
  report: (status: string, error?: unknown) => void;
}

function Terminal({ vmid, login, report }: ViewProps) {
  const { client } = useSession();
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let cancelled = false;
    let stop = () => {};
    report('Connecting…');
    (async () => {
      const [{ Terminal: XTerm }, { FitAddon }, ticket] = await Promise.all([
        import('@xterm/xterm'),
        import('@xterm/addon-fit'),
        client.connectSession(vmid, 'ssh', login),
        import('@xterm/xterm/css/xterm.css'),
      ]);
      if (cancelled || !box.current) return;
      const term = new XTerm({ fontSize: 14, cursorBlink: true, scrollback: 5000 });
      const fit = new FitAddon();
      term.loadAddon(fit);
      term.open(box.current);
      const ws = new WebSocket(client.consoleURL(ticket, window.location.origin));
      ws.binaryType = 'arraybuffer';
      const keys = new TextEncoder();
      const send = (d: string | Uint8Array<ArrayBuffer>) => ws.readyState === WebSocket.OPEN && ws.send(d);
      const size = () => send(JSON.stringify({ cols: term.cols, rows: term.rows }));
      term.onData((d) => send(keys.encode(d)));
      term.onBinary((d) => send(Uint8Array.from(d, (c) => c.charCodeAt(0))));
      term.onResize(size);
      const watch = new ResizeObserver(() => fit.fit());
      watch.observe(box.current);
      ws.onopen = () => {
        fit.fit();
        size();
        term.focus();
      };
      ws.onmessage = (e) => {
        report('Connected');
        term.write(new Uint8Array(e.data as ArrayBuffer));
      };
      ws.onclose = (e) => !cancelled && report('Disconnected', e.code === 1000 ? undefined : new Error(e.reason || 'The connection was lost.'));
      stop = () => {
        watch.disconnect();
        ws.close();
        term.dispose();
      };
    })().catch((e) => !cancelled && report('Failed', e));
    return () => {
      cancelled = true;
      stop();
    };
  }, [client, vmid, login, report]);
  return <div ref={box} className="console terminal" />;
}

/** IronRDP is a web component that wants its settings before it is added to the page. */
function Desktop({ vmid, login, report }: ViewProps) {
  const { client } = useSession();
  const box = useRef<HTMLDivElement>(null);
  const [desktop, setDesktop] = useState<UserInteraction>();
  useEffect(() => {
    let cancelled = false;
    let ui: UserInteraction | undefined;
    const area = box.current;
    report('Connecting…');
    (async () => {
      const [rdp, ticket] = await Promise.all([
        import('@devolutions/iron-remote-desktop-rdp'),
        client.connectSession(vmid, 'rdp', login),
        import('@devolutions/iron-remote-desktop'),
      ]);
      await rdp.init('WARN');
      if (cancelled || !area) return;
      const element = Object.assign(document.createElement('iron-remote-desktop'), { module: rdp.Backend, scale: 'fit', flexcenter: 'true' });
      ui = await new Promise<UserInteraction>((ready) => {
        element.addEventListener('ready', (e) => ready((e as CustomEvent<{ irgUserInteraction: UserInteraction }>).detail.irgUserInteraction), { once: true });
        area.replaceChildren(element);
      });
      if (cancelled) return;
      const { user, domain } = splitUser(login.user);
      const config = ui
        .configBuilder()
        .withDestination(`vm-${vmid}:3389`) // the server knows the address from the ticket
        .withProxyAddress(client.consoleURL(ticket, window.location.origin))
        .withAuthToken('ticket')
        .withDesktopSize({ width: Math.max(800, area.clientWidth & ~3), height: Math.max(600, area.clientHeight) })
        .withExtension(rdp.credentialsCallback(() => ({ username: user, password: login.password, domain })))
        .build();
      const session = await ui.connect(config);
      if (cancelled) return ui.shutdown();
      ui.setVisibility(true);
      report('Connected');
      setDesktop(ui);
      const end = await session.run();
      if (!cancelled) report(`Disconnected: ${end.reason()}`);
    })().catch((e) => !cancelled && report('Failed', desktopError(e)));
    return () => {
      cancelled = true;
      ui?.shutdown();
      area?.replaceChildren();
    };
  }, [client, vmid, login, report]);
  return (
    <>
      <div className="row wrap">
        <button disabled={!desktop} onClick={() => desktop?.ctrlAltDel()}>
          Ctrl+Alt+Del
        </button>
        <button disabled={!desktop} onClick={() => desktop?.metaKey()}>
          Windows key
        </button>
      </div>
      <div ref={box} className="console desktop" />
    </>
  );
}

/** IronRDP rejects with an object of its own. The kinds: iron-remote-desktop, IronErrorKind. */
export function desktopError(e: unknown): Error {
  if (e instanceof Error) return e;
  const { kind: getKind, backtrace } = (e ?? {}) as { kind?: () => number; backtrace?: () => string };
  console.warn('remote desktop:', backtrace?.call(e) ?? e);
  const kind = getKind?.call(e);
  if (kind === 1 || kind === 2) return new Error('Windows did not accept this user and password.');
  if (kind === 3) return new Error('This user may not use remote desktop on this machine.');
  if (kind === 4 || kind === 5) return new Error('The machine does not answer. Is Windows still starting?');
  return new Error('The remote desktop could not start. The console on the Range page works without it.');
}
