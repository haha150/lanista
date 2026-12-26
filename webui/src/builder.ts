// Edits a range config for the Builder page. Every edit takes the config text and returns new text: the text stays
// the only truth, and settings and comments the builder doesn't know are kept.
// `lanista range config add-vm` does the same (lanista-client/cmd/lanista_config_vm.go): keep the defaults equal.
import { Document, isMap, isSeq, parseDocument, type YAMLMap, type YAMLSeq } from 'yaml';

export type OS = 'windows' | 'linux' | 'macos';
export type DomainRole = 'primary-dc' | 'alt-dc' | 'member';
export type Traffic = 'ACCEPT' | 'REJECT' | 'DROP';

export interface BuilderVM {
  vmName: string;
  hostname: string;
  template: string;
  vlan: number;
  octet: number;
  ram: number;
  cpus: number;
  /** The node of the cluster it should go to. Empty: the one with the most free resources. */
  node: string;
  os: OS;
  domain?: { fqdn: string; role: DomainRole };
  packages: string[];
  office?: number;
  visualStudio?: number;
  roles: string[];
  /** The settings for the roles, as YAML. */
  roleVars: string;
}

export interface BuilderRange {
  vms: BuilderVM[];
  betweenNetworks: Traffic;
  internet: Traffic;
  rules: number;
  router: { ram: number; cpus: number; template: string; node: string };
}

/** What a deploy uses when the config says nothing about the router (range-management/lanista.yml). */
export const ROUTER = { ram: 2, cpus: 2, template: 'debian-13-x64-server-template' };

const PREFIX = /^\{\{\s*range_id\s*\}\}-/;
const FIRST_VLAN = 10;
const MAX_VLAN = 255;
const MAX_OCTET = 253;

function open(text: string): Document {
  const doc = parseDocument(text);
  if (doc.errors.length > 0) throw new Error(doc.errors[0].message);
  if (doc.contents === null) doc.contents = doc.createNode({}) as never;
  if (!isMap(doc.contents)) throw new Error('The config is not a list of settings.');
  const list = doc.get('lanista');
  if (list === undefined || list === null) doc.set('lanista', doc.createNode([]));
  else if (!isSeq(list) || !list.items.every((i) => isMap(i))) throw new Error('"lanista" is not a list of VMs.');
  return doc as Document;
}

const print = (doc: Document) => doc.toString({ lineWidth: 0 });
const vmList = (doc: Document) => doc.get('lanista') as YAMLSeq<YAMLMap>;

function vmAt(doc: Document, index: number): YAMLMap {
  const vm = vmList(doc).items[index];
  if (!vm) throw new Error('This VM is no longer in the config.');
  return vm;
}

const strings = (v: unknown): string[] => (Array.isArray(v) ? v.map(String) : []);
const roleName = (r: unknown): string => (r && typeof r === 'object' ? String((r as { name?: unknown }).name ?? '') : String(r));

function yamlOf(node: unknown): string {
  if (!isMap(node) || node.items.length === 0) return '';
  const doc = new Document();
  doc.contents = node.clone() as never;
  return print(doc);
}

export function readRange(text: string): BuilderRange {
  const doc = open(text);
  const js = doc.toJS() as { lanista: Record<string, any>[]; network?: Record<string, any>; router?: Record<string, any> };
  return {
    vms: js.lanista.map((v, i) => {
      const os: OS = v.macos ? 'macos' : v.linux ? 'linux' : 'windows';
      return {
        vmName: String(v.vm_name ?? ''),
        hostname: String(v.hostname ?? ''),
        template: String(v.template ?? ''),
        vlan: Number(v.vlan),
        octet: Number(v.ip_last_octet),
        ram: Number(v.ram_gb),
        cpus: Number(v.cpus),
        node: String(v.target_node ?? ''),
        os,
        domain: v.domain ? { fqdn: String(v.domain.fqdn ?? ''), role: v.domain.role } : undefined,
        packages: strings(os === 'windows' ? v.windows?.chocolatey_packages : v.linux?.packages),
        office: v.windows?.office_version,
        visualStudio: v.windows?.visual_studio_version,
        roles: Array.isArray(v.roles) ? v.roles.map(roleName) : [],
        roleVars: yamlOf(vmList(doc).items[i].get('role_vars')),
      };
    }),
    betweenNetworks: js.network?.inter_vlan_default ?? 'ACCEPT',
    internet: js.network?.external_default ?? 'ACCEPT',
    rules: Array.isArray(js.network?.rules) ? js.network.rules.length : 0,
    router: {
      ram: Number(js.router?.ram_gb ?? ROUTER.ram),
      cpus: Number(js.router?.cpus ?? ROUTER.cpus),
      template: String(js.router?.template ?? ROUTER.template),
      node: String(js.router?.target_node ?? ''),
    },
  };
}

