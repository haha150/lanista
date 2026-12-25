import { useCallback, useEffect, useState, type ReactNode } from 'react';
import type { GuacamoleSettings, GuacamoleStatus } from '../api/types';
import { Card, ErrorBox, fmtDate, Loading, LogViewer, Notice } from '../components';
import { useSession } from '../context';
import { guacamoleAddress } from '../guacamole';
import { useAction, useAsync, useInterval } from '../hooks';

/** #/guacamole: starts a Guacamole session and goes there. Links that people share in Guacamole come through here. */
export function GuacamolePage() {
  const { client } = useSession();
  const [error, setError] = useState<unknown>();
  const go = useCallback(async () => {
    setError(undefined);
    try {
      window.location.replace(await guacamoleAddress(client));
    } catch (e) {
      setError(e);
    }
  }, [client]);
  useEffect(() => void go(), [go]);
  if (!error) return <p className="muted">Opening Guacamole…</p>;
  return (
    <Card title="Guacamole did not open">
      <ErrorBox error={error} />
      <div className="row wrap">
        <button className="primary" onClick={() => void go()}>
          Try again
        </button>
        <a href="#/connect">Go to Connect</a>
      </div>
    </Card>
  );
}

const STATES: Record<GuacamoleStatus['state'], { label: string; tone: string }> = {
  absent: { label: 'not installed', tone: '' },
  deploying: { label: 'deploying', tone: 'warn' },
  running: { label: 'running', tone: 'ok' },
  unreachable: { label: 'does not answer', tone: 'state-error' },
  failed: { label: 'deploy failed', tone: 'state-error' },
};

/** For admins: the server's Guacamole. */
export function GuacamoleCard() {
  const { client } = useSession();
  const status = useAsync(() => client.guacamole(), [client]);
  const action = useAction();
  const s = status.data;
  const deploying = s?.state === 'deploying';
  useInterval(status.reload, deploying ? 3000 : 15000);
  const fetchLog = useCallback((cursor: number) => client.guacamoleLog(cursor), [client]);

  const act = async (fn: () => Promise<unknown>, message?: (r: unknown) => string, question?: string) => {
    if (question && !window.confirm(question)) return;
    await action.run(fn, message);
    status.reload();
  };
  const isNew = s?.state === 'absent' || s?.state === 'failed';
  const log = s ? <LogViewer key={s.state} fetchChunk={fetchLog} follow={deploying} /> : null;

  return (
    <Card
      title={
        <>
          Guacamole {s ? <span className={`badge ${STATES[s.state].tone}`}>{STATES[s.state].label}</span> : null}
        </>
      }
      actions={
        s ? (
          <>
            <button
              className={isNew ? 'primary' : ''}
              disabled={action.busy || deploying}
              onClick={() => act(() => client.deployGuacamole(), undefined, isNew ? undefined : 'Update Guacamole? People who use it now can lose their connection.')}
            >
              {deploying ? 'Deploying…' : isNew ? 'Deploy' : 'Update'}
            </button>
            {s.state !== 'absent' ? (
              <button
                className="danger"
                disabled={action.busy || deploying}
                onClick={() => act(() => client.removeGuacamole(), undefined, 'Remove Guacamole? This deletes its VM with all recordings. Remote desktop and SSH in the browser work without it.')}
              >
                Remove
              </button>
            ) : null}
          </>
        ) : null
      }
    >
      <p className="muted small">
        Optional. Remote desktop and SSH in the browser with file transfer, shared sessions and recordings. It runs in a VM of its own, and people get in with their Lanista
        account.
      </p>
      <Loading show={status.loading && !s} />
      <ErrorBox error={status.error ?? s?.error} />
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
      {s && s.state !== 'absent' ? (
        <>
          <div className="row wrap">
            <span>
              Version {s.version}, {s.connections} connections. Last sync: {fmtDate(s.lastSync) || 'never'}
            </span>
            <button
              disabled={action.busy || s.state !== 'running'}
              title="Bring machines, logins and access up to date"
              onClick={() => act(() => client.syncGuacamole(), (r) => `Synced ${(r as GuacamoleStatus).connections} connections`)}
            >
              Sync now
            </button>
          </div>
          {deploying || s.state === 'failed' ? (
            log
          ) : (
            <details>
              <summary>Log of the last deploy</summary>
              {log}
            </details>
          )}
        </>
      ) : null}
      {s ? <Settings settings={s.settings} disabled={action.busy || deploying} save={(changes) => act(() => client.saveGuacamoleSettings(changes), () => 'Saved')} /> : null}
    </Card>
  );
}

function Settings({ settings, disabled, save }: { settings: GuacamoleSettings; disabled: boolean; save: (changes: Partial<GuacamoleSettings>) => void }) {
  const [days, setDays] = useState<string>();
  const toggle = (key: 'fileTransfer' | 'clipboard' | 'sharing' | 'recording', name: string, about: ReactNode) => (
    <label className="switch">
      <input type="checkbox" role="switch" checked={settings[key]} disabled={disabled} onChange={(e) => save({ [key]: e.target.checked })} />
      <span>
        <b>{name}</b>
        <br />
        <span className="muted small">{about}</span>
      </span>
    </label>
  );
  return (
    <div className="settings">
      <h3>Settings</h3>
      {toggle('fileTransfer', 'File transfer', 'Copy files between a machine and your own computer.')}
      {toggle('clipboard', 'Clipboard', 'Copy and paste text between a machine and your own computer.')}
      {toggle('sharing', 'Sharing', 'Give a colleague a link to a session, to watch or to work together.')}
      {toggle('recording', 'Recording', `Record what happens on the screen. You must tell the people who use it. Recordings are deleted after ${settings.recordingDays} days.`)}
      {settings.recording ? (
        <form
          className="row wrap"
          onSubmit={(e) => {
            e.preventDefault();
            save({ recordingDays: Number(days ?? settings.recordingDays) });
          }}
        >
          <label>
            Keep recordings for
            <input type="number" min={1} max={3650} required value={days ?? settings.recordingDays} disabled={disabled} onChange={(e) => setDays(e.target.value)} />
            days
          </label>
          <button type="submit" disabled={disabled}>
            Save
          </button>
        </form>
      ) : null}
    </div>
  );
}
