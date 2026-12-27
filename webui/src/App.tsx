import type React from 'react';
import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';
import { LanistaClient, signInWithPassword, type ClientSettings } from './api/client';
import { clearSettings, loadSettings, saveSettings } from './api/settings';
import type { AccessibleRange, Range, User } from './api/types';
import { ErrorBox } from './components';
import { RANGES_CHANGED, SessionContext, useSession, type Session } from './context';
import { useAsync } from './hooks';
import { Icon, Logo, type IconName } from './icons';
import { THEMES, useTheme, type Theme } from './theme';
import { AlertsBar } from './pages/Alerts';
import { AdminPage } from './pages/Admin';
import { AntiSandboxPage } from './pages/AntiSandbox';
import { BlueprintsPage } from './pages/Blueprints';
import { BuilderPage } from './pages/Builder';
import { ConfigPage } from './pages/Config';
import { ConnectPage } from './pages/Connect';
import { ConsolePage } from './pages/Console';
import { ExercisesPage } from './pages/Exercises';
import { GoldenPage } from './pages/Golden';
import { GroupsPage } from './pages/Groups';
import { GitPage } from './pages/Git';
import { GuacamolePage } from './pages/Guacamole';
import { NetworkPage } from './pages/Network';
import { RangePage } from './pages/Range';
import { RangesPage } from './pages/Ranges';
import { RolesPage } from './pages/Roles';
import { RemotePage } from './pages/Remote';
import { ScreensPage } from './pages/Screens';
import { SignUpPage } from './pages/SignUp';
import { SnapshotsPage } from './pages/Snapshots';
import { TailnetsPage } from './pages/Tailnets';
import { TemplatesPage } from './pages/Templates';
import { UserPage } from './pages/User';

const SOURCE_URL = 'https://github.com/haha150/lanista';

interface PageDef {
  id: IconName;
  label: string;
  about: string;
  admin?: boolean;
  render: () => React.JSX.Element;
}

const GROUPS: { label: string; pages: PageDef[] }[] = [
  {
    label: 'This range',
    pages: [
      { id: 'range', label: 'Range', about: 'Deploy your range, control its machines, and follow the logs.', render: () => <RangePage /> },
      { id: 'connect', label: 'Connect', about: 'Reach your machines from your own computer.', render: () => <ConnectPage /> },
      { id: 'screens', label: 'Screens', about: 'Every running machine at a glance. Click one to use it.', render: () => <ScreensPage /> },
      { id: 'builder', label: 'Builder', about: 'Put a range together with drag and drop.', render: () => <BuilderPage /> },
      { id: 'config', label: 'Config', about: 'The range as text, with every setting.', render: () => <ConfigPage /> },
      { id: 'network', label: 'Network', about: 'How the machines are connected, and links to other ranges.', render: () => <NetworkPage /> },
      { id: 'snapshots', label: 'Snapshots', about: 'Save the state of your machines, and go back to it.', render: () => <SnapshotsPage /> },
      { id: 'antisandbox', label: 'Anti-sandbox', about: 'Make Windows machines look like real PCs, for malware analysis.', render: () => <AntiSandboxPage /> },
    ],
  },
  {
    label: 'Library',
    pages: [
      { id: 'templates', label: 'Templates', about: 'The systems your machines are made from.', render: () => <TemplatesPage /> },
      { id: 'blueprints', label: 'Blueprints', about: 'Ready-made ranges, from you, your team or a source.', render: () => <BlueprintsPage /> },
      { id: 'roles', label: 'Roles', about: 'Ansible roles that set up software on your machines.', render: () => <RolesPage /> },
      { id: 'golden', label: 'Golden', about: 'Finished ranges to copy in minutes.', render: () => <GoldenPage /> },
      { id: 'exercises', label: 'Exercises', about: 'Objectives, hints and a scoreboard.', render: () => <ExercisesPage /> },
    ],
  },
  {
    label: 'Server',
    pages: [
      { id: 'ranges', label: 'Ranges', about: 'Every range you can use, and who has access.', render: () => <RangesPage /> },
      { id: 'tailnets', label: 'Tailnets', about: 'Private networks that join devices and ranges.', render: () => <TailnetsPage /> },
      { id: 'groups', label: 'Groups', about: 'Share ranges and blueprints with several people at once.', admin: true, render: () => <GroupsPage /> },
      { id: 'admin', label: 'Admin', about: 'The people who can use this server, and the optional Guacamole and Git server.', admin: true, render: () => <AdminPage /> },
    ],
  },
];
/** Not in the menu, like the next one: the Git server sends people here who have no session yet. */
const GIT_PAGE: PageDef = { id: 'connect', label: 'Git server', about: 'Repositories for you and your groups.', render: () => <GitPage /> };
/** Guacamole sends people here who have no session yet. */
const GUACAMOLE_PAGE: PageDef = { id: 'connect', label: 'Guacamole', about: 'Remote desktops and terminals in the browser.', render: () => <GuacamolePage /> };
const USER_PAGE: PageDef = { id: 'user', label: 'User', about: 'Your limits, WireGuard file, password and API key.', render: () => <UserPage /> };

