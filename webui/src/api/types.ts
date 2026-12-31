// Response/request shapes mirrored from lanista-api/dto (requests.go, responses.go).
// Only the fields the UI uses are listed; servers may send more.

export interface VersionResponse {
  version?: string;
  latestVersion?: string;
  latestURL?: string;
  result?: string;
}

export interface VM {
  ID: number;
  proxmoxID: number;
  rangeNumber: number;
  name: string;
  poweredOn: boolean;
  /** In a cluster. */
  node?: string;
  /** Its node is off. */
  offline?: boolean;
  ip?: string;
  isRouter?: boolean;
  cpu: number;
  ram: number;
  osVersion?: string;
}

export interface Range {
  rangeID?: string;
  name?: string;
  rangeNumber: number;
  rangeState?: string;
  description?: string;
  purpose?: string;
  lastDeployment: string;
  testingEnabled: boolean;
  numberOfVMs: number;
  allowedIPs?: string[];
  allowedDomains?: string[];
  VMs: VM[] | null;
  schedule?: Schedule;
  expiry?: Expiry;
}

export interface AccessibleRange {
  rangeNumber?: number;
  rangeID?: string;
  accessType?: string;
}

export interface User {
  name: string;
  userID: string;
  userNumber?: number;
  dateCreated?: string;
  dateLastActive?: string;
  isAdmin: boolean;
  proxmoxUsername?: string;
}

export interface AddUserRequest {
  userID: string;
  name: string;
  email: string;
  password: string;
  isAdmin: boolean;
}

export interface AddUserResponse extends User {
  apiKey?: string;
}

export interface LogChunk {
  result: string;
  cursor: number;
}

export interface Template {
  name: string;
  built: boolean;
  /** Added by this user, so it can be deleted for good. */
  own?: boolean;
  status?: string;
  os?: string;
}

export interface TemplateStatus {
  user?: string;
  template?: string;
}

export interface BuildTemplatesRequest {
  templates: string[];
  parallel?: number;
  /** lanista-ext: per-build packer variables. Only sent when non-empty. */
  vars?: Record<string, string>;
}

export interface DeployRequest {
  tags?: string;
  force?: boolean;
  only_roles?: string[];
  limit?: string;
  /** VMs to leave alone. */
  exclude?: string[];
}

export interface Snapshot {
  name: string;
  includesRAM?: boolean;
  description?: string;
  snaptime?: number;
  parent?: string;
  vmid: number;
  vmname?: string;
}

export interface VMError {
  vmid?: number;
  vmname?: string;
  error?: string;
}

export interface SnapshotList {
  snapshots?: Snapshot[];
  errors?: VMError[];
}

export interface SnapshotResult {
  success?: number[];
  errors?: VMError[];
}

export interface SnapshotCreateRequest {
  name: string;
  description?: string;
  vmids?: number[];
  includeRAM?: boolean;
}

export interface ResultMessage {
  result?: string;
}

// --- lanista features ------------------------------------------------------

export interface LinkRule {
  from: 'a' | 'b';
  vlanSrc: string;
  vlanDst: string;
  protocol?: string;
  ports?: string;
}

export interface RangeLink {
  id: string;
  rangeA: string;
  rangeB: string;
  rangeANumber: number;
  rangeBNumber: number;
  rules: LinkRule[] | null;
  allowInTesting: boolean;
  approvedA: boolean;
  approvedB: boolean;
  status: string;
  description?: string;
}

export interface LinkResult {
  link?: RangeLink;
  result?: string;
  apply?: string[];
}

export interface QuotaStatus {
  limitRAM: number;
  limitCPU: number;
  limitVMs: number;
  limitRanges: number;
  usedRAM: number;
  usedCPU: number;
  usedVMs: number;
  usedRanges: number;
}

/** When Lanista turns the VMs on and off by itself. The times are those of the server, `2027-01-04T08:00:00+01:00`. */
export interface Schedule {
  start: string;
  stop: string;
  days: string[];
  nextStart?: string;
  nextStop?: string;
  timeZone: string;
  message: string;
}

/** When Lanista deletes the VMs by itself. */
export interface Expiry {
  /** Empty: never. */
  expiresAt: string;
  timeZone: string;
  /** Within 24 hours. */
  soon: boolean;
  /** Why the VMs could not be deleted. */
  error?: string;
  vms?: string[];
  message: string;
}

export interface AutoShutdown {
  autoShutdownTimeout: { serverDefault: string; rangeOverride: string; effective: string };
}

export interface Group {
  name: string;
  description?: string;
  numMembers: number;
  numManagers: number;
  numRanges: number;
}

