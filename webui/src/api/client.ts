// Typed client for the Lanista (Lanista-compatible) REST API, base path /api/v2.
// Auth is an API key sent as X-API-KEY, like the CLI (lanista-client/rest), or the token of a password sign-in.
import type {
  Diagnostics,
  Activity,
  Alerts,
  Backups,
  Cluster,
  ClusterCheck,
  AntiSandbox,
  AnsibleItem,
  AccessibleRange,
  AddUserRequest,
  AddUserResponse,
  AllowResult,
  AutoShutdown,
  Expiry,
  Schedule,
  Blueprint,
  BlueprintDetail,
  BuildTemplatesRequest,
  ConnectInfo,
  ConnectLogin,
  ConsoleTicket,
  CreateRangeRequest,
  DeployRequest,
  Exercise,
  ExerciseScore,
  ExerciseSummary,
  GoldenRange,
  Group,
  GroupQuota,
  GitStatus,
  GroupMember,
  GuacamoleSettings,
  GuacamoleStatus,
  ISO,
  InstallResult,
  Invite,
  Limits,
  LinkProbe,
  LinkResult,
  LinkRule,
  LogChunk,
  LogEntry,
  NewInvite,
  QuotaStatus,
  Range,
  RangeLink,
  RangePlan,
  RangeUser,
  ResultMessage,
  Signup,
  SignupState,
  SnapshotCreateRequest,
  SnapshotList,
  SnapshotResult,
  Source,
  SourceCatalog,
  Tailnet,
  TailnetDevice,
  TailscaleStatus,
  Template,
  TemplateStatus,
  User,
  UserQuota,
  VM,
  VersionResponse,
} from './types';

export const API_BASE_PATH = '/api/v2';

export interface ClientSettings {
  /** Server origin, e.g. https://lanista:8080. Empty string = same origin as the UI. */
  baseUrl: string;
  /** Either an API key or, after signing in with a password, a token. The other one is empty. */
  apiKey: string;
  token?: string;
  /** Optional range to act on; sent as ?rangeID= on range-scoped calls. */
  rangeID?: string;
}

export type FetchLike = (input: string, init?: RequestInit) => Promise<Response>;

/** An HTTP error from the API. `message` is the server's error text when it sent one. */
export class ApiError extends Error {
  readonly status: number;
  readonly body: unknown;

  constructor(status: number, message: string, body?: unknown) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.body = body;
  }

  /** True when the endpoint does not exist on this server (older or trimmed builds). */
  get notAvailable(): boolean {
    return this.status === 404 || this.status === 405 || this.status === 501;
  }
}

/** Sign in with a user ID (or email address) and password. Returns a token. */
export async function signInWithPassword(
  baseUrl: string,
  identity: string,
  password: string,
  fetchImpl: FetchLike = (input, init) => globalThis.fetch(input, init),
): Promise<string> {
  let res: Response;
  try {
    res = await fetchImpl(`${baseUrl.replace(/\/+$/, '')}/api/collections/users/auth-with-password`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ identity, password }),
    });
  } catch (e) {
    throw new ApiError(0, `Network error: ${(e as Error).message ?? String(e)}`);
  }
  const body = (await res.json().catch(() => undefined)) as { token?: string } | undefined;
  if (res.status === 400) throw new ApiError(400, 'Wrong user ID or password');
  if (!res.ok || !body?.token) throw new ApiError(res.status, errorMessage(body, `HTTP ${res.status}`), body);
  return body.token;
}

type Query = Record<string, string | number | boolean | undefined>;

interface RequestOptions {
  query?: Query;
  json?: unknown;
  form?: FormData;
  /** Sent as it is. */
  raw?: Blob;
  /** Add ?rangeID= from the settings (range-scoped endpoints). */
  scoped?: boolean;
}

/** Pull a human-readable message out of an error body (ours: {error}, PocketBase: {message}). */
export function errorMessage(body: unknown, fallback: string): string {
  if (body && typeof body === 'object') {
    const b = body as Record<string, unknown>;
    if (typeof b.error === 'string' && b.error) return b.error;
    if (typeof b.message === 'string' && b.message) return b.message;
    if (typeof b.result === 'string' && b.result) return b.result;
  }
  if (typeof body === 'string' && body.trim()) return body.trim();
  return fallback;
}

export class LanistaClient {
  private readonly settings: ClientSettings;
  private readonly fetchImpl: FetchLike;

  constructor(settings: ClientSettings, fetchImpl?: FetchLike) {
    this.settings = settings;
    this.fetchImpl = fetchImpl ?? ((input, init) => globalThis.fetch(input, init));
  }

  url(path: string, query?: Query): string {
    const base = this.settings.baseUrl.replace(/\/+$/, '');
    const params = new URLSearchParams();
    for (const [k, v] of Object.entries(query ?? {})) {
      if (v !== undefined && v !== '') params.set(k, String(v));
    }
    const qs = params.toString();
    return `${base}${API_BASE_PATH}${path}${qs ? `?${qs}` : ''}`;
  }

  private authHeader(): Record<string, string> {
    if (this.settings.apiKey) return { 'X-API-KEY': this.settings.apiKey };
    return this.settings.token ? { Authorization: this.settings.token } : {};
  }