function useHashRoute(start: string): string {
  const read = () => window.location.hash.replace(/^#\/?/, '') || start;
  const [route, setRoute] = useState(read);
  useEffect(() => {
    const on = () => setRoute(read());
    window.addEventListener('hashchange', on);
    return () => window.removeEventListener('hashchange', on);
  }, []);
  return route;
}

export function App() {
  const [settings, setSettings] = useState<ClientSettings | null>(() => loadSettings());
  const [user, setUser] = useState<User | null>(null);
  const [loginError, setLoginError] = useState<unknown>();
  const [newUser, setNewUser] = useState('');
  const invite = /^signup\/([^/?]+)$/.exec(useHashRoute(''))?.[1];

  const client = useMemo(() => (settings ? new LanistaClient(settings) : null), [settings]);

  // Validate stored credentials on load.
  useEffect(() => {
    if (!client || user) return;
    client
      .whoami()
      .then(setUser)
      .catch((e) => {
        setLoginError(e);
        setSettings(null);
      });
  }, [client, user]);

  const login = async (s: ClientSettings) => {
    setLoginError(undefined);
    try {
      const u = await new LanistaClient(s).whoami();
      saveSettings(s);
      setSettings(s);
      setUser(u);
    } catch (e) {
      setLoginError(e);
    }
  };

  const logout = useCallback(() => {
    clearSettings();
    setSettings(null);
    setUser(null);
  }, []);

  const updateSettings = useCallback(
    (patch: Partial<ClientSettings>) => {
      if (!settings) return;
      const next = { ...settings, ...patch };
      saveSettings(next);
      setSettings(next);
    },
    [settings],
  );

  if (invite) {
    const ready = async (userID: string, password: string) => {
      setNewUser(userID);
      logout();
      if (password) {
        try {
          await login({ baseUrl: '', apiKey: '', token: await signInWithPassword('', userID, password) });
        } catch (e) {
          setLoginError(e);
        }
      }
      window.location.hash = '#/';
    };
    return <SignUpPage key={invite} invite={invite} signedInAs={user?.userID} onReady={ready} />;
  }

  if (!settings || !client || !user) {
    if (settings && !user && !loginError) return <p className="center muted">Connecting…</p>;
    return <Login onLogin={login} error={loginError} initial={settings ?? loadSettings()} userID={newUser} />;
  }

  const session: Session = { client, settings, user, updateSettings, logout };
  return (
    <SessionContext.Provider value={session}>
      <Shell />
    </SessionContext.Provider>
  );
}

function Login({
  onLogin,
  error,
  initial,
  userID: known,
}: {
  onLogin: (s: ClientSettings) => Promise<void>;
  error: unknown;
  initial: ClientSettings | null;
  /** Somebody who has just made an account. */
  userID: string;
}) {
  const [baseUrl, setBaseUrl] = useState(initial?.baseUrl ?? '');
  const [withKey, setWithKey] = useState(false);
  const [userID, setUserID] = useState(known);
  const [secret, setSecret] = useState('');
  const [busy, setBusy] = useState(false);
  const [passwordError, setPasswordError] = useState<unknown>();
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setPasswordError(undefined);
    const base = { baseUrl: baseUrl.trim(), rangeID: initial?.rangeID };
    try {
      if (withKey) await onLogin({ ...base, apiKey: secret.trim() });
      else await onLogin({ ...base, apiKey: '', token: await signInWithPassword(base.baseUrl, userID.trim(), secret) });
    } catch (err) {
      setPasswordError(err);
    }
    setBusy(false);
  };
  const toggle = () => {
    setWithKey((k) => !k);
    setSecret('');
    setPasswordError(undefined);
  };
  return (
    <div className="login">
      <form className="card" onSubmit={submit}>
        <div className="brand">
          <Logo /> Lanista
        </div>
        {withKey ? (
          <label>
            API key
            <input key="key" type="password" value={secret} onChange={(e) => setSecret(e.target.value)} placeholder="USERID.xxxxxxxx" autoComplete="off" required />
          </label>
        ) : (
          <>
            <label>
              User ID or email
              <input value={userID} onChange={(e) => setUserID(e.target.value)} autoComplete="username" autoFocus required />
            </label>
            <label>
              Password
              <input key="password" type="password" value={secret} onChange={(e) => setSecret(e.target.value)} autoComplete="current-password" required />
            </label>
          </>
        )}
        <details className="small" open={baseUrl !== ''}>
          <summary className="muted">Another server</summary>
          <label>
            Server URL
            <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://lanista.lab:8080" />
          </label>
        </details>
        <ErrorBox error={passwordError ?? error} />
        <button className="primary" type="submit" disabled={busy}>
          {busy ? 'Signing in…' : 'Sign in'}
        </button>
        <button className="link" type="button" onClick={toggle}>
          {withKey ? 'Use a password' : 'Use an API key'}
        </button>
        <p className="muted small">
          {withKey ? (
            'This browser remembers the key until you sign out.'
          ) : (
            <>
              Forgot it? <code>lanista user creds get</code> shows your password.
            </>
          )}
        </p>
      </form>
    </div>
  );
}

