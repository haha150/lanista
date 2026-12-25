/// <reference types="novnc__novnc" />
import { useEffect, useRef, useState } from 'react';
import type RFB from '@novnc/novnc';
import { Card, ErrorBox } from '../components';
import { useSession } from '../context';
import { useInterval } from '../hooks';

/** Connects an element to the screen of a VM (noVNC, loaded only when a screen is opened). */
export function useScreen(vmid: number, viewOnly = false) {
  const { client } = useSession();
  const screen = useRef<HTMLDivElement>(null);
  const rfb = useRef<RFB | null>(null);
  const [status, setStatus] = useState('Connecting…');
  const [error, setError] = useState<unknown>();
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setStatus('Connecting…');
    setError(undefined);
    (async () => {
      const [{ default: Client }, t] = await Promise.all([import('@novnc/novnc'), client.consoleTicket(vmid)]);
      if (cancelled || !screen.current) return;
      const c = new Client(screen.current, client.consoleURL(t.ticket, window.location.origin), {
        credentials: { username: '', target: '', password: t.password },
        wsProtocols: ['binary'],
      });
      c.scaleViewport = true;
      c.viewOnly = viewOnly;
      c.addEventListener('connect', () => setStatus('Connected'));
      c.addEventListener('disconnect', (e) => {
        rfb.current = null;
        if (!cancelled) setStatus(e.detail.clean ? 'Disconnected' : 'Connection lost');
      });
      rfb.current = c;
    })().catch((e) => {
      if (!cancelled) {
        setError(e);
        setStatus('Failed');
      }
    });
    return () => {
      cancelled = true;
      rfb.current?.disconnect();
      rfb.current = null;
    };
  }, [client, vmid, viewOnly, attempt]);

  return { screen, rfb, status, error, reconnect: () => setAttempt((n) => n + 1) };
}

/** Auto-shutdown must not switch off a range while somebody looks at one of its machines. */
export function useKeepRangeOn() {
  const { client } = useSession();
  useInterval(() => void client.autoShutdown().catch(() => undefined), 60000);
}

/** VNC console of one VM. */
export function ConsolePage({ vmid }: { vmid: number }) {
  const { screen, rfb, status, error, reconnect } = useScreen(vmid);
  useKeepRangeOn();
  return (
    <Card
      title={`Console: VM ${vmid} (${status})`}
      actions={
        <>
          <button onClick={() => rfb.current?.sendCtrlAltDel()}>Ctrl+Alt+Del</button>
          <button onClick={reconnect}>Reconnect</button>
          <a href="#/screens">All screens</a>
          <a href="#/range">Back to range</a>
        </>
      }
    >
      <ErrorBox error={error} />
      <div ref={screen} className="console" />
    </Card>
  );
}
