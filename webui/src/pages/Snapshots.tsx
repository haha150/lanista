import { useMemo, useState } from 'react';
import type { Snapshot, SnapshotResult } from '../api/types';
import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

function summarize(r: unknown): string {
  const res = (r ?? {}) as SnapshotResult;
  const ok = res.success?.length ?? 0;
  const errs = res.errors ?? [];
  const lines = [`${ok} VM(s) succeeded`];
  for (const e of errs) lines.push(`${e.vmname ?? e.vmid}: ${e.error}`);
  return lines.join('\n');
}

export function SnapshotsPage() {
  const { client } = useSession();
  const list = useAsync(() => client.snapshots(), [client]);
  const action = useAction();
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [includeRAM, setIncludeRAM] = useState(true);
  const range = useAsync(() => client.getRange(), [client]);
  const [chosen, setChosen] = useState<number[]>([]);
  const vms = range.data?.VMs ?? [];
  const pick = (set: number[], id: number) => (set.includes(id) ? set.filter((x) => x !== id) : [...set, id]);

  // Group per-VM snapshot rows by snapshot name.
  const groups = useMemo(() => {
    const m = new Map<string, Snapshot[]>();
    for (const s of list.data?.snapshots ?? []) {
      if (s.name === 'current') continue; // Proxmox's "you are here" pseudo-snapshot
      const arr = m.get(s.name) ?? [];
      arr.push(s);
      m.set(s.name, arr);
    }
    return [...m.entries()];
  }, [list.data]);

  const run = async (fn: () => Promise<unknown>, confirmText?: string) => {
    if (confirmText && !window.confirm(confirmText)) return;
    await action.run(fn, summarize);
    list.reload();
  };

  return (
    <>
      <Card title="Create snapshot">
        <div className="row wrap">
          <input placeholder="name" value={name} onChange={(e) => setName(e.target.value)} />
          <input placeholder="description (optional)" value={description} onChange={(e) => setDescription(e.target.value)} />
          <label className="small">
            <input type="checkbox" checked={includeRAM} onChange={(e) => setIncludeRAM(e.target.checked)} /> include RAM
          </label>
          <button
            className="primary"
            disabled={action.busy || !name.trim()}
            onClick={() => run(() => client.createSnapshot({ name: name.trim(), description: description.trim() || undefined, includeRAM, vmids: chosen.length ? chosen : undefined }))}
          >
            Snapshot {chosen.length ? `${chosen.length} VM(s)` : 'all VMs'}
          </button>
        </div>
        {vms.length > 1 ? (
          <div className="row wrap small">
            <span className="muted">Only these VMs:</span>
            {vms.map((vm) => (
              <label key={vm.proxmoxID}>
                <input type="checkbox" checked={chosen.includes(vm.proxmoxID)} onChange={() => setChosen((c) => pick(c, vm.proxmoxID))} /> {vm.name}
              </label>
            ))}
          </div>
        ) : null}
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>

      <Card title="Snapshots" actions={<button className="link" onClick={list.reload}>refresh</button>}>
        <Loading show={list.loading && !list.data} />
        <ErrorBox error={list.error} />
        {(list.data?.errors ?? []).map((e, i) => (
          <div key={i} className="alert error small">
            {e.vmname ?? e.vmid}: {e.error}
          </div>
        ))}
        {list.data && groups.length === 0 ? <p className="muted">No snapshots.</p> : null}
        {groups.length > 0 ? (
          <table>
            <thead>
              <tr>
                <th>Name</th>
                <th>Description</th>
                <th>VMs</th>
                <th>Taken</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {groups.map(([snap, rows]) => (
                <SnapshotRow key={snap} snap={snap} rows={rows} busy={action.busy} run={run} />
              ))}
            </tbody>
          </table>
        ) : null}
      </Card>
    </>
  );
}

function SnapshotRow({ snap, rows, busy, run }: { snap: string; rows: Snapshot[]; busy: boolean; run: (fn: () => Promise<unknown>, confirmText?: string) => Promise<void> }) {
  const { client } = useSession();
  const [left, setLeft] = useState<number[]>([]); // VMs that are not used
  const used = rows.filter((r) => !left.includes(r.vmid));
  const vmids = used.map((r) => r.vmid);
  const which = used.length === 1 ? (used[0].vmname ?? '1 VM') : `${used.length} VMs`;
  const t = rows.find((r) => r.snaptime)?.snaptime;
  return (
    <tr>
      <td>
        {snap}
        {rows.some((r) => r.includesRAM) ? <span className="badge small">RAM</span> : null}
      </td>
      <td className="small">{rows[0].description ?? ''}</td>
      <td className="small">
        {rows.map((r) => (
          <div key={r.vmid}>
            <label>
              <input
                type="checkbox"
                checked={!left.includes(r.vmid)}
                onChange={() => setLeft((l) => (l.includes(r.vmid) ? l.filter((x) => x !== r.vmid) : [...l, r.vmid]))}
              />{' '}
              {r.vmname ?? r.vmid}
            </label>
          </div>
        ))}
      </td>
      <td className="small">{t ? new Date(t * 1000).toLocaleString() : ''}</td>
      <td>
        <button disabled={busy || !used.length} onClick={() => run(() => client.rollbackSnapshot(snap, vmids), `Revert ${which} to "${snap}"? Everything after it is lost.`)}>
          Revert
        </button>{' '}
        <button className="danger" disabled={busy || !used.length} onClick={() => run(() => client.removeSnapshot(snap, vmids), `Delete snapshot "${snap}" of ${which}?`)}>
          Remove
        </button>
      </td>
    </tr>
  );
}
