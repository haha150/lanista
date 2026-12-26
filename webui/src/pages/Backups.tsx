import { Card, ErrorBox, fmtDate, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

/** The daily backups of Lanista itself. */
export function BackupsCard() {
  const { client } = useSession();
  const backups = useAsync(() => client.backups(), [client]);
  const action = useAction();
  const b = backups.data;

  const make = async () => {
    await action.run(() => client.makeBackup());
    backups.reload();
  };
  return (
    <Card title="Backups">
      <Loading show={backups.loading && !b} />
      <ErrorBox error={backups.error} />
      {b && !b.daily ? (
        <p>
          There are no daily backups of Lanista. Turn them on, on the server: <code>sudo lanista-server --backup-daily FOLDER</code>
        </p>
      ) : null}
      {b?.daily ? (
        <>
          <p>
            Every day, in <code>{b.directory}</code>. The newest {b.keep} stay.
          </p>
          {b.lastTime ? (
            <p>
              Last: {fmtDate(b.lastTime)}, {(b.lastSize / 1e6).toFixed(1)} MB
            </p>
          ) : null}
          {b.sameDisk ? <p>⚠️ They are on the same disk as Lanista, and get lost with it.</p> : null}
          <button disabled={action.busy} onClick={make}>
            {action.busy ? 'Making a backup…' : 'Make one now'}
          </button>
        </>
      ) : null}
      <p className="small muted">Users, ranges, settings, roles, templates and keys. Not the VMs: Proxmox can back those up.</p>
      <Notice message={action.message} />
      <ErrorBox error={action.error || (b?.error ?? '')} />
    </Card>
  );
}

/** Tells an admin on every page that the backups do not work. */
export function BackupBar() {
  const { client } = useSession();
  const { data } = useAsync(() => client.backups(), [client]);
  if (!data?.error && !data?.late) return null;
  return (
    <div className="alert">
      <b>The daily backup of Lanista does not work:</b> {data.error || 'there was none for more than two days.'} <a href="#/admin">Details</a>
    </div>
  );
}
