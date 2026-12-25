import { useState, type FormEvent } from 'react';
import type { AnsibleItem } from '../api/types';
import { Card, ErrorBox, Loading, Notice, PickButton } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';
import { folderOf, makeTar } from '../tar';

const KINDS = ['role', 'collection'] as const;

export function RolesPage() {
  const { client, user } = useSession();
  const items = useAsync(() => client.ansibleItems(), [client]);
  const action = useAction();
  const [filter, setFilter] = useState('');
  const run = async (fn: () => Promise<unknown>, ok?: string) => {
    await action.run(fn, ok ? () => ok : undefined);
    items.reload();
  };

  const shown = (items.data ?? []).filter((i) => i.name.toLowerCase().includes(filter.toLowerCase()));
  const table = (type: AnsibleItem['type'], core: boolean) => {
    const list = shown.filter((i) => i.type === type && !!i.core === core);
    if (list.length === 0) return <p className="muted">{filter ? 'Nothing matches the filter.' : `No ${type}s yet.`}</p>;
    return (
      <table>
        <thead>
          <tr>
            <th>Name</th>
            <th>Version</th>
            <th>For</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {list.map((i) => (
            <tr key={`${i.name}:${i.global}`}>
              <td>{i.name}</td>
              <td className="small">{!i.version || i.version === 'null' || i.version.startsWith('(') ? '–' : i.version}</td>
              <td>
                <span className={`badge ${i.global ? 'ok' : ''}`}>{i.global ? 'everyone' : 'you'}</span>
              </td>
              <td>
                <div className="row">
                  {type === 'role' && user.isAdmin && !core ? (
                    <button disabled={action.busy} onClick={() => run(() => client.moveRole(i.name, !i.global), i.global ? `${i.name} is now only yours` : `${i.name} is now for everyone`)}>
                      {i.global ? 'Only for me' : 'For everyone'}
                    </button>
                  ) : null}
                  {!core && (!i.global || user.isAdmin) ? (
                    <button
                      className="danger"
                      disabled={action.busy}
                      onClick={() => {
                        const who = i.global ? ' for everyone' : '';
                        if (window.confirm(`Remove ${i.name}${who}? Machines that have it keep it, but ranges that use it can't be deployed until you add it again.`))
                          run(() => client.changeAnsibleItem(type, 'remove', i.name, { global: i.global }));
                      }}
                    >
                      Remove
                    </button>
                  ) : null}
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    );
  };

  return (
    <>
      <AddCard busy={action.busy} run={run} />
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
      <Card
        title="Roles"
        actions={
          <button className="link" onClick={items.reload}>
            refresh
          </button>
        }
      >
        <Loading show={items.loading && !items.data} />
        <ErrorBox error={items.error} />
        <input aria-label="Filter" style={{ marginBottom: 12 }} placeholder="filter" value={filter} onChange={(e) => setFilter(e.target.value)} />
        {items.data ? table('role', false) : null}
      </Card>
      <Card title="Collections">
        <p className="muted small">Packs of roles and modules. A role from one has a name like namespace.collection.role.</p>
        {items.data ? table('collection', false) : null}
        <details>
          <summary className="muted">Used by Lanista itself</summary>
          {items.data ? table('role', true) : null}
          {items.data ? table('collection', true) : null}
        </details>
      </Card>
    </>
  );
}

function AddCard({ busy, run }: { busy: boolean; run: (fn: () => Promise<unknown>) => Promise<void> }) {
  const { client, user } = useSession();
  const [type, setType] = useState<AnsibleItem['type']>('role');
  const [name, setName] = useState('');
  const [version, setVersion] = useState('');
  const [global, setGlobal] = useState(false);
  const [force, setForce] = useState(false);

  const add = (e: FormEvent) => {
    e.preventDefault();
    run(() => client.changeAnsibleItem(type, 'install', name.trim(), { version: version.trim(), global, force }));
  };
  return (
    <Card title="Add">
      <form onSubmit={add}>
        <div className="row wrap">
          <div className="segmented" role="group" aria-label="Kind" style={{ flex: 'none', gridTemplateColumns: 'repeat(2, 6.5em)' }}>
            {KINDS.map((k) => (
              <button key={k} type="button" aria-pressed={k === type} onClick={() => setType(k)}>
                {k === 'role' ? 'Role' : 'Collection'}
              </button>
            ))}
          </div>
          <input
            aria-label="Name or URL"
            style={{ flex: 1, minWidth: '14em' }}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={type === 'role' ? 'geerlingguy.docker or a Git URL' : 'community.docker or a Git URL'}
            required
          />
          <input aria-label="Version" style={{ width: '9em' }} value={version} onChange={(e) => setVersion(e.target.value)} placeholder="newest version" />
          <button className="primary" type="submit" disabled={busy || !name.trim()}>
            {busy ? 'Working…' : 'Add'}
          </button>
        </div>
        <div className="row wrap small">
          {user.isAdmin ? (
            <label>
              <input type="checkbox" checked={global} onChange={(e) => setGlobal(e.target.checked)} /> for everyone
            </label>
          ) : null}
          <label>
            <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> replace it if it is there already
          </label>
          <span className="spacer" />
          {type === 'role' ? (
            <>
              <PickButton
                folder
                label="Add a folder"
                disabled={busy}
                title="A role you have on this computer. The folder's name becomes the role's name."
                onPick={(files) =>
                  void run(async () => {
                    const folder = folderOf(files);
                    if (!folder.files.some((f) => /^[^/]+\/meta\/main\.ya?ml$/.test(f.path))) throw new Error(`${folder.name} has no meta/main.yml, so it is not a role.`);
                    return client.uploadRole(new File([makeTar(folder.files)], `${folder.name}.tar`), { global, force });
                  })
                }
              />
              <PickButton label="Upload a .tar.gz" accept=".tar.gz,.tgz,.tar" disabled={busy} title="Its file name becomes the role's name." onPick={([f]) => void run(() => client.uploadRole(f, { global, force }))} />
            </>
          ) : null}
        </div>
      </form>
      <p className="muted small">
        Find roles on{' '}
        <a href="https://galaxy.ansible.com/ui/standalone/roles/" target="_blank" rel="noreferrer">
          Ansible Galaxy
        </a>
        . They run with full rights on your machines, so add only what you trust. Then choose them for a machine in the <a href="#/builder">Builder</a>.
      </p>
    </Card>
  );
}