/** The name without the range ID, which every new VM gets in front. */
export const shortName = (vmName: string): string => vmName.replace(PREFIX, '');
export const fullName = (vmName: string, rangeID: string): string => vmName.replace(/\{\{\s*range_id\s*\}\}/g, rangeID);
export const isServer = (template: string): boolean => /^win.*server|^win20\d\d/.test(template);

/** win2022-server-x64-standard-template -> "Windows Server 2022 Standard" */
export function templateLabel(name: string): string {
  const base = name.replace(/-template$/, '');
  const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
  let m = /^win(20\d\d)-server-x64(?:-(.+))?$/.exec(base);
  if (m) return `Windows Server ${m[1]}${m[2] ? ` ${m[2].split('-').map(cap).join(' ')}` : ''}`;
  m = /^win(\d\d)-(\d\dh\d)-x64-(.+?)(-full)?$/.exec(base);
  if (m) return `Windows ${m[1]} ${m[3].split('-').map(cap).join(' ')} (${m[2].toUpperCase()})`;
  m = /^debian-(\d+)-x64-(.+)$/.exec(base);
  if (m) return `Debian ${m[1]} ${cap(m[2])}`;
  if (base === 'kali-x64-desktop') return 'Kali Linux';
  return base;
}

function baseName(template: string): string {
  if (isServer(template)) return 'srv';
  const m = /^(win\d+|kali|[a-z]+)/.exec(template);
  return m ? m[1] : 'vm';
}

export function defaultSpecs(template: string, os: OS): { ram: number; cpus: number } {
  if (os === 'linux' && !/desktop|kali/.test(template)) return { ram: 2, cpus: 2 };
  return { ram: 8, cpus: 4 };
}

function freeOctet(vms: BuilderVM[], vlan: number): number {
  const used = new Set(vms.filter((v) => v.vlan === vlan).map((v) => v.octet));
  for (let i = 11; i <= MAX_OCTET; i++) if (!used.has(i)) return i;
  for (let i = 1; i < 11; i++) if (!used.has(i)) return i;
  throw new Error(`Network ${vlan} is full.`);
}

export function freeVlan(used: number[]): number {
  for (let v = FIRST_VLAN; v <= MAX_VLAN; v += 10) if (!used.includes(v)) return v;
  for (let v = 2; v <= MAX_VLAN; v++) if (!used.includes(v)) return v;
  throw new Error('All networks are used.');
}

function setOS(doc: Document, vm: YAMLMap, os: OS) {
  const has = vm.has('macos') ? 'macos' : vm.has('linux') ? 'linux' : vm.has('windows') ? 'windows' : undefined;
  if (has === os) return;
  for (const k of ['windows', 'linux', 'macos']) vm.delete(k);
  if (os !== 'windows') vm.delete('domain');
  vm.set(os, os === 'windows' ? doc.createNode({ sysprep: false }) : true);
}

export function addVM(text: string, template: string, os: OS, vlan: number): string {
  const doc = open(text);
  const { vms } = readRange(text);
  const names = new Set(vms.flatMap((v) => [shortName(v.vmName), shortName(v.hostname)]));
  const base = baseName(template);
  let n = 1;
  while (names.has(`${base}${base === 'kali' && n === 1 ? '' : `-${n}`}`)) n++;
  const name = `{{ range_id }}-${base}${base === 'kali' && n === 1 ? '' : `-${n}`}`;
  const { ram, cpus } = defaultSpecs(template, os);
  const vm = doc.createNode({ vm_name: name, hostname: name, template, vlan, ip_last_octet: freeOctet(vms, vlan), ram_gb: ram, cpus }) as YAMLMap;
  setOS(doc, vm, os);
  const list = vmList(doc);
  list.flow = false;
  list.add(vm);
  return print(doc);
}

export function removeVM(text: string, index: number): string {
  const doc = open(text);
  vmAt(doc, index);
  vmList(doc).items.splice(index, 1);
  return print(doc);
}

/** Puts a VM on another network. It keeps the end of its address if that is free there. */
export function moveVM(text: string, index: number, vlan: number): string {
  const doc = open(text);
  const vm = vmAt(doc, index);
  const others = readRange(text).vms.filter((_, i) => i !== index);
  const octet = Number(vm.get('ip_last_octet'));
  vm.set('vlan', vlan);
  if (others.some((v) => v.vlan === vlan && v.octet === octet)) vm.set('ip_last_octet', freeOctet(others, vlan));
  return print(doc);
}