export interface GroupMember {
  name?: string;
  userID?: string;
  role?: string;
}

export interface ConsoleTicket {
  ticket: string;
  password: string;
}

export interface RangePlan {
  rangeID: string;
  vms: { name: string; action: 'create' | 'configure' | 'leftover'; ip?: string; template?: string; notes?: string[] }[];
  summary: Record<string, number>;
  problems: string[];
  warnings: string[];
}

export interface LinkProbe {
  from: string;
  to: string;
  protocol: string;
  port?: number;
  expected: string;
  got: string;
  ok: boolean;
  note?: string;
}

export interface TailscaleStatus {
  configured: boolean;
  state: string;
  hostName?: string;
  ips: string[];
  advertisedRoutes: string[];
  approvedRoutes: string[];
  exitNode: boolean;
  health: string[];
}

export interface GoldenRange {
  name: string;
  description: string;
  sourceRange: string;
  status: string;
  error?: string;
  warnings: string[];
  vms: { vm: string; template: string }[];
  createdBy: string;
}

export interface HiddenMachine {
  name: string;
  proxmoxID: number;
  state: string;
  step: string;
  error: string;
  profile: string;
  remaining: string[];
  notes: string[];
}

export interface AntiSandbox {
  machines: HiddenMachine[];
  profiles: { name: string; description: string }[];
}

export interface ExerciseSummary {
  name: string;
  title: string;
  description?: string;
  objectives: number;
  points: number;
  ranges: string[];
}

export interface Exercise {
  name: string;
  title: string;
  description?: string;
  rangeID: string;
  points: number;
  solved: number;
  objectives: {
    id: string;
    title: string;
    description?: string;
    category?: string;
    points: number;
    solved: boolean;
    solvedBy?: string;
    hints: { cost: number; text?: string }[];
  }[];
}

export interface ExerciseScore {
  rank: number;
  rangeID: string;
  points: number;
  solved: number;
  lastSolve?: string;
}

export interface TailnetService {
  name: string;
  protocol: string;
  ports: string;
  allowInTesting: boolean;
}

export interface Tailnet {
  name: string;
  url: string;
  shared: boolean;
  rangeIDs: string[];
  services: TailnetService[];
}

export interface TailnetDevice {
  id: string;
  name: string;
  kind: string;
  owner: string;
  ips: string[];
  online: boolean;
  routes: string[];
}

export interface ConnectLogin {
  user: string;
  /** Empty: log in with the range's SSH key. */
  password: string;
}

export interface ConnectMachine {
  name: string;
  proxmoxID: number;
  ip: string;
  poweredOn: boolean;
  os: string;
  logins: ConnectLogin[];
  ssh: string;
  rdpFile: string;
}

export interface ConnectInfo {
  rangeID: string;
  network: string;
  tailnet: string;
  usesKeys: boolean;
  machines: ConnectMachine[];
}

/** The optional Git server. */
export interface GitStatus {
  state: 'absent' | 'deploying' | 'running' | 'unreachable' | 'failed';
  version: string;
  /** A newer patch, when there is one. Only admins see it. */
  newVersion?: string;
  error: string;
  url: string;
  /** The name of the user's account there. */
  account: string;
  lastSync: string;
  accounts: number;
  /** How many groups there are. */
  groups: number;
}

export interface GuacamoleSettings {
  fileTransfer: boolean;
  clipboard: boolean;
  sharing: boolean;
  recording: boolean;
  recordingDays: number;
}

export interface GuacamoleStatus {
  state: 'absent' | 'deploying' | 'running' | 'unreachable' | 'failed';
  version: string;
  error: string;
  lastSync: string;
  connections: number;
  settings: GuacamoleSettings;
}

export interface CreateRangeRequest {
  rangeID: string;
  name: string;
  description?: string;
  userID?: string[];
  blueprintID?: string;
}

export interface RangeUser {
  userID: string;
  name?: string;
  accessType?: string;
}

/** What worked and what did not, for calls that act on several items. */
export interface AllowResult {
  allowed?: string[];
  denied?: string[];
  success?: string[];
  errors?: { item?: string; reason?: string }[];
}

export interface Blueprint {
  blueprintID: string;
  name: string;
  description?: string;
  ownerUserID: string;
  sharedUsers?: string[];
  sharedGroups?: string[];
  accessType?: string;
  sourceID?: string;
}

export interface BlueprintDetail {
  templateStatus: { name: string; built: boolean }[] | null;
  roleStatus: { name: string; installed: boolean; subscription: boolean }[] | null;
  lastInstallError?: string;
}