  async request<T>(method: string, path: string, opts: RequestOptions = {}): Promise<T> {
    const headers: Record<string, string> = { Accept: 'application/json' };
    Object.assign(headers, this.authHeader());
    let body: BodyInit | undefined;
    if (opts.form) {
      body = opts.form; // browser sets the multipart boundary
    } else if (opts.raw) {
      headers['Content-Type'] = 'application/octet-stream';
      body = opts.raw;
    } else if (opts.json !== undefined) {
      headers['Content-Type'] = 'application/json';
      body = JSON.stringify(opts.json);
    }
    const query: Query = { ...(opts.query ?? {}) };
    if (opts.scoped && this.settings.rangeID) query.rangeID = this.settings.rangeID;

    let res: Response;
    try {
      res = await this.fetchImpl(this.url(path, query), { method, headers, body });
    } catch (e) {
      throw new ApiError(0, `Network error: ${(e as Error).message ?? String(e)}`);
    }

    const text = await res.text();
    let parsed: unknown = text;
    if (text) {
      try {
        parsed = JSON.parse(text);
      } catch {
        // non-JSON body; keep the text
      }
    } else {
      parsed = undefined;
    }
    if (!res.ok) {
      throw new ApiError(res.status, errorMessage(parsed, `HTTP ${res.status} ${res.statusText}`.trim()), parsed);
    }
    return parsed as T;
  }

  private async file(path: string, query?: Query): Promise<Blob> {
    const res = await this.fetchImpl(this.url(path, query), { headers: this.authHeader() });
    if (!res.ok) throw new ApiError(res.status, errorMessage(await res.json().catch(() => undefined), `HTTP ${res.status}`));
    return res.blob();
  }

  // --- server / user -------------------------------------------------------

  version(): Promise<VersionResponse> {
    return this.request('GET', '/');
  }

  /** Measures the server's disk, among other things: takes about ten seconds. */
  diagnostics(): Promise<Diagnostics> {
    return this.request('GET', '/diagnostics');
  }

  alerts(): Promise<Alerts> {
    return this.request('GET', '/alerts');
  }

  addAlertAddress(url: string): Promise<{ result: string }> {
    return this.request('POST', '/alerts/addresses', { json: { url } });
  }

  removeAlertAddress(id: string): Promise<{ result: string }> {
    return this.request('DELETE', `/alerts/addresses/${encodeURIComponent(id)}`);
  }

  testAlerts(): Promise<{ result: string }> {
    return this.request('POST', '/alerts/test');
  }

  activity(filter: { user?: string; range?: string; before?: number }): Promise<Activity[]> {
    return this.request('GET', '/activity', { query: { limit: 50, ...filter } });
  }

  // --- invite links ----------------------------------------------------------

  async invites(): Promise<Invite[]> {
    return (await this.request<Invite[] | null>('GET', '/invites')) ?? [];
  }

  addInvite(invite: NewInvite): Promise<Invite> {
    return this.request('POST', '/invites', { json: invite });
  }

  deleteInvite(id: string): Promise<ResultMessage> {
    return this.request('DELETE', `/invites/${encodeURIComponent(id)}`);
  }

  async signups(): Promise<Signup[]> {
    return (await this.request<Signup[] | null>('GET', '/signups')) ?? [];
  }

  approveSignup(userID: string): Promise<ResultMessage> {
    return this.request('POST', `/signups/${encodeURIComponent(userID)}/approve`);
  }

  rejectSignup(userID: string): Promise<ResultMessage> {
    return this.request('POST', `/signups/${encodeURIComponent(userID)}/reject`);
  }

  /** These three need no session. The secrets are not in the address, which servers write into their logs. */
  checkInvite(invite: string): Promise<{ approve: boolean }> {
    return this.request('POST', '/signup/check', { json: { invite } });
  }

  signUp(invite: string, userID: string, name: string, password: string): Promise<{ ticket: string; state: SignupState }> {
    return this.request('POST', '/signup', { json: { invite, userID, name, password } });
  }

  signupStatus(ticket: string): Promise<{ state: SignupState; userID: string }> {
    return this.request('POST', '/signup/status', { json: { ticket } });
  }

  backups(): Promise<Backups> {
    return this.request('GET', '/backups');
  }

  makeBackup(): Promise<{ result: string }> {
    return this.request('POST', '/backups');
  }

  cluster(): Promise<Cluster> {
    return this.request('GET', '/cluster');
  }

  checkCluster(): Promise<ClusterCheck> {
    return this.request('GET', '/cluster/check');
  }

  setUpCluster(): Promise<{ result: string }> {
    return this.request('POST', '/cluster/setup');
  }

  /** The calling user (GET /user returns a one-element array). */
  async whoami(): Promise<User> {
    const users = await this.request<User[]>('GET', '/user');
    if (!Array.isArray(users) || users.length === 0) throw new ApiError(500, 'Empty user response');
    return users[0];
  }

  async wireguardConfig(): Promise<string> {
    const r = await this.request<{ result?: { wireGuardConfig?: string } }>('GET', '/user/wireguard');
    return r?.result?.wireGuardConfig ?? '';
  }

  /** Generates a NEW API key for the caller; the old one stops working. */
  async regenerateApiKey(): Promise<string> {
    const r = await this.request<{ result?: { apiKey?: string } }>('GET', '/user/apikey');
    return r?.result?.apiKey ?? '';
  }

  /** Changes the Lanista and Proxmox password. Tokens from earlier sign-ins stop working. */
  setPassword(userID: string, password: string): Promise<ResultMessage> {
    return this.request('POST', '/user/credentials', { json: { userID, proxmoxPassword: password } });
  }

  // --- connect ---------------------------------------------------------------

  connectInfo(): Promise<ConnectInfo> {
    return this.request('GET', '/range/connect', { scoped: true });
  }

  /** A one-time ticket for remote desktop or SSH in the browser; it opens with consoleURL. No password: use the range's key. */
  async connectSession(proxmoxID: number, kind: 'rdp' | 'ssh', login: ConnectLogin): Promise<string> {
    const r = await this.request<{ ticket: string }>('POST', '/range/connect', { scoped: true, json: { proxmoxID, kind, user: login.user, password: login.password } });
    return r.ticket;
  }