function RangeSelector() {
  const { client, settings, user, updateSettings } = useSession();
  const ranges = useAsync(async (): Promise<string[]> => {
    if (user.isAdmin) {
      try {
        const all: Range[] = await client.listAllRanges();
        return all.map((r) => r.rangeID ?? '').filter(Boolean);
      } catch {
        // fall through to the accessible list
      }
    }
    const acc: AccessibleRange[] = await client.accessibleRanges();
    return acc.map((r) => r.rangeID ?? '').filter(Boolean);
  }, [client, user.isAdmin]);
  useEffect(() => {
    window.addEventListener(RANGES_CHANGED, ranges.reload);
    return () => window.removeEventListener(RANGES_CHANGED, ranges.reload);
  }, [ranges.reload]);

  const options = ranges.data ?? [];
  const current = settings.rangeID ?? '';
  return (
    <label className="range-select">
      Range
      <select value={current} onChange={(e) => updateSettings({ rangeID: e.target.value || undefined })}>
        <option value="">(default)</option>
        {current && !options.includes(current) ? <option value={current}>{current}</option> : null}
        {options.map((id) => (
          <option key={id} value={id}>
            {id}
          </option>
        ))}
      </select>
    </label>
  );
}

const HIDDEN_UPDATE = 'lanista.hiddenUpdate';

/** Only admins get here: the server does not tell others about a new version. */
function UpdateBar({ current, latest, url }: { current: string; latest: string; url?: string }) {
  const [hidden, setHidden] = useState(() => localStorage.getItem(HIDDEN_UPDATE) === latest);
  const [open, setOpen] = useState(false);
  if (hidden) return null;
  return (
    <div className="alert">
      <div className="row wrap">
        <span>
          <b>Lanista {latest} is available</b> (you have {current.split('+')[0]}).
        </span>
        {url?.startsWith('https://') ? (
          <a href={url} target="_blank" rel="noreferrer">
            What's new
          </a>
        ) : null}
        <button className="link" onClick={() => setOpen(!open)}>
          How to update
        </button>
        <span className="spacer" />
        <button
          className="link"
          onClick={() => {
            localStorage.setItem(HIDDEN_UPDATE, latest);
            setHidden(true);
          }}
        >
          Hide
        </button>
      </div>
      {open ? (
        <p className="small">
          On the server, run <code>sudo lanista-server --upgrade</code>. VMs keep running, and it goes back by itself if the new version does not work.
          Update the clients with <code>lanista update client</code>.
        </p>
      ) : null}
    </div>
  );
}