export interface Source {
  sourceID: string;
  name: string;
  description?: string;
  type: string;
  url?: string;
  ref?: string;
  ownerUserID: string;
  lastSyncedAt?: string;
  lastSyncError?: string;
}

export interface SourceCatalog {
  blueprints: {
    items: { id: string; name: string; description?: string; version: string; state: string; requiredTemplates?: string[] }[];
  };
}

export interface InstallItem {
  name: string;
  ok: boolean;
  error?: string;
  message?: string;
}

export interface InstallResult {
  templateResults?: InstallItem[] | null;
  localAnsibleResults?: { roleResults: InstallItem[] | null; collectionResults: InstallItem[] | null };
  blueprintResults?: { ansibleResults: InstallItem[] | null };
  ansibleResults?: InstallItem[] | null;
}

export interface AnsibleItem {
  name: string;
  version?: string;
  type: 'role' | 'collection';
  /** Installed for every user. */
  global?: boolean;
  /** Lanista needs it, so it cannot be removed. */
  core?: boolean;
}

export interface UserQuota extends QuotaStatus {
  userID: string;
  name: string;
  /** Where the limit comes from: U the user's own, G a group, S the server default, empty: no limit. */
  sourceRAM: string;
  sourceCPU: string;
  sourceVMs: string;
  sourceRanges: string;
}

export interface GroupQuota {
  name: string;
  defaultQuotaRAM: number;
  defaultQuotaCPU: number;
  defaultQuotaVMs: number;
  defaultQuotaRanges: number;
}

/** 0 means: no limit of its own. */
export interface Limits {
  ram: number;
  cpu: number;
  vms: number;
  ranges: number;
}

export interface ISO {
  volid: string;
  name: string;
  size: number;
}

/** An earlier deploy or template build. */
export interface LogEntry {
  id: string;
  template?: string;
  status: string;
  start?: string;
  end?: string;
  created: string;
}

export interface ClusterNode {
  name: string;
  online: boolean;
  /** Lanista runs on it. */
  lanista: boolean;
  cpus: number;
  cpuPercent: number;
  ram: number;
  ramUsed: number;
  vms: number;
}

export interface Cluster {
  /** false on a single server. */
  cluster: boolean;
  nodes: ClusterNode[];
}

export interface Alerts {
  alerts: { id: string; text: string; problem: boolean }[];
  /** `node` is empty for the disks of the server and for shared storages. Sizes are in bytes. */
  disks: { name: string; node: string; used: number; total: number; percent: number }[];
  /** 0: there are no alerts about disks. */
  diskWarningPercent: number;
  addresses: { id: string; service: string; to: string }[];
}

export interface Activity {
  id: number;
  time: string;
  user: string;
  /** Whom an admin acted for, if not for themselves. */
  forUser: string;
  action: string;
  range: string;
  details: string;
}

export interface Backups {
  daily: boolean;
  directory: string;
  keep: number;
  lastTime: string;
  lastFile: string;
  lastSize: number;
  sameDisk: boolean;
  /** The last one is older than two days. */
  late: boolean;
  error: string;
}

export interface ClusterCheck {
  ok: boolean;
  items: { name: string; ok: boolean; message: string; fix: string }[];
}

/** A link with which people make their own account. */
export interface Invite {
  id: string;
  name: string;
  group: string;
  /** 0: no limit. */
  maxUses: number;
  used: number;
  /** Empty: never. */
  expiresAt: string;
  /** Neither expired nor used up. */
  valid: boolean;
  /** An admin has to approve each account. */
  approve: boolean;
  quotaRAM: number;
  quotaCPU: number;
  quotaVMs: number;
  quotaRanges: number;
  createdBy: string;
  created: string;
  token: string;
  /** With the address of the server in its network. */
  link: string;
}

export interface NewInvite {
  name: string;
  group: string;
  maxUses: number;
  /** Like 7d. Empty: it stays valid. */
  expiresIn: string;
  approve: boolean;
  quotaRAM: number;
  quotaCPU: number;
  quotaVMs: number;
  quotaRanges: number;
}

/** approved: Lanista is making the account. */
export type SignupState = 'waiting' | 'approved' | 'done' | 'failed' | 'rejected';

/** Somebody who used an invite link. */
export interface Signup {
  userID: string;
  name: string;
  state: SignupState;
  error: string;
  invite: string;
  group: string;
  created: string;
}

export interface Diagnostics {
  cpu: { model: string; cores: number };
  pveperf: { buffered_reads: string; average_seek_time: string; fsyncs_per_second: number; dns_ext: string };
}