  /** The names and addresses of the range's VMs, in the format of /etc/hosts. */
  etcHosts(): Promise<Blob> {
    return this.file('/range/etchosts', { rangeID: this.settings.rangeID });
  }

  /** The range's SSH key as a zip file. */
  machineCredentials(): Promise<Blob> {
    return this.file('/range/machine-credentials', { rangeID: this.settings.rangeID });
  }

  // --- Git server --------------------------------------------------------------

  git(): Promise<GitStatus> {
    return this.request('GET', '/git');
  }

  /** An address that signs the user in and opens the page. It works once, within a minute. */
  async openGit(path = '/'): Promise<string> {
    return (await this.request<{ url: string }>('POST', '/git/open', { json: { path } })).url;
  }

  /** Also updates or repairs an existing one, without touching the repositories. home: the address of Lanista. */
  deployGit(home: string): Promise<ResultMessage> {
    return this.request('POST', '/git/deploy', { json: { home } });
  }

  /** Installs the newest patch of GitLab. The server decides which one that is. */
  updateGit(): Promise<ResultMessage> {
    return this.request('POST', '/git/deploy', { json: { update: true } });
  }

  /** Deletes the VM with all repositories. */
  removeGit(): Promise<ResultMessage> {
    return this.request('DELETE', '/git/deploy');
  }

  async gitLog(cursor = 0): Promise<LogChunk> {
    const { result = '' } = await this.request<{ result?: string }>('GET', '/git/logs');
    return { result: result.slice(cursor), cursor: result.length };
  }

  syncGit(): Promise<GitStatus> {
    return this.request('POST', '/git/sync');
  }

  // --- Guacamole ---------------------------------------------------------------

  guacamole(): Promise<GuacamoleStatus> {
    return this.request('GET', '/guacamole');
  }

  /** The address of a machine in Guacamole, or of its overview. It works once, within a minute. No user: the machine's first login. */
  async openGuacamole(proxmoxID?: number, user?: string): Promise<string> {
    const r = await this.request<{ url: string }>('POST', '/guacamole/open', { scoped: true, json: { proxmoxID, user } });
    return this.settings.baseUrl.replace(/\/+$/, '') + r.url;
  }

  /** Also updates or repairs an existing one. Runs in the background; follow it with guacamole() and guacamoleLog(). */
  deployGuacamole(): Promise<ResultMessage> {
    return this.request('POST', '/guacamole/deploy');
  }

  /** Deletes the VM with its recordings. */
  removeGuacamole(): Promise<ResultMessage> {
    return this.request('DELETE', '/guacamole/deploy');
  }

  /** The server sends the whole log each time; this gives what is new after `cursor`. */
  async guacamoleLog(cursor = 0): Promise<LogChunk> {
    const { result = '' } = await this.request<{ result?: string }>('GET', '/guacamole/logs');
    return { result: result.slice(cursor), cursor: result.length };
  }

  saveGuacamoleSettings(changes: Partial<GuacamoleSettings>): Promise<GuacamoleSettings> {
    return this.request('PUT', '/guacamole/settings', { json: changes });
  }

  syncGuacamole(): Promise<Pick<GuacamoleStatus, 'connections' | 'lastSync'>> {
    return this.request('POST', '/guacamole/sync');
  }

  // --- admin: users --------------------------------------------------------

  listAllUsers(): Promise<User[]> {
    return this.request('GET', '/user/all');
  }

  addUser(req: AddUserRequest): Promise<AddUserResponse> {
    return this.request('POST', '/user', { json: req });
  }

  setAdmin(userID: string, isAdmin: boolean): Promise<ResultMessage> {
    return this.request('PUT', `/user/${encodeURIComponent(userID)}/admin`, { json: { isAdmin } });
  }

  deleteUser(userID: string): Promise<ResultMessage> {
    return this.request('DELETE', `/user/${encodeURIComponent(userID)}`);
  }

  // --- ranges --------------------------------------------------------------

  getRange(): Promise<Range> {
    return this.request('GET', '/range', { scoped: true });
  }

  listAllRanges(): Promise<Range[]> {
    return this.request('GET', '/range/all');
  }

  async accessibleRanges(): Promise<AccessibleRange[]> {
    const r = await this.request<{ result?: AccessibleRange[] } | AccessibleRange[]>('GET', '/ranges/accessible');
    if (Array.isArray(r)) return r;
    return r?.result ?? [];
  }

  /** machines: VM names, or ['all']. */
  powerOn(machines: string[] = ['all']): Promise<ResultMessage> {
    return this.request('PUT', '/range/poweron', { scoped: true, json: { machines } });
  }

  powerOff(machines: string[] = ['all']): Promise<ResultMessage> {
    return this.request('PUT', '/range/poweroff', { scoped: true, json: { machines } });
  }

  /** Asks the VMs to shut down, and waits until they are off. */
  shutDown(machines: string[] = ['all']): Promise<ResultMessage> {
    return this.request('PUT', '/range/shutdown', { scoped: true, json: { machines } });
  }

  /** force: like the reset button, for a VM that hangs. */
  restart(machines: string[] = ['all'], force = false): Promise<ResultMessage> {
    return this.request('PUT', '/range/restart', { scoped: true, json: { machines, force } });
  }

  destroyVM(vmid: number): Promise<ResultMessage> {
    return this.request('DELETE', `/vm/${vmid}`, { scoped: true });
  }

  /** Deletes the VMs and keeps the range and its config. all: also the VMs to keep. */
  destroyRangeVMs(rangeID: string, all = false): Promise<ResultMessage> {
    return this.request('DELETE', `/range/${encodeURIComponent(rangeID)}/vms`, { query: all ? { rangeID, all } : { rangeID } });
  }

