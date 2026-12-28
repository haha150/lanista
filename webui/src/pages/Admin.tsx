import { useState, type FormEvent } from 'react';
import type { AddUserRequest } from '../api/types';
import { Card, ErrorBox, fmtDate, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';
import { LimitsTable, type LimitRow } from '../limits';
import { ActivityCard, AlertsCard } from './Alerts';
import { BackupsCard } from './Backups';
import { ClusterCard } from './Cluster';
import { DiagnosticsCard } from './Diagnostics';
import { GitCard } from './Git';
import { GuacamoleCard } from './Guacamole';
import { InvitesCard, SignupsCard } from './Invites';

const EMPTY: AddUserRequest = { userID: '', name: '', email: '', password: '', isAdmin: false };

export function AdminPage() {
  const { client, user } = useSession();
  const users = useAsync(() => client.listAllUsers(), [client]);
  const action = useAction();
  const [form, setForm] = useState<AddUserRequest>(EMPTY);
  const [createdKey, setCreatedKey] = useState<string>();

  if (!user.isAdmin) return <div className="alert muted">Admin only.</div>;

  const add = async (e: FormEvent) => {
    e.preventDefault();
    setCreatedKey(undefined);
    const req: AddUserRequest = { ...form, userID: form.userID.trim(), name: form.name.trim(), email: form.email.trim() };
    const r = await action.run(() => client.addUser(req), () => `User ${req.userID} created`);
    if (r) {
      const k = (r as { apiKey?: string }).apiKey;
      if (k) setCreatedKey(k);
      setForm(EMPTY);
      users.reload();
    }
  };

  const remove = async (userID: string) => {
    if (!window.confirm(`Delete user ${userID}? Their range must already be removed.`)) return;
    await action.run(() => client.deleteUser(userID));
    users.reload();
  };

  const setAdmin = async (userID: string, isAdmin: boolean) => {
    const question = isAdmin
      ? `Make ${userID} an admin? They can then manage all users, ranges and templates.`
      : `Take the admin rights away from ${userID}? Their own ranges stay.`;
    if (!window.confirm(question)) return;
    await action.run(() => client.setAdmin(userID, isAdmin), () => (isAdmin ? `${userID} is now an admin` : `${userID} is no longer an admin`));
    users.reload();
  };

  const set = (k: keyof AddUserRequest) => (e: React.ChangeEvent<HTMLInputElement>) =>
    setForm((f) => ({ ...f, [k]: e.target.type === 'checkbox' ? e.target.checked : e.target.value }));

  return (
    <>
      <SignupsCard onCreated={users.reload} />
      <Card title="Add user">
        <form className="row wrap" onSubmit={add}>
          <input placeholder="userID (e.g. JD)" value={form.userID} onChange={set('userID')} required pattern="[A-Za-z0-9]{1,20}" title="Letters and digits, max 20" />
          <input placeholder="Full name" value={form.name} onChange={set('name')} required />
          <input placeholder="email" type="email" value={form.email} onChange={set('email')} required />
          <input placeholder="password (optional, min 8)" type="password" value={form.password} onChange={set('password')} autoComplete="new-password" />
          <label className="small">
            <input type="checkbox" checked={form.isAdmin} onChange={set('isAdmin')} /> admin
          </label>
          <button className="primary" type="submit" disabled={action.busy}>
            Add user
          </button>
        </form>
        {createdKey ? (
          <p className="small">
            API key for the new user (shown once): <code className="key">{createdKey}</code>
          </p>
        ) : null}
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>

      <Card title="Users" actions={<button className="link" onClick={users.reload}>refresh</button>}>
        <Loading show={users.loading && !users.data} />
        <ErrorBox error={users.error} />
        {users.data ? (
          <table>
            <thead>
              <tr>
                <th>User ID</th>
                <th>Name</th>
                <th>Admin</th>
                <th>Proxmox user</th>
                <th>Created</th>
                <th>Last active</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {users.data.map((u) => (
                <tr key={u.userID}>
                  <td>{u.userID}</td>
                  <td>{u.name}</td>
                  <td>{u.isAdmin ? 'yes' : ''}</td>
                  <td className="small">{u.proxmoxUsername ?? ''}</td>
                  <td className="small">{fmtDate(u.dateCreated)}</td>
                  <td className="small">{fmtDate(u.dateLastActive)}</td>
                  <td>
                    {u.userID !== user.userID ? (
                      <span className="row">
                        <button disabled={action.busy} onClick={() => setAdmin(u.userID, !u.isAdmin)}>
                          {u.isAdmin ? 'Remove admin' : 'Make admin'}
                        </button>
                        <button className="danger" disabled={action.busy} onClick={() => remove(u.userID)}>
                          Remove
                        </button>
                      </span>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : null}
      </Card>
      <InvitesCard />
      <UserLimits />
      <AlertsCard />
      <ActivityCard />
      <BackupsCard />
      <ClusterCard />
      <DiagnosticsCard />
      <GuacamoleCard />
      <GitCard />
    </>
  );
}

function UserLimits() {
  const { client } = useSession();
  const rows = useAsync<LimitRow[]>(async () => {
    const source: Record<string, string> = { G: 'group', S: 'server' };
    return (await client.allUserQuotas()).map((u) => {
      const own = (limit: number, from: string) => (from === 'U' ? limit : 0);
      const otherwise = (limit: number, from: string) => (source[from] ? `${limit} (${source[from]})` : 'no limit');
      return {
        name: u.userID,
        own: { ram: own(u.limitRAM, u.sourceRAM), cpu: own(u.limitCPU, u.sourceCPU), vms: own(u.limitVMs, u.sourceVMs), ranges: own(u.limitRanges, u.sourceRanges) },
        otherwise: {
          ram: otherwise(u.limitRAM, u.sourceRAM), cpu: otherwise(u.limitCPU, u.sourceCPU), vms: otherwise(u.limitVMs, u.sourceVMs), ranges: otherwise(u.limitRanges, u.sourceRanges),
        },
        used: { ram: u.usedRAM, cpu: u.usedCPU, vms: u.usedVMs, ranges: u.usedRanges },
      };
    });
  }, [client]);
  return (
    <Card title="Limits" actions={<button className="link" onClick={rows.reload}>refresh</button>}>
      <p className="muted small">
        How much a user may use in all their ranges together. An empty field uses the limit of the user's <a href="#/groups">group</a>, then the server's default. A deploy
        above the limit is refused; machines that exist keep running.
      </p>
      <LimitsTable who="User" rows={rows} save={(name, l) => client.setUserLimits(name, l)} />
    </Card>
  );
}