const THEME_NAMES: Record<Theme, string> = { auto: 'Same as computer', light: 'Light', dark: 'Dark' };

function ThemeSwitch() {
  const [theme, setTheme] = useTheme();
  return (
    <div className="segmented" role="group" aria-label="Theme">
      {THEMES.map((t) => (
        <button key={t} aria-pressed={t === theme} aria-label={THEME_NAMES[t]} title={THEME_NAMES[t]} onClick={() => setTheme(t)}>
          <Icon name={t} />
        </button>
      ))}
    </div>
  );
}

function Shell() {
  const { user, logout, client, settings } = useSession();
  const route = useHashRoute(user.isAdmin ? 'range' : 'connect');
  const [menu, setMenu] = useState(false);
  const groups = GROUPS.map((g) => ({ ...g, pages: g.pages.filter((p) => !p.admin || user.isAdmin) }));
  const consoleVM = /^(console|remote)\/(\d+)$/.exec(route);
  const pages = [...groups.flatMap((g) => g.pages), USER_PAGE];
  const page = route === 'guacamole' ? GUACAMOLE_PAGE : route.split('?')[0] === 'git' ? GIT_PAGE : (pages.find((p) => p.id === route) ?? pages[0]);
  const version = useAsync(() => client.version(), [client]);
  useEffect(() => {
    setMenu(false);
    window.scrollTo(0, 0);
    document.title = `${page.label} · Lanista`;
  }, [route, page.label]);
  useEffect(() => {
    const close = (e: KeyboardEvent) => e.key === 'Escape' && setMenu(false);
    window.addEventListener('keydown', close);
    return () => window.removeEventListener('keydown', close);
  }, []);

  const link = (p: PageDef) => (
    <a key={p.id} href={`#/${p.id}`} className={p.id === page.id && !consoleVM ? 'active' : ''} aria-current={p.id === page.id && !consoleVM ? 'page' : undefined}>
      <Icon name={p.id} />
      {p.label}
    </a>
  );

  return (
    <div className="shell">
      <header className="mobile-bar">
        <button className="icon-button" aria-label="Menu" aria-expanded={menu} onClick={() => setMenu(!menu)}>
          <Icon name="menu" />
        </button>
        <span className="brand">
          <Logo /> Lanista
        </span>
      </header>
      {menu ? <div className="backdrop" onClick={() => setMenu(false)} /> : null}
      <aside className={menu ? 'sidebar open' : 'sidebar'}>
        <span className="brand">
          <Logo /> Lanista
        </span>
        <RangeSelector />
        <nav>
          {groups.map((g) => (
            <div key={g.label}>
              <h2>{g.label}</h2>
              {g.pages.map(link)}
            </div>
          ))}
        </nav>
        <div className="account">
          <ThemeSwitch />
          <div className="row">
            <a href="#/user" className={page.id === 'user' ? 'active' : ''} title="Your account">
              <span className="avatar">{user.userID.slice(0, 2)}</span>
              <span>
                {user.name || user.userID}
                <span className="muted small">{user.isAdmin ? `${user.userID} · admin` : user.userID}</span>
              </span>
            </a>
            <button className="icon-button" onClick={logout} aria-label="Sign out" title="Sign out">
              <Icon name="signout" />
            </button>
          </div>
        </div>
      </aside>
      <div className="content">
        {version.data?.latestVersion ? <UpdateBar current={version.data.version ?? ''} latest={version.data.latestVersion} url={version.data.latestURL} /> : null}
        {user.isAdmin ? <AlertsBar /> : null}
        {consoleVM ? null : (
          <div className="page-title">
            <h1>{page.label}</h1>
            <p className="muted">{page.about}</p>
          </div>
        )}
        {/* key forces a remount (fresh data) when the selected range changes */}
        <main key={`${route}:${settings.rangeID ?? ''}`}>{!consoleVM ? page.render() : consoleVM[1] === 'remote' ? <RemotePage vmid={Number(consoleVM[2])} /> : <ConsolePage vmid={Number(consoleVM[2])} />}</main>
        <footer className="muted small">
          {version.data?.result ?? version.data?.version ?? ''} · Lanista is AGPL-3.0 ·{' '}
          <a href={SOURCE_URL} target="_blank" rel="noreferrer">
            source
          </a>
        </footer>
      </div>
    </div>
  );
}