  /** Deletes the range with its config, and its VMs. */
  deleteRange(rangeID: string): Promise<ResultMessage> {
    return this.request('DELETE', '/range', { query: { rangeID, force: true } });
  }

  createRange(req: CreateRangeRequest): Promise<ResultMessage> {
    return this.request('POST', '/ranges/create', { json: req });
  }

  async rangeUsers(rangeID: string): Promise<RangeUser[]> {
    const r = await this.request<RangeUser[] | null>('GET', `/ranges/${encodeURIComponent(rangeID)}/users`);
    return Array.isArray(r) ? r : [];
  }

  shareRange(rangeID: string, userID: string): Promise<ResultMessage> {
    return this.request('POST', `/ranges/assign/${encodeURIComponent(userID)}/${encodeURIComponent(rangeID)}`);
  }

  unshareRange(rangeID: string, userID: string): Promise<ResultMessage> {
    return this.request('DELETE', `/ranges/revoke/${encodeURIComponent(userID)}/${encodeURIComponent(rangeID)}`);
  }

  deploy(req: DeployRequest = {}): Promise<ResultMessage> {
    const body: DeployRequest = {};
    if (req.tags) body.tags = req.tags;
    if (req.force) body.force = true;
    if (req.limit) body.limit = req.limit;
    if (req.exclude?.length) body.exclude = req.exclude;
    if (req.only_roles && req.only_roles.length) body.only_roles = req.only_roles;
    return this.request('POST', '/range/deploy', { scoped: true, json: body });
  }

  /** The steps of a deploy that can run alone. */
  async deployTags(): Promise<string[]> {
    return (await this.request<{ tags?: string[] | null }>('GET', '/range/tags')).tags ?? [];
  }

  /** Installs the Windows updates on these VMs. It takes a while; the range's log has the progress. */
  updateWindows(names: string[]): Promise<ResultMessage> {
    return this.request('POST', '/testing/update', { scoped: true, json: { name: names.join(',') } });
  }

  abortDeploy(): Promise<ResultMessage> {
    return this.request('POST', '/range/abort', { scoped: true });
  }

  /** Incremental deploy logs: pass the cursor from the previous chunk (0 to start). */
  async rangeLogs(cursor?: number): Promise<LogChunk> {
    const r = await this.request<Partial<LogChunk>>('GET', '/range/logs', { scoped: true, query: { cursor } });
    return { result: r?.result ?? '', cursor: r?.cursor ?? cursor ?? 0 };
  }

  /** Earlier deploys, newest first. */
  async rangeLogHistory(): Promise<LogEntry[]> {
    return (await this.request<LogEntry[] | null>('GET', '/range/logs/history', { scoped: true })) ?? [];
  }

  async rangeLogByID(id: string): Promise<string> {
    return (await this.request<ResultMessage>('GET', `/range/logs/history/${encodeURIComponent(id)}`, { scoped: true })).result ?? '';
  }

