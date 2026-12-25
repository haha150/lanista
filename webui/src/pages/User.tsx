import { useState, type FormEvent } from 'react';
import { signInWithPassword } from '../api/client';
import { Card, ErrorBox, Notice, download } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

export function UserPage() {
  const { client, user, settings, logout, updateSettings } = useSession();
  const wg = useAction();
  const key = useAction();
  const [showKey, setShowKey] = useState(false);
  const [newKey, setNewKey] = useState<string>();

  const getWireguard = async () => {
    const conf = await wg.run(() => client.wireguardConfig(), () => 'WireGuard config downloaded');
    if (typeof conf === 'string' && conf) download('lanista.conf', conf);
  };

  const regenerate = async () => {
    if (!window.confirm('Create a new API key? The one you have now, for example in the command line client, stops working.')) return;
    const k = await key.run(() => client.regenerateApiKey(), () => 'New API key generated');
    if (typeof k === 'string' && k) {
      setNewKey(k);
      if (settings.apiKey) updateSettings({ apiKey: k });
    }
  };

  const masked = settings.apiKey.replace(/(?<=\.).+/, (m) => '•'.repeat(Math.min(m.length, 24)));

  return (
    <>
      <Card title="Who am I">
        <dl className="facts">
          <dt>User ID</dt>
          <dd>{user.userID}</dd>
          <dt>Name</dt>
          <dd>{user.name}</dd>
          <dt>Admin</dt>
          <dd>{user.isAdmin ? 'yes' : 'no'}</dd>
          <dt>Proxmox user</dt>
          <dd>{user.proxmoxUsername ?? ''}</dd>
          <dt>Server</dt>
          <dd>{settings.baseUrl || window.location.origin}</dd>
        </dl>
      </Card>

      <QuotaCard />

      <Card title="WireGuard">
        <p className="muted small">
          Client config for reaching your range networks. The <a href="#/connect">Connect page</a> has it as a QR code too.
        </p>
        <button disabled={wg.busy} onClick={getWireguard}>
          Download WireGuard config
        </button>
        <Notice message={wg.message} />
        <ErrorBox error={wg.error} />
      </Card>

      <PasswordCard />

      <Card title="API key">
        {settings.apiKey ? (
        <div className="row">
          <code className="key">{showKey ? settings.apiKey : masked}</code>
          <button className="link" onClick={() => setShowKey((s) => !s)}>
            {showKey ? 'hide' : 'show'}
          </button>
          <button className="link" onClick={() => void navigator.clipboard?.writeText(settings.apiKey)}>
            copy
          </button>
        </div>
        ) : (
          <p className="muted small">The command line client signs in with an API key. Lanista shows it only when you create it.</p>
        )}
        <div className="row">
          <button className="danger" disabled={key.busy} onClick={regenerate}>
            Create a new API key
          </button>
          <button onClick={logout}>Sign out</button>
        </div>
        {newKey ? (
          <p className="small">
            New key: <code className="key">{newKey}</code> (give it to the client with <code>lanista apikey</code>)
          </p>
        ) : null}
        <Notice message={key.message} />
        <ErrorBox error={key.error} />
      </Card>
    </>
  );
}

function PasswordCard() {
  const { client, user, settings, updateSettings } = useSession();
  const action = useAction();
  const [password, setPassword] = useState('');
  const [again, setAgain] = useState('');
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    await action.run(
      async () => {
        if (password !== again) throw new Error('The two passwords are not the same');
        await client.setPassword(user.userID, password);
        // the change ends every session, so start a new one
        if (settings.token) updateSettings({ token: await signInWithPassword(settings.baseUrl, user.userID, password) });
        setPassword('');
        setAgain('');
      },
      () => 'Password changed',
    );
  };
  return (
    <Card title="Password">
      <p className="muted small">For signing in here and to Proxmox. At least 8 characters.</p>
      <form className="row wrap" onSubmit={submit}>
        <input type="password" placeholder="New password" aria-label="New password" autoComplete="new-password" minLength={8} maxLength={71} value={password} onChange={(e) => setPassword(e.target.value)} required />
        <input type="password" placeholder="Again" aria-label="New password again" autoComplete="new-password" value={again} onChange={(e) => setAgain(e.target.value)} required />
        <button type="submit" disabled={action.busy}>
          Change password
        </button>
      </form>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}

function QuotaCard() {
  const { client } = useSession();
  const q = useAsync(() => client.quotas(), [client]);
  const d = q.data;
  const row = (what: string, used: number, limit: number) => (
    <tr key={what}>
      <td>{what}</td>
      <td>{used}</td>
      <td>{limit === 0 ? 'unlimited' : limit}</td>
      <td>{limit > 0 ? <progress max={limit} value={Math.min(used, limit)} /> : null}</td>
    </tr>
  );
  return (
    <Card title="Quota">
      <ErrorBox error={q.error} />
      {d ? (
        <table>
          <thead>
            <tr>
              <th>Resource</th>
              <th>Used</th>
              <th>Limit</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {row('RAM (GB)', d.usedRAM, d.limitRAM)}
            {row('CPU cores', d.usedCPU, d.limitCPU)}
            {row('VMs', d.usedVMs, d.limitVMs)}
            {row('Ranges', d.usedRanges, d.limitRanges)}
          </tbody>
        </table>
      ) : null}
    </Card>
  );
}
