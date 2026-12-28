import { useState } from 'react';
import type { Diagnostics } from '../api/types';
import { Card, ErrorBox } from '../components';
import { useSession } from '../context';
import { useAction } from '../hooks';

/** Is the server fast enough? Measured only when somebody asks, because it keeps the disk busy. */
export function DiagnosticsCard() {
  const { client } = useSession();
  const action = useAction();
  const [d, setD] = useState<Diagnostics>();
  // Below this, deploys with several VMs get slow
  const slow = d && d.pveperf.fsyncs_per_second < 200;
  return (
    <Card title="Speed of the server">
      <p className="muted small">Measures the disk that Proxmox is on. Use it when deploys are slow. It takes about ten seconds.</p>
      <button disabled={action.busy} onClick={() => void action.run(async () => setD(await client.diagnostics()), () => undefined)}>
        {action.busy ? 'Measuring…' : 'Measure'}
      </button>
      <ErrorBox error={action.error} />
      {d ? (
        <dl className="facts">
          <dt>Processor</dt>
          <dd>
            {d.cpu.model}, {d.cpu.cores} threads
          </dd>
          <dt>Disk reads</dt>
          <dd>{d.pveperf.buffered_reads}</dd>
          <dt>Disk writes</dt>
          <dd>
            {Math.round(d.pveperf.fsyncs_per_second)} safe writes per second{slow ? ': this is slow. VMs work better on an SSD.' : ''}
          </dd>
          <dt>Seek time</dt>
          <dd>{d.pveperf.average_seek_time}</dd>
          <dt>Internet names (DNS)</dt>
          <dd>{d.pveperf.dns_ext}</dd>
        </dl>
      ) : null}
    </Card>
  );
}