  /** The range that is used when none is chosen. Empty if there is none. */
  async defaultRange(): Promise<string> {
    try {
      return (await this.request<{ defaultRangeID: string }>('GET', '/user/default-range')).defaultRangeID;
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) return '';
      throw e;
    }
  }

  setDefaultRange(defaultRangeID: string): Promise<unknown> {
    return this.request('POST', '/user/default-range', { json: { defaultRangeID } });
  }

  testingStart(): Promise<ResultMessage> {
    return this.request('PUT', '/testing/start', { scoped: true });
  }

  testingStop(force = false): Promise<ResultMessage> {
    return this.request('PUT', '/testing/stop', { scoped: true, json: { force } });
  }

  testingAllow(target: string): Promise<AllowResult> {
    return this.request('POST', '/testing/allow', { scoped: true, json: allowTarget(target) });
  }

  testingDeny(target: string): Promise<AllowResult> {
    return this.request('POST', '/testing/deny', { scoped: true, json: allowTarget(target) });
  }

  // --- blueprints ----------------------------------------------------------

  async blueprints(): Promise<Blueprint[]> {
    const r = await this.request<Blueprint[] | null>('GET', '/blueprints');
    return Array.isArray(r) ? r : [];
  }

  blueprint(id: string): Promise<BlueprintDetail> {
    return this.request('GET', `/blueprints/${encodeURIComponent(id)}`);
  }

  async blueprintConfig(id: string): Promise<string> {
    const r = await this.request<ResultMessage>('GET', `/blueprints/${encodeURIComponent(id)}/config`);
    return r?.result ?? '';
  }

  /** Replaces the config of the selected range. Deploying it is a separate step. */
  applyBlueprint(id: string): Promise<ResultMessage> {
    return this.request('POST', `/blueprints/${encodeURIComponent(id)}/apply`, { scoped: true, json: {} });
  }

  installBlueprintRoles(id: string): Promise<InstallResult> {
    return this.request('POST', `/blueprints/${encodeURIComponent(id)}/install`, { json: {} });
  }

  saveBlueprint(blueprintID: string, name: string, description: string): Promise<ResultMessage> {
    return this.request('POST', '/blueprints/from-range', { scoped: true, json: { blueprintID, name, description, rangeID: this.settings.rangeID } });
  }

  deleteBlueprint(id: string): Promise<ResultMessage> {
    return this.request('DELETE', `/blueprints/${encodeURIComponent(id)}`);
  }

  copyBlueprint(id: string, blueprintID: string, name: string): Promise<{ blueprintID: string }> {
    return this.request('POST', `/blueprints/${encodeURIComponent(id)}/copy`, { json: { blueprintID, name } });
  }

  /** A .tar.gz that `importBlueprint` and `lanista blueprint create --import` read. */
  exportBlueprint(id: string): Promise<Blob> {
    return this.file(`/blueprints/${encodeURIComponent(id)}/export`);
  }

  /** The archive has an ID and a name; `id` replaces its ID. */
  importBlueprint(archive: File, id = ''): Promise<InstallResult & { blueprintID: string }> {
    const form = new FormData();
    form.append('archive', archive, archive.name);
    if (id) form.append('id', id);
    return this.request('POST', '/blueprints/import', { form });
  }

  shareBlueprintWithUser(id: string, userID: string): Promise<AllowResult> {
    return this.request('POST', `/blueprints/${encodeURIComponent(id)}/share/users`, { json: { userIDs: [userID] } });
  }

  unshareBlueprintWithUser(id: string, userID: string): Promise<AllowResult> {
    return this.request('DELETE', `/blueprints/${encodeURIComponent(id)}/share/users`, { json: { userIDs: [userID] } });
  }

  shareBlueprintWithGroup(id: string, group: string): Promise<AllowResult> {
    return this.request('POST', `/blueprints/${encodeURIComponent(id)}/share/groups`, { json: { groupNames: [group] } });
  }

  unshareBlueprintWithGroup(id: string, group: string): Promise<AllowResult> {
    return this.request('DELETE', `/blueprints/${encodeURIComponent(id)}/share/groups`, { json: { groupNames: [group] } });
  }

  // --- sources -------------------------------------------------------------

  async sources(): Promise<Source[]> {
    const r = await this.request<Source[] | null>('GET', '/sources');
    return Array.isArray(r) ? r : [];
  }

  addSource(url: string, ref: string): Promise<{ sourceID: string }> {
    return this.request('POST', '/sources', { json: { type: 'git', url, ref } });
  }

  sourceCatalog(id: string): Promise<SourceCatalog> {
    return this.request('GET', `/sources/${encodeURIComponent(id)}/catalog`);
  }

  /** The server adds the templates and roles the blueprints need. */
  installFromSource(id: string, blueprints: string[]): Promise<InstallResult> {
    return this.request('POST', `/sources/${encodeURIComponent(id)}/install`, { json: { selection: { blueprints } } });
  }

  syncSource(id: string): Promise<unknown> {
    return this.request('POST', `/sources/${encodeURIComponent(id)}/sync`, { json: {} });
  }

  deleteSource(id: string): Promise<ResultMessage> {
    return this.request('DELETE', `/sources/${encodeURIComponent(id)}`);
  }

  // --- range config --------------------------------------------------------

  async getConfig(): Promise<string> {
    const r = await this.request<{ result?: unknown }>('GET', '/range/config', { scoped: true });
    return typeof r?.result === 'string' ? r.result : '';
  }

  async getConfigExample(): Promise<string> {
    const r = await this.request<{ result?: unknown }>('GET', '/range/config/example');
    return typeof r?.result === 'string' ? r.result : '';
  }

  /** Upload a range config (multipart "file" + "force", same as `lanista range config set`). */
  putConfig(yaml: string, force = false): Promise<ResultMessage> {
    const form = new FormData();
    form.append('file', new Blob([yaml], { type: 'application/x-yaml' }), 'range-config.yml');
    form.append('force', String(force));
    return this.request('PUT', '/range/config', { scoped: true, form });
  }

  /** What would deploying this (unsaved) config change? */
  plan(config: string): Promise<RangePlan> {
    return this.request('POST', '/range/plan', { scoped: true, json: { config } });
  }

  // --- Ansible roles and collections ---------------------------------------

  /** Installed roles and collections: the user's own, and those installed for everyone (global). */
  async ansibleItems(): Promise<AnsibleItem[]> {
    return (await this.request<AnsibleItem[] | null>('GET', '/ansible')) ?? [];
  }

  /** Names of the Ansible roles this user can use in a range, without the ones the server itself needs. */
  async roles(): Promise<string[]> {
    const names = (await this.ansibleItems()).filter((i) => i.type === 'role' && !i.core).map((i) => i.name);
    return [...new Set(names)].sort();
  }

  /** Install from Ansible Galaxy or a URL, or remove. */
  changeAnsibleItem(type: AnsibleItem['type'], action: 'install' | 'remove', name: string, opts: { version?: string; global?: boolean; force?: boolean } = {}): Promise<ResultMessage> {
    const json = { [type]: name, action, ...opts };
    return type === 'role' ? this.request('POST', '/ansible/role', { json }) : this.request('POST', '/ansible/collection', { json });
  }

  /** Install a role from an archive; the file name without .tar.gz becomes the role's name. */
  uploadRole(file: File, opts: { global?: boolean; force?: boolean } = {}): Promise<ResultMessage> {
    const form = new FormData();
    form.append('file', file, file.name);
    form.append('force', String(!!opts.force));
    form.append('global', String(!!opts.global));
    return this.request('PUT', '/ansible/role/fromtar', { form });
  }

  /** Admins: move a role between the user's own and everyone's. */
  async moveRole(name: string, global: boolean): Promise<void> {
    const r = await this.request<{ errors?: { role: string; error: string }[] | null }>('PATCH', '/ansible/role/scope', { json: { roles: [name], global } });
    if (r.errors?.length) throw new Error(r.errors.map((e) => `${e.role}: ${e.error}`).join('\n'));
  }

  // --- templates -----------------------------------------------------------

  async templates(): Promise<Template[]> {
    const r = await this.request<Template[] | null>('GET', '/templates');
    return Array.isArray(r) ? r : [];
  }

  async templateStatus(): Promise<TemplateStatus[]> {
    const r = await this.request<TemplateStatus[] | null>('GET', '/templates/status');
    return Array.isArray(r) ? r : [];
  }

  buildTemplates(req: BuildTemplatesRequest): Promise<ResultMessage> {
    const body: BuildTemplatesRequest = { templates: req.templates };
    if (req.parallel && req.parallel > 0) body.parallel = req.parallel;
    if (req.vars && Object.keys(req.vars).length > 0) body.vars = req.vars;
    return this.request('POST', '/templates', { json: body });
  }

  deleteTemplate(name: string): Promise<ResultMessage> {
    return this.request('DELETE', `/template/${encodeURIComponent(name)}`);
  }

  abortTemplates(): Promise<ResultMessage> {
    return this.request('POST', '/templates/abort');
  }

  async templateLogs(cursor?: number): Promise<LogChunk> {
    const r = await this.request<Partial<LogChunk>>('GET', '/templates/logs', { query: { cursor } });
    return { result: r?.result ?? '', cursor: r?.cursor ?? cursor ?? 0 };
  }

  /** Earlier builds, newest first. */
  async templateLogHistory(): Promise<LogEntry[]> {
    return (await this.request<LogEntry[] | null>('GET', '/templates/logs/history')) ?? [];
  }

  async templateLogByID(id: string): Promise<string> {
    return (await this.request<ResultMessage>('GET', `/templates/logs/history/${encodeURIComponent(id)}`)).result ?? '';
  }

  /** Add a template from a tar file with its folder. */
  uploadTemplate(tar: Blob, force: boolean): Promise<ResultMessage> {
    const form = new FormData();
    form.append('file', tar, 'template.tar');
    form.append('force', String(force));
    return this.request('PUT', '/templates', { form });
  }

  // --- ISO files -----------------------------------------------------------

  isos(): Promise<ISO[]> {
    return this.request('GET', '/templates/isos');
  }

  deleteISO(name: string): Promise<ResultMessage> {
    return this.request('DELETE', `/templates/isos/${encodeURIComponent(name)}`);
  }

  /** The server downloads it, in the background. */
  downloadISO(url: string, checksum = ''): Promise<ResultMessage> {
    return this.request('POST', '/templates/isos/download', { json: { url, checksum: checksum || undefined } });
  }

  /** Upload in pieces. A piece that fails is sent again from where the server is. */
  async uploadISO(file: File, onProgress: (sent: number) => void, chunkSize = 32 << 20): Promise<ResultMessage> {
    const put = (offset: number, raw?: Blob) => this.request<{ size: number }>('PUT', `/templates/isos/${encodeURIComponent(file.name)}`, { query: { offset }, raw });
    let sent = 0;
    let failures = 0;
    while (sent < file.size) {
      try {
        sent = (await put(sent, file.slice(sent, sent + chunkSize))).size;
        failures = 0;
      } catch (e) {
        const again = e instanceof ApiError && (e.status === 0 || e.status === 409 || e.status >= 502);
        if (!again || ++failures > 5) throw e;
        await new Promise((r) => setTimeout(r, 500 * failures));
        sent = (await put(-1).catch(() => ({ size: sent }))).size;
      }
      onProgress(sent);
    }
    return this.request('POST', `/templates/isos/${encodeURIComponent(file.name)}/complete`, { json: { size: file.size } });
  }

  // --- snapshots -----------------------------------------------------------

  snapshots(): Promise<SnapshotList> {
    return this.request('GET', '/snapshots/list', { scoped: true });
  }

  createSnapshot(req: SnapshotCreateRequest): Promise<SnapshotResult> {
    return this.request('POST', '/snapshots/create', { scoped: true, json: req });
  }

  rollbackSnapshot(name: string, vmids?: number[]): Promise<SnapshotResult> {
    return this.request('POST', '/snapshots/rollback', { scoped: true, json: { name, vmids } });
  }

  removeSnapshot(name: string, vmids?: number[]): Promise<SnapshotResult> {
    return this.request('POST', '/snapshots/remove', { scoped: true, json: { name, vmids } });
  }

  // --- range links ---------------------------------------------------------

  async links(): Promise<RangeLink[]> {
    const r = await this.request<RangeLink[] | null>('GET', '/links', { scoped: true });
    return Array.isArray(r) ? r : [];
  }

  addLink(peerRangeID: string, rules: LinkRule[], allowInTesting: boolean): Promise<LinkResult> {
    return this.request('POST', '/links', { scoped: true, json: { peerRangeID, rules, allowInTesting } });
  }

  approveLink(id: string): Promise<LinkResult> {
    return this.request('POST', `/links/${encodeURIComponent(id)}/approve`, { scoped: true });
  }

  removeLink(id: string): Promise<LinkResult> {
    return this.request('DELETE', `/links/${encodeURIComponent(id)}`, { scoped: true });
  }

  testLink(id: string): Promise<{ probes: LinkProbe[]; failed: number }> {
    return this.request('POST', `/links/${encodeURIComponent(id)}/test`, { scoped: true });
  }

  tailscale(): Promise<TailscaleStatus> {
    return this.request('GET', '/range/tailscale', { scoped: true });
  }

  // --- tailnets ------------------------------------------------------------

  tailnets(): Promise<Tailnet[]> {
    return this.request('GET', '/tailnets');
  }

  createTailnet(name: string, shared: boolean): Promise<Tailnet> {
    return this.request('POST', '/tailnets', { json: { name, shared } });
  }

  saveTailnet(t: Tailnet): Promise<Tailnet> {
    return this.request('PUT', `/tailnets/${encodeURIComponent(t.name)}`, { json: { shared: t.shared, rangeIDs: t.rangeIDs, services: t.services } });
  }

  deleteTailnet(name: string): Promise<ResultMessage> {
    return this.request('DELETE', `/tailnets/${encodeURIComponent(name)}`);
  }

  joinTailnet(name: string, service?: string): Promise<{ command: string }> {
    return this.request('POST', `/tailnets/${encodeURIComponent(name)}/join`, { json: { service: service ?? '' } });
  }

  tailnetDevices(name: string): Promise<TailnetDevice[]> {
    return this.request('GET', `/tailnets/${encodeURIComponent(name)}/devices`);
  }

  removeTailnetDevice(name: string, id: string): Promise<ResultMessage> {
    return this.request('DELETE', `/tailnets/${encodeURIComponent(name)}/devices/${encodeURIComponent(id)}`);
  }

  // --- anti-sandbox --------------------------------------------------------

  antisandbox(): Promise<AntiSandbox> {
    return this.request('GET', '/range/antisandbox', { scoped: true });
  }

  enableAntisandbox(json: { machines: string[]; profile?: string; owner: string; organization: string; dropFiles: boolean; browserData: boolean }): Promise<ResultMessage> {
    return this.request('POST', '/range/antisandbox', { scoped: true, json });
  }

  disableAntisandbox(machines: string[]): Promise<ResultMessage> {
    return this.request('POST', '/range/antisandbox/disable', { scoped: true, json: { machines } });
  }

  // --- golden ranges -------------------------------------------------------

  golden(): Promise<GoldenRange[]> {
    return this.request('GET', '/golden');
  }

  createGolden(name: string, description: string): Promise<GoldenRange> {
    return this.request('POST', '/golden', { scoped: true, json: { name, description } });
  }

  applyGolden(name: string): Promise<ResultMessage> {
    return this.request('POST', `/golden/${encodeURIComponent(name)}/apply`, { scoped: true });
  }

  deleteGolden(name: string): Promise<ResultMessage> {
    return this.request('DELETE', `/golden/${encodeURIComponent(name)}`);
  }

  // --- exercises -----------------------------------------------------------

  exercises(): Promise<ExerciseSummary[]> {
    return this.request('GET', '/exercises');
  }

  exercise(name: string): Promise<Exercise> {
    return this.request('GET', `/exercises/${encodeURIComponent(name)}`, { scoped: true });
  }

  submitAnswer(name: string, objective: string, answer: string): Promise<{ correct: boolean; result: string }> {
    return this.request('POST', `/exercises/${encodeURIComponent(name)}/submit`, { scoped: true, json: { objective, answer } });
  }

  revealHint(name: string, objective: string, hint: number): Promise<{ text: string }> {
    return this.request('POST', `/exercises/${encodeURIComponent(name)}/hint`, { scoped: true, json: { objective, hint } });
  }

  scoreboard(name: string): Promise<ExerciseScore[]> {
    return this.request('GET', `/exercises/${encodeURIComponent(name)}/scoreboard`);
  }

  saveExercise(name: string, definition: string): Promise<ResultMessage> {
    return this.request('PUT', `/exercises/${encodeURIComponent(name)}`, { json: { definition } });
  }

  deleteExercise(name: string): Promise<ResultMessage> {
    return this.request('DELETE', `/exercises/${encodeURIComponent(name)}`);
  }

  assignExercise(name: string, rangeIDs: string[]): Promise<ResultMessage> {
    return this.request('POST', `/exercises/${encodeURIComponent(name)}/ranges`, { json: { rangeIDs } });
  }

  // --- limits --------------------------------------------------------------

  quotas(): Promise<QuotaStatus> {
    return this.request('GET', '/user/quotas');
  }

  allUserQuotas(): Promise<UserQuota[]> {
    return this.request('GET', '/user/quotas/all');
  }

  setUserLimits(userID: string, l: Limits): Promise<ResultMessage> {
    return this.request('PUT', '/user/quotas', { json: { userIDs: [userID], quotaRAM: l.ram, quotaCPU: l.cpu, quotaVMs: l.vms, quotaRanges: l.ranges } });
  }

  groupQuotas(): Promise<GroupQuota[]> {
    return this.request('GET', '/groups/quotas');
  }

  setGroupLimits(name: string, l: Limits): Promise<ResultMessage> {
    const json = { groupNames: [name], defaultQuotaRAM: l.ram, defaultQuotaCPU: l.cpu, defaultQuotaVMs: l.vms, defaultQuotaRanges: l.ranges };
    return this.request('PUT', '/groups/quotas', { json });
  }

  autoShutdown(): Promise<AutoShutdown> {
    return this.request('GET', '/range/auto-shutdown', { scoped: true });
  }

  /** "4h", "0" (never) or "" (server default). */
  setAutoShutdown(autoShutdownTimeout: string): Promise<AutoShutdown> {
    return this.request('PUT', '/range/auto-shutdown', { scoped: true, json: { autoShutdownTimeout } });
  }

  schedule(): Promise<Schedule> {
    return this.request('GET', '/range/schedule', { scoped: true });
  }

  /** Times like "08:00"; an empty one is left out. No days: every day. */
  setSchedule(start: string, stop: string, days: string[]): Promise<Schedule> {
    return this.request('PUT', '/range/schedule', { scoped: true, json: { start, stop, days } });
  }

  removeSchedule(): Promise<Schedule> {
    return this.request('DELETE', '/range/schedule', { scoped: true });
  }

  /** With `at`: what setting this end date would delete. It changes nothing. */
  expiry(at?: string): Promise<Expiry> {
    return this.request('GET', '/range/expiry', { scoped: true, query: at ? { at } : undefined });
  }

  /** At this time the server deletes all VMs of the range. */
  setExpiry(at: string): Promise<Expiry> {
    return this.request('PUT', '/range/expiry', { scoped: true, json: { at } });
  }

  removeExpiry(): Promise<Expiry> {
    return this.request('DELETE', '/range/expiry', { scoped: true });
  }

  // --- groups (admin) ------------------------------------------------------

  async groups(): Promise<Group[]> {
    const r = await this.request<Group[] | null>('GET', '/groups');
    return Array.isArray(r) ? r : [];
  }

  createGroup(name: string, description: string): Promise<ResultMessage> {
    return this.request('POST', '/groups', { json: { name, description } });
  }

  deleteGroup(name: string): Promise<ResultMessage> {
    return this.request('DELETE', `/groups/${encodeURIComponent(name)}`);
  }

  async groupMembers(name: string): Promise<GroupMember[]> {
    const r = await this.request<GroupMember[] | null>('GET', `/groups/${encodeURIComponent(name)}/users`);
    return Array.isArray(r) ? r : [];
  }

  addGroupUsers(name: string, userIDs: string[]): Promise<ResultMessage> {
    return this.request('POST', `/groups/${encodeURIComponent(name)}/users`, { json: { userIDs } });
  }

  removeGroupUsers(name: string, userIDs: string[]): Promise<ResultMessage> {
    return this.request('DELETE', `/groups/${encodeURIComponent(name)}/users`, { json: { userIDs } });
  }

  addGroupRanges(name: string, rangeIDs: string[]): Promise<ResultMessage> {
    return this.request('POST', `/groups/${encodeURIComponent(name)}/ranges`, { json: { rangeIDs } });
  }

  // --- VM console ----------------------------------------------------------

  consoleTicket(vmid: number): Promise<ConsoleTicket> {
    return this.request('GET', '/vm/console/ticket', { query: { VMID: vmid } });
  }

  /** Websocket URL for a console ticket. */
  consoleURL(ticket: string, origin: string): string {
    const base = this.settings.baseUrl.replace(/\/+$/, '') || origin;
    return `${base.replace(/^http/, 'ws')}${API_BASE_PATH}/vm/console/view?ticket=${encodeURIComponent(ticket)}`;
  }
}