export interface VMChange {
  /** Without the range ID in front, if the VM has it now. */
  name?: string;
  template?: { name: string; os: OS };
  octet?: number;
  ram?: number;
  cpus?: number;
  /** Empty removes it. */
  node?: string;
  domain?: { fqdn: string; role: DomainRole } | null;
  packages?: string[];
  office?: number | null;
  visualStudio?: number | null;
  roles?: string[];
  /** YAML. Empty removes them. */
  roleVars?: string;
}

export function changeVM(text: string, index: number, c: VMChange): string {
  const doc = open(text);
  const vm = vmAt(doc, index);
  if (c.name !== undefined) rename(doc, vm, c.name);
  if (c.template) {
    vm.set('template', c.template.name);
    setOS(doc, vm, c.template.os);
  }
  if (c.octet !== undefined) vm.set('ip_last_octet', c.octet);
  if (c.cpus !== undefined) vm.set('cpus', c.cpus);
  if (c.ram !== undefined) vm.set('ram_gb', c.ram);
  if (c.node) vm.set('target_node', c.node);
  else if (c.node === '') vm.delete('target_node');
  if (c.domain === null) vm.delete('domain');
  else if (c.domain) {
    if (!isMap(vm.get('domain'))) vm.set('domain', doc.createNode({}));
    vm.setIn(['domain', 'fqdn'], c.domain.fqdn);
    vm.setIn(['domain', 'role'], c.domain.role);
  }
  // Only a primary domain controller may have GPOs.
  if (c.domain !== undefined && c.domain?.role !== 'primary-dc' && isMap(vm.get('windows'))) vm.deleteIn(['windows', 'gpos']);
  if (c.packages) setPackages(doc, vm, c.packages);
  if (c.office !== undefined) setWindows(doc, vm, c.office === null ? { office_version: null, office_arch: null } : { office_version: c.office, office_arch: '64bit' });
  if (c.visualStudio !== undefined) setWindows(doc, vm, { visual_studio_version: c.visualStudio });
  if (c.roles) setRoles(doc, vm, c.roles);
  if (c.roleVars !== undefined) setRoleVars(vm, c.roleVars);
  return print(doc);
}

function rename(doc: Document, vm: YAMLMap, name: string) {
  const old = String(vm.get('vm_name'));
  const next = (PREFIX.exec(old)?.[0] ?? '') + name;
  if (vm.get('hostname') === old) vm.set('hostname', next);
  vm.set('vm_name', next);
  // Roles of other VMs can wait for a role on this one.
  for (const other of vmList(doc).items) {
    const roles = other.get('roles');
    if (!isSeq(roles)) continue;
    for (const role of roles.items) {
      const waits = isMap(role) ? role.get('depends_on') : undefined;
      if (isSeq(waits)) for (const w of waits.items) if (isMap(w) && w.get('vm_name') === old) w.set('vm_name', next);
    }
  }
}

function setWindows(doc: Document, vm: YAMLMap, values: Record<string, unknown>) {
  if (!isMap(vm.get('windows'))) vm.set('windows', doc.createNode({ sysprep: false }));
  for (const [k, v] of Object.entries(values)) {
    if (v === null) vm.deleteIn(['windows', k]);
    else vm.setIn(['windows', k], v);
  }
  const win = vm.get('windows');
  if (isMap(win) && win.items.length === 0) win.set('sysprep', false);
}

function setPackages(doc: Document, vm: YAMLMap, packages: string[]) {
  const value = packages.length ? doc.createNode(packages) : null;
  if (vm.has('windows')) return setWindows(doc, vm, { chocolatey_packages: value });
  if (!vm.has('linux')) return;
  if (!value) {
    if (isMap(vm.get('linux'))) vm.deleteIn(['linux', 'packages']);
    const linux = vm.get('linux');
    if (isMap(linux) && linux.items.length === 0) vm.set('linux', true);
  } else if (isMap(vm.get('linux'))) vm.setIn(['linux', 'packages'], value);
  else vm.set('linux', doc.createNode({ packages }));
}

