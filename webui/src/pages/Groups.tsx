import { useState, type FormEvent } from 'react';
import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';
import { LimitsTable, type LimitRow } from '../limits';

const ids = (s: string) => s.split(/[\s,]+/).filter(Boolean);

export function GroupsPage() {
  const { client, user } = useSession();
  const groups = useAsync(() => client.groups(), [client]);
  const action = useAction();
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [open, setOpen] = useState<string>();

  const run = async (fn: () => Promise<unknown>) => {
    await action.run(fn);
    groups.reload();
  };
  const create = (e: FormEvent) => {
    e.preventDefault();
    void run(() => client.createGroup(name.trim(), description.trim())).then(() => setName(''));
  };

  return (
    <>
      <Card title="Groups">
        <Loading show={groups.loading && !groups.data} />
        <ErrorBox error={groups.error} />
        {groups.data ? (
          <table>
            <thead>
              <tr>
                <th>Name</th>
                <th>Description</th>
                <th>Members</th>
                <th>Managers</th>
                <th>Ranges</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {groups.data.map((g) => (
                <tr key={g.name}>
                  <td>{g.name}</td>
                  <td>{g.description}</td>
                  <td>{g.numMembers}</td>
                  <td>{g.numManagers}</td>
                  <td>{g.numRanges}</td>
                  <td>
                    <button onClick={() => setOpen(open === g.name ? undefined : g.name)}>{open === g.name ? 'Close' : 'Manage'}</button>{' '}
                    <button
                      className="danger"
                      disabled={action.busy}
                      onClick={() => window.confirm(`Delete group ${g.name}?`) && run(() => client.deleteGroup(g.name))}
                    >
                      Delete
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : null}
        <form className="row wrap" onSubmit={create}>
          <input placeholder="New group name" value={name} onChange={(e) => setName(e.target.value)} required />
          <input placeholder="Description" value={description} onChange={(e) => setDescription(e.target.value)} />
          <button className="primary" type="submit" disabled={action.busy}>
            Create group
          </button>
        </form>
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>
      {open ? <GroupDetail key={open} name={open} onChange={groups.reload} /> : null}
      {user.isAdmin ? <GroupLimits key={(groups.data ?? []).map((g) => g.name).join()} /> : null}
    </>
  );
}

function GroupLimits() {
  const { client } = useSession();
  const none = { ram: 'none', cpu: 'none', vms: 'none', ranges: 'none' };
  const rows = useAsync<LimitRow[]>(
    async () =>
      (await client.groupQuotas()).map((g) => ({
        name: g.name,
        own: { ram: g.defaultQuotaRAM, cpu: g.defaultQuotaCPU, vms: g.defaultQuotaVMs, ranges: g.defaultQuotaRanges },
        otherwise: none,
      })),
    [client],
  );
  return (
    <Card title="Limits">
      <p className="muted small">What each member may use, unless the member has a limit of their own on the Admin page.</p>
      <LimitsTable who="Group" rows={rows} save={(name, l) => client.setGroupLimits(name, l)} />
    </Card>
  );
}

function GroupDetail({ name, onChange }: { name: string; onChange: () => void }) {
  const { client } = useSession();
  const members = useAsync(() => client.groupMembers(name), [client, name]);
  const action = useAction();
  const [users, setUsers] = useState('');
  const [ranges, setRanges] = useState('');
  const run = async (fn: () => Promise<unknown>) => {
    await action.run(fn);
    members.reload();
    onChange();
  };
  return (
    <Card title={`Group ${name}`}>
      <ErrorBox error={members.error} />
      <ul>
        {(members.data ?? []).map((m) => (
          <li key={m.userID}>
            {m.name} ({m.userID}) <span className="badge">{m.role}</span>{' '}
            <button className="link" disabled={action.busy} onClick={() => m.userID && run(() => client.removeGroupUsers(name, [m.userID!]))}>
              remove
            </button>
          </li>
        ))}
      </ul>
      <div className="row wrap">
        <input placeholder="User IDs to add" value={users} onChange={(e) => setUsers(e.target.value)} />
        <button disabled={action.busy || !ids(users).length} onClick={() => run(() => client.addGroupUsers(name, ids(users)))}>
          Add users
        </button>
        <input placeholder="Range IDs to share" value={ranges} onChange={(e) => setRanges(e.target.value)} />
        <button disabled={action.busy || !ids(ranges).length} onClick={() => run(() => client.addGroupRanges(name, ids(ranges)))}>
          Share ranges
        </button>
      </div>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
