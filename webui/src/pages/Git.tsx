import { useCallback, useEffect, useState } from 'react';
import type { GitStatus, ResultMessage } from '../api/types';
import { Card, ErrorBox, fmtDate, Loading, LogViewer, Notice } from '../components';
import { useSession } from '../context';
import { openInTab } from '../guacamole';
import { useAction, useAsync, useInterval } from '../hooks';

/** #/git?to=/a/b: the Git server sends people here who have no session yet, and this sends them back. */
export function GitPage() {
  const { client } = useSession();
  const [error, setError] = useState<unknown>();
  const go = useCallback(async () => {
    setError(undefined);
    try {
      const to = new URLSearchParams(window.location.hash.split('?')[1]).get('to') ?? '/';
      window.location.replace(await client.openGit(to));
    } catch (e) {
      setError(e);
    }
  }, [client]);
  useEffect(() => void go(), [go]);
  if (!error) return <p className="muted">Opening the Git server…</p>;
  return (
    <Card title="The Git server did not open">
      <ErrorBox error={error} />
      <button className="primary" onClick={() => void go()}>
        Try again
      </button>
    </Card>
  );
}

const STATES: Record<GitStatus['state'], { label: string; tone: string }> = {
  absent: { label: 'not installed', tone: '' },
  deploying: { label: 'deploying', tone: 'warn' },
  running: { label: 'running', tone: 'ok' },
  unreachable: { label: 'does not answer', tone: 'state-error' },
  failed: { label: 'deploy failed', tone: 'state-error' },
};

/** For everybody: a way in, when there is a Git server. */
export function GitLink() {
  const { client } = useSession();
  const status = useAsync(() => client.git(), [client]);
  const action = useAction();
  if (status.data?.state !== 'running') return null;
  return (
    <Card title="Git server" actions={<button onClick={() => void action.run(() => openInTab(() => client.openGit()))}>Open Git</button>}>
      <p className="muted small">
        Repositories for you and your groups. Your account there is <b>{status.data.account || 'made within a minute'}</b>. To use <code>git</code> on your computer, run{' '}
        <code>lanista git login</code> once.
      </p>
      <ErrorBox error={action.error} />
    </Card>
  );
}

type Act = (fn: () => Promise<unknown>, message?: (r: unknown) => string, question?: string) => Promise<void>;

/** What an admin can do with the Git server. */
export function GitActions({ status: s, busy, act }: { status: GitStatus; busy: boolean; act: Act }) {
  const { client } = useSession();
  const deploying = s.state === 'deploying';
  const isNew = s.state === 'absent' || s.state === 'failed';
  const away = 'It does not answer for some minutes. The repositories stay';
  return (
    <>
      {s.newVersion && !deploying ? (
        <button
          className="primary"
          disabled={busy}
          onClick={() =>
            act(
              () => client.updateGit(),
              (r) => (r as ResultMessage).result ?? '',
              `Update the Git server to GitLab ${s.newVersion}? ${away}, but Lanista has no backup of them, and GitLab cannot go back to an older version.`,
            )
          }
        >
          Update to {s.newVersion}
        </button>
      ) : null}
      <button
        className={isNew && !s.newVersion ? 'primary' : ''}
        disabled={busy || deploying}
        title={isNew ? undefined : 'Repair the Git server, or bring it to the version of this Lanista'}
        onClick={() => act(() => client.deployGit(window.location.origin), undefined, isNew ? undefined : `Deploy the Git server again? ${away}.`)}
      >
        {deploying ? 'Deploying…' : isNew ? 'Deploy' : 'Deploy again'}
      </button>
      {s.state !== 'absent' ? (
        <button
          className="danger"
          disabled={busy || deploying}
          onClick={() => act(() => client.removeGit(), undefined, 'Remove the Git server? This deletes ALL repositories, issues and packages of everybody. Lanista has no backup of them.')}
        >
          Remove
        </button>
      ) : null}
    </>
  );
}

/** For admins: the server's Git server. */
export function GitCard() {
  const { client } = useSession();
  const status = useAsync(() => client.git(), [client]);
  const action = useAction();
  const s = status.data;
  const deploying = s?.state === 'deploying';
  useInterval(status.reload, deploying ? 3000 : 15000);
  const fetchLog = useCallback((cursor: number) => client.gitLog(cursor), [client]);

  const act: Act = async (fn, message, question) => {
    if (question && !window.confirm(question)) return;
    await action.run(fn, message);
    status.reload();
  };
  const log = s ? <LogViewer key={s.state} fetchChunk={fetchLog} follow={deploying} /> : null;

  return (
    <Card
      title={<>Git server {s ? <span className={`badge ${STATES[s.state].tone}`}>{STATES[s.state].label}</span> : null}</>}
      actions={s ? <GitActions status={s} busy={action.busy} act={act} /> : null}
    >
      <p className="muted small">
        Optional. Repositories, merge requests, issues, wikis and packages with GitLab. It runs in a VM of its own with 8 GB of RAM and 4 cores. The first deploy takes about 5 to 10
        minutes. People get in with their Lanista account, and every group has a place to share.
      </p>
      <Loading show={status.loading && !s} />
      <ErrorBox error={status.error ?? s?.error} />
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
      {s && s.state !== 'absent' ? (
        <>
          <div className="row wrap">
            <span>
              {s.url}, GitLab {s.version}, {s.accounts} accounts, {s.groups} groups. Last sync: {fmtDate(s.lastSync) || 'never'}
            </span>
            <button disabled={action.busy || s.state !== 'running'} onClick={() => act(() => openInTab(() => client.openGit()))}>
              Open Git
            </button>
            <button
              disabled={action.busy || deploying}
              title="Bring accounts and groups up to date"
              onClick={() => act(() => client.syncGit(), (r) => `Synced ${(r as GitStatus).accounts} accounts`)}
            >
              Sync now
            </button>
          </div>
          {s.newVersion && !deploying ? <p className="muted small">GitLab {s.newVersion} is available. New patches often close security holes.</p> : null}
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
    </Card>
  );
}