function setRoles(doc: Document, vm: YAMLMap, names: string[]) {
  if (names.length === 0) {
    vm.delete('roles');
    return;
  }
  const old = vm.get('roles');
  const seq = doc.createNode([]) as YAMLSeq;
  // Keep existing entries as they are: they can have a depends_on.
  const items = isSeq(old) ? old.items : [];
  const nameOf = (i: unknown) => (isMap(i) ? String(i.get('name')) : String((i as { value?: unknown })?.value ?? i));
  seq.items = names.map((n) => items.find((i) => nameOf(i) === n) ?? doc.createNode(n));
  vm.set('roles', seq);
}

function setRoleVars(vm: YAMLMap, text: string) {
  if (!text.trim()) {
    vm.delete('role_vars');
    return;
  }
  const vars = parseDocument(text);
  if (vars.errors.length > 0) throw new Error(`Role settings: ${vars.errors[0].message}`);
  if (!isMap(vars.contents)) throw new Error('Role settings: write one "name: value" on each line, with a space after the colon.');
  vm.set('role_vars', vars.contents);
}

export function setTraffic(text: string, key: 'betweenNetworks' | 'internet', value: Traffic): string {
  const doc = open(text);
  if (!isMap(doc.get('network'))) doc.set('network', doc.createNode({}));
  doc.setIn(['network', key === 'internet' ? 'external_default' : 'inter_vlan_default'], value);
  return print(doc);
}

export function changeRouter(text: string, c: { ram?: number; cpus?: number; node?: string }): string {
  const doc = open(text);
  if (!isMap(doc.get('router'))) doc.set('router', doc.createNode({}));
  if (c.cpus !== undefined) doc.setIn(['router', 'cpus'], c.cpus);
  if (c.ram !== undefined) doc.setIn(['router', 'ram_gb'], c.ram);
  if (c.node) doc.setIn(['router', 'target_node'], c.node);
  else if (c.node === '') doc.deleteIn(['router', 'target_node']);
  return print(doc);
}

const NAME = /^[A-Za-z0-9][A-Za-z0-9.-]{0,62}$/;

/** Mistakes to show while building. The server checks everything again on save. */
export function findProblems(range: BuilderRange, rangeID: string, built: string[]): string[] {
  const out: string[] = [];
  const names = new Map<string, number>();
  const addresses = new Map<string, string>();
  const windowsNames = new Map<string, string>();
  for (const v of range.vms) {
    const name = fullName(v.vmName, rangeID);
    if (!NAME.test(name)) out.push(`${name}: the name can only have letters, digits, dots and dashes.`);
    names.set(name.toLowerCase(), (names.get(name.toLowerCase()) ?? 0) + 1);
    if (names.get(name.toLowerCase()) === 2) out.push(`Two VMs are called ${name}.`);
    const address = `${v.vlan}.${v.octet}`;
    if (addresses.has(address)) out.push(`${name} and ${addresses.get(address)} have the same address.`);
    addresses.set(address, name);
    if (!Number.isInteger(v.octet) || v.octet < 1 || v.octet > MAX_OCTET) out.push(`${name}: the address must end in 1 to ${MAX_OCTET}.`);
    if (!Number.isInteger(v.vlan) || v.vlan < 2 || v.vlan > MAX_VLAN) out.push(`${name}: the network must be 2 to ${MAX_VLAN}.`);
    if (!Number.isInteger(v.cpus) || v.cpus < 1) out.push(`${name}: needs at least 1 CPU.`);
    if (!(v.ram >= 1)) out.push(`${name}: needs at least 1 GB RAM.`);
    if (!built.includes(v.template)) out.push(`${name}: the template ${v.template} is not built yet.`);
    if (!v.domain) continue;
    if (!/^[a-z0-9-]+(\.[a-z0-9-]+)+$/i.test(v.domain.fqdn)) out.push(`${name}: the domain needs a name like corp.lab.`);
    const win = `${v.domain.fqdn} ${fullName(v.hostname, rangeID).slice(0, 15)}`.toLowerCase();
    if (windowsNames.has(win)) {
      out.push(`${name} and ${windowsNames.get(win)} have the same Windows name: Windows only uses the first 15 letters.`);
    }
    windowsNames.set(win, name);
  }
  for (const fqdn of new Set(range.vms.flatMap((v) => (v.domain ? [v.domain.fqdn] : [])))) {
    const dcs = range.vms.filter((v) => v.domain?.fqdn === fqdn && v.domain.role === 'primary-dc').length;
    if (dcs === 0) out.push(`The domain ${fqdn} has no domain controller.`);
    if (dcs > 1) out.push(`The domain ${fqdn} has ${dcs} first domain controllers. Make the others additional ones.`);
  }
  return out;
}
