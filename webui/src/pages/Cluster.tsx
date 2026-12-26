import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

/** The nodes of the Proxmox cluster and what is missing. Nothing on a single server. */
export function ClusterCard() {
  const { client } = useSession();
  const cluster = useAsync(() => client.cluster(), [client]);
  const check = useAsync(() => client.checkCluster(), [client]);
  const action = useAction();
  if ((cluster.data?.nodes.length ?? 0) < 2) return null;

  const setUp = async () => {
    const question =
      'Set up the networks of the cluster? If Lanista still uses the networks of a single server, all VMs lose their connection for about a minute, and Lanista restarts.';
    if (!window.confirm(question)) return;
    await action.run(() => client.setUpCluster());
    check.reload();
  };
  const reload = () => {
    cluster.reload();
    check.reload();
  };
  return (
    <Card title="Cluster" actions={<button className="link" onClick={reload}>refresh</button>}>
      <table>
        <thead>
          <tr>
            <th>Node</th>
            <th>State</th>
            <th>VMs</th>
            <th>CPU</th>
            <th>RAM</th>
          </tr>
        </thead>
        <tbody>
          {cluster.data?.nodes.map((n) => (
            <tr key={n.name}>
              <td>
                <b>{n.name}</b>
                {n.lanista ? <span className="badge small">Lanista</span> : null}
              </td>
              <td>
                <span className={`dot ${n.online ? 'on' : 'off'}`} /> {n.online ? 'online' : 'off'}
              </td>
              <td>{n.vms}</td>
              <td>{n.online ? `${n.cpuPercent}% of ${n.cpus}` : '–'}</td>
              <td>{n.online ? `${n.ramUsed} of ${n.ram} GB` : '–'}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Loading show={check.loading && !check.data} />
      <ErrorBox error={check.error} />
      <ul className="small">
        {check.data?.items.map((i) => (
          <li key={i.name}>
            {i.ok ? '✅' : '❌'} <b>{i.name}:</b> {i.message}
            {i.fix ? <div className="muted">{i.fix}</div> : null}
          </li>
        ))}
      </ul>
      <button disabled={action.busy} onClick={setUp}>
        Set up the networks
      </button>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