/** `2027-01-08 18:00` of `2027-01-08T18:00:00+01:00`: the time of the server, not that of the browser. */
export function serverTime(text?: string): string {
  return (text ?? '').slice(0, 16).replace('T', ' ');
}

/** "LAB\\ali" is a user of a domain (or of one machine), "ali@lab.local" is passed as it is. */
export function splitUser(login: string): { user: string; domain?: string } {
  const at = login.indexOf('\\');
  return at < 0 ? { user: login } : { user: login.slice(at + 1), domain: login.slice(0, at) };
}

/** The API takes addresses and names separately. A name can come as "example.com (192.0.2.1)", as the range lists it. */
export function allowTarget(target: string): { ips: string[] } | { domains: string[] } {
  const t = target.trim().replace(/ \(.*\)$/, '');
  return /^[0-9.]+(\/\d+)?$/.test(t) ? { ips: [t] } : { domains: [t.replace(/^https?:\/\//, '').replace(/\/.*$/, '')] };
}

/** One line per item, for actions that can fail for some items only. Throws when nothing worked. */
export function allowSummary(r: AllowResult, done: string): string {
  const ok = r.allowed ?? r.denied ?? r.success ?? [];
  const lines = [...(ok.length ? [`${done}: ${ok.join(', ')}`] : []), ...(r.errors ?? []).map((e) => `${e.item}: ${e.reason}`)];
  if (ok.length === 0 && lines.length > 0) throw new Error(lines.join('\n'));
  return lines.join('\n') || done;
}

/** What an install could not do, one line per item. */
export function installFailures(r: InstallResult): string[] {
  return [
    ...(r.templateResults ?? []),
    ...(r.localAnsibleResults?.roleResults ?? []),
    ...(r.localAnsibleResults?.collectionResults ?? []),
    ...(r.blueprintResults?.ansibleResults ?? []),
    ...(r.ansibleResults ?? []),
  ]
    .filter((i) => !i.ok)
    .map((i) => `${i.name}: ${i.error || i.message || 'failed'}`);
}

/** Parse SRC_VLAN:DST_VLAN[:PROTO[:PORTS]] (same syntax as `lanista range link add`). */
export function parseLinkRule(from: 'a' | 'b', spec: string): LinkRule {
  const [src, dst, proto, ...ports] = spec.trim().split(':');
  if (!src?.trim() || !dst?.trim()) throw new Error(`"${spec}": expected SRC_VLAN:DST_VLAN[:PROTO[:PORTS]], e.g. 10:20:tcp:22`);
  return { from, vlanSrc: src.trim(), vlanDst: dst.trim(), protocol: (proto || 'all').toLowerCase(), ports: ports.join(':') };
}

/** Group VMs by VLAN, read from their range IPs (10.<range>.<vlan>.<octet>). */
export function vmsByVlan(vms: VM[]): { vlan: string; vms: VM[] }[] {
  const m = new Map<string, VM[]>();
  for (const vm of vms) {
    if (vm.isRouter) continue;
    const hit = /^10\.\d+\.(\d+)\.\d+$/.exec(vm.ip ?? '');
    const k = hit ? hit[1] : '?';
    m.set(k, [...(m.get(k) ?? []), vm]);
  }
  return [...m.entries()]
    .map(([vlan, list]) => ({ vlan, vms: list }))
    .sort((x, y) => (Number(x.vlan) || 999) - (Number(y.vlan) || 999));
}

/** Parse KEY=VALUE lines (blank lines and # comments ignored). Throws on malformed lines. */
export function parseVars(text: string): Record<string, string> {
  const out: Record<string, string> = {};
  text.split(/\r?\n/).forEach((raw, i) => {
    const line = raw.trim();
    if (!line || line.startsWith('#')) return;
    const eq = line.indexOf('=');
    if (eq <= 0) throw new Error(`Line ${i + 1}: expected KEY=VALUE`);
    out[line.slice(0, eq).trim()] = line.slice(eq + 1).trim();
  });
  return out;
}
