import { ErrorBox, Loading } from '../components';
import { useSession } from '../context';
import { useAsync, useInterval } from '../hooks';
import { useScreen } from './Console';

/** The live screens of every running machine of the range. */
export function ScreensPage() {
  const { client } = useSession();
  const range = useAsync(() => client.getRange(), [client]);
  useInterval(range.reload, 30000);
  const vms = [...(range.data?.VMs ?? [])].sort((a, b) => a.name.localeCompare(b.name));
  const on = vms.filter((v) => v.poweredOn);
  return (
    <>
      <Loading show={range.loading && !range.data} />
      <ErrorBox error={range.error} />
      {range.data && !on.length ? (
        <p className="muted">
          No machine is running. <a href="#/range">Go to the range</a>
        </p>
      ) : null}
      <div className="screens">
        {on.map((v) => (
          <Screen key={v.proxmoxID} vmid={v.proxmoxID} name={v.name} />
        ))}
      </div>
      {on.length && on.length < vms.length ? <p className="muted small">{vms.length - on.length} more powered off.</p> : null}
    </>
  );
}

function Screen({ vmid, name }: { vmid: number; name: string }) {
  const { screen, status, error, reconnect } = useScreen(vmid, true);
  return (
    <figure className="screen">
      <a href={`#/console/${vmid}`} aria-label={`Open the console of ${name}`}>
        <div ref={screen} className="screen-view" />
      </a>
      <figcaption>
        <span>{name}</span>
        {status === 'Connected' ? null : <span className="muted small">{status}</span>}
        {status === 'Connected' || status === 'Connecting…' ? null : (
          <button className="link" onClick={reconnect}>
            reconnect
          </button>
        )}
      </figcaption>
      <ErrorBox error={error} />
    </figure>
  );
}
