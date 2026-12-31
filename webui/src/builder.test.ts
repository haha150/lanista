import { describe, expect, it } from 'vitest';
import {
  addVM, changeRouter, changeVM, findProblems, freeVlan, isServer, moveRule, moveVM, readRange, removeRule, removeVM, ruleHint, ruleText, setRule, setTraffic, templateLabel,
  type Rule,
} from './builder';

const SRV = 'win2022-server-x64-standard-template';
const WIN11 = 'win11-25h2-x64-pro-template';
const DEB = 'debian-13-x64-server-template';

const OWN = `# my range
lanista:
  - vm_name: "{{ range_id }}-dc" # the boss
    hostname: "{{ range_id }}-DC01"
    template: ${SRV}
    vlan: 10
    ip_last_octet: 11
    ram_gb: 8
    ram_min_gb: 2
    cpus: 4
    windows:
      gpos: [disable_defender]
    domain:
      fqdn: corp.lab
      role: primary-dc
    roles:
      - name: org.sql
        depends_on:
          - vm_name: "{{ range_id }}-web"
            role: org.web
  - vm_name: "{{ range_id }}-web"
    hostname: "{{ range_id }}-web"
    template: ${DEB}
    vlan: 20
    ip_last_octet: 11
    ram_gb: 2
    cpus: 2
    linux: true
    role_vars:
      port: 80

network:
  rules: # keep
    - {name: a, vlan_src: 10, vlan_dst: 20, protocol: tcp, ports: 80, action: ACCEPT}
`;

describe('range builder', () => {
  it('starts from an empty config', () => {
    for (const empty of ['', 'lanista: []\n', 'lanista:\n', '# note\n']) {
      let text = addVM(empty, SRV, 'windows', 10);
      text = addVM(text, WIN11, 'windows', 10);
      text = addVM(text, WIN11, 'windows', 10);
      text = addVM(text, 'kali-x64-desktop-template', 'linux', 20);
      text = addVM(text, DEB, 'linux', 20);
      expect(text).toContain('\n  - vm_name: "{{ range_id }}-srv-1"\n');
      const { vms } = readRange(text);
      expect(vms.map((v) => v.vmName.slice(15))).toEqual(['srv-1', 'win11-1', 'win11-2', 'kali', 'debian-1']);
      expect(vms.map((v) => `${v.vlan}.${v.octet} ${v.os} ${v.cpus}/${v.ram}`)).toEqual([
        '10.11 windows 4/8', '10.12 windows 4/8', '10.13 windows 4/8', '20.11 linux 4/8', '20.12 linux 2/2',
      ]);
      expect(findProblems(readRange(text), 'JD', [SRV, WIN11, DEB, 'kali-x64-desktop-template'])).toEqual([]);
    }
  });

  it('chooses the node of a cluster', () => {
    let text = changeVM(OWN, 0, { node: 'pve2' });
    text = changeRouter(text, { node: 'pve3' });
    expect(readRange(text).vms[0].node).toBe('pve2');
    expect(readRange(text).router.node).toBe('pve3');
    text = changeRouter(changeVM(text, 0, { node: '' }), { node: '' });
    expect(text).not.toContain('target_node');
  });

  it('keeps comments and settings it does not know', () => {
    let text = moveVM(OWN, 1, 30);
    text = changeVM(text, 0, { cpus: 6 });
    text = setTraffic(text, 'betweenNetworks', 'REJECT');
    for (const s of ['# my range', '# the boss', 'ram_min_gb: 2', 'port: 80', '# keep', 'vlan_dst: 20', 'cpus: 6', 'vlan: 30', 'inter_vlan_default: REJECT']) {
      expect(text).toContain(s);
    }
    expect(readRange(text).rules).toHaveLength(1);
  });

  it('changes the address only when it is taken on the new network', () => {
    expect(readRange(moveVM(OWN, 1, 30)).vms[1]).toMatchObject({ vlan: 30, octet: 11 });
    expect(readRange(moveVM(OWN, 1, 10)).vms[1]).toMatchObject({ vlan: 10, octet: 12 });
    expect(readRange(moveVM(OWN, 1, 20)).vms[1]).toMatchObject({ vlan: 20, octet: 11 });
  });

  it('renames a VM and what waits for it', () => {
    const text = changeVM(OWN, 1, { name: 'www' });
    expect(readRange(text).vms[1]).toMatchObject({ vmName: '{{ range_id }}-www', hostname: '{{ range_id }}-www' });
    expect(text).not.toContain('-web"');
    // a hostname of its own stays
    expect(readRange(changeVM(OWN, 0, { name: 'dc2' })).vms[0].hostname).toBe('{{ range_id }}-DC01');
  });

  it('sets domain, software and roles', () => {
    let text = changeVM(OWN, 0, { domain: { fqdn: 'corp.lab', role: 'member' } });
    expect(text).not.toContain('gpos');
    text = changeVM(text, 0, { packages: ['firefox'], office: 2021, visualStudio: 2022, roles: ['org.sql', 'org.new'] });
    expect(readRange(text).vms[0]).toMatchObject({ packages: ['firefox'], office: 2021, visualStudio: 2022, roles: ['org.sql', 'org.new'] });
    expect(text).toContain('depends_on');
    text = changeVM(text, 0, { packages: [], office: null, visualStudio: null, roles: [], domain: null });
    expect(readRange(text).vms[0]).toMatchObject({ os: 'windows', packages: [], office: undefined, roles: [], domain: undefined });
    expect(text).not.toContain('office_arch');
    text = changeVM(text, 1, { packages: ['nginx'] });
    expect(readRange(text).vms[1]).toMatchObject({ os: 'linux', packages: ['nginx'] });
    expect(changeVM(text, 1, { packages: [] })).toContain('linux: true');
  });

  it('switches the system with the template', () => {
    const text = changeVM(OWN, 0, { template: { name: DEB, os: 'linux' } });
    expect(readRange(text).vms[0]).toMatchObject({ os: 'linux', domain: undefined });
    expect(text).not.toContain('windows:');
    expect(readRange(changeVM(OWN, 0, { template: { name: WIN11, os: 'windows' } })).vms[0].domain?.fqdn).toBe('corp.lab');
  });

  it('changes the router', () => {
    expect(readRange(OWN).router).toEqual({ ram: 2, cpus: 2, template: DEB, node: '' });
    let text = changeRouter(OWN, { cpus: 4 });
    expect(text).toContain('router:\n  cpus: 4\n');
    expect(text).not.toContain('router:\n  cpus: 4\n  ram_gb');
    text = changeRouter(`${text}  roles: [org.vpn]\n`, { ram: 3 });
    expect(text).toContain('org.vpn');
    expect(readRange(text).router).toMatchObject({ ram: 3, cpus: 4 });
  });

  it('finds mistakes', () => {
    const built = [SRV, WIN11, DEB];
    expect(findProblems(readRange(OWN), 'JD', built)).toEqual([]);
    expect(findProblems(readRange(OWN), 'JD', [SRV])[0]).toContain('not built');
    expect(findProblems(readRange(removeVM(changeVM(OWN, 1, { name: 'bad name' }), 0)), 'JD', built)[0]).toContain('letters');
    expect(findProblems(readRange(changeVM(OWN, 1, { name: 'dc' })), 'JD', built)[0]).toContain('Two VMs');
    expect(findProblems(readRange(changeVM(OWN, 0, { domain: { fqdn: 'corp.lab', role: 'member' } })), 'JD', built)[0]).toContain('no domain controller');
  });

  it('refuses text it cannot read', () => {
    expect(() => readRange('lanista: [')).toThrow();
    expect(() => readRange('lanista: 5')).toThrow('not a list');
  });

  it('names templates and networks', () => {
    expect([SRV, WIN11, 'win11-25h2-x64-enterprise-full-template', DEB, 'kali-x64-desktop-template', 'rocky-9-x64-server-template'].map(templateLabel)).toEqual([
      'Windows Server 2022 Standard', 'Windows 11 Pro (25H2)', 'Windows 11 Enterprise (25H2)', 'Debian 13 Server', 'Kali Linux', 'rocky-9-x64-server',
    ]);
    expect([SRV, WIN11, DEB].map(isServer)).toEqual([true, false, false]);
    expect([freeVlan([]), freeVlan([10, 20])]).toEqual([10, 30]);
  });
});

describe('role settings', () => {
  it('shows and changes role_vars as YAML, and keeps their comments', () => {
    expect(readRange(OWN).vms.map((v) => v.roleVars)).toEqual(['', 'port: 80\n']);
    const text = changeVM(OWN, 0, { roleVars: 'edition: ce # free\nusers:\n  - a\nkey: "{{ x }}"' });
    expect(text).toContain('    role_vars:\n      edition: ce # free\n      users:\n        - a\n      key: "{{ x }}"');
    expect(readRange(text).vms[0].roleVars).toBe('edition: ce # free\nusers:\n  - a\nkey: "{{ x }}"\n');
    expect(readRange(changeVM(text, 0, { roleVars: ' ' })).vms[0].roleVars).toBe('');
    expect(changeVM(text, 0, { roleVars: '' })).not.toContain('edition');
  });
  it('refuses text that is not name: value', () => {
    expect(() => changeVM(OWN, 0, { roleVars: 'port=80' })).toThrow('name: value');
    expect(() => changeVM(OWN, 0, { roleVars: 'a: [' })).toThrow('Role settings');
  });
});

describe('more settings of a VM', () => {
  it('writes them, and removes them when they are off', () => {
    const on = { autologonUser: 'bob', autologonPassword: '123', additionalTools: true, sysprep: true, dnsNames: ['a.lab', '*.b.lab'], testing: { snapshot: false, blockInternet: true }, keep: true };
    let text = changeVM(OWN, 0, on);
    expect(readRange(text).vms[0]).toMatchObject(on);
    expect(text).toContain('testing:\n      snapshot: false\n      block_internet: true');
    expect(text).toMatch(/gpos: \[ ?disable_defender/);
    expect(findProblems(readRange(text), 'JD', [SRV, DEB])).toEqual([]);
    text = changeVM(text, 0, { autologonUser: '', autologonPassword: '', additionalTools: false, sysprep: false, dnsNames: [], testing: { snapshot: true, blockInternet: true }, keep: false });
    for (const gone of ['keep: ', 'autologon', 'additional', 'dns_rewrites', 'testing']) expect(text).not.toContain(gone);
    expect(text).toContain('sysprep: false');
  });
  it('finds mistakes', () => {
    const problems = (text: string) => findProblems(readRange(text), 'JD', [SRV, DEB])[0];
    expect(problems(changeVM(OWN, 0, { autologonUser: 'bob' }))).toContain('a password');
    expect(problems(changeVM(OWN, 0, { dnsNames: ['a b'] }))).toContain('not a DNS name');
    expect(problems(changeVM(OWN, 0, { dnsNames: ['{{ range_id }}.lab'] }))).toBeUndefined();
  });
});

describe('firewall rules', () => {
  const RULE: Rule = { name: 'web', from: { net: 'wireguard', octet: '' }, to: { net: 20, octet: '11' }, protocol: 'tcp', ports: '80, 443', action: 'REJECT' };
  it('adds, changes, moves and removes them, and keeps the rest', () => {
    let text = setRule(OWN, undefined, RULE);
    expect(text).toContain('# keep');
    expect(readRange(text).rules.map((r) => r.name)).toEqual(['a', 'web']);
    expect(readRange(text).rules[1]).toEqual({ ...RULE, ports: '80,443' });
    text = text.replace('name: web', 'name: web # mine').replace('ip_last_octet_dst: 11', 'ip_last_octet_dst: 10-20');
    const web = readRange(text).rules[1];
    text = setRule(text, 1, { ...web, protocol: 'icmp', from: { net: 'all', octet: '' } });
    for (const s of ['# mine', '10-20', 'ports: all', 'vlan_src: all']) expect(text).toContain(s);
    text = moveRule(text, 1, 0);
    expect(readRange(text).rules.map((r) => r.name)).toEqual(['web', 'a']);
    expect(removeRule(removeRule(text, 0), 0)).not.toContain('rules:');
    expect(readRange(setRule('lanista: []\n', undefined, RULE)).rules).toHaveLength(1);
  });
  it('keep pointing at a VM that gets another address', () => {
    const text = setRule(OWN, undefined, RULE);
    expect(readRange(moveVM(text, 1, 10)).rules[1].to).toEqual({ net: 10, octet: '12' });
    expect(readRange(changeVM(text, 1, { octet: 30 })).rules[1].to).toEqual({ net: 20, octet: '30' });
    // Not while two VMs have the same address
    const two = setRule(addVM(OWN, DEB, 'linux', 20), undefined, RULE);
    expect(readRange(changeVM(changeVM(two, 2, { octet: 11 }), 2, { octet: 40 })).rules[1].to.octet).toBe('11');
  });
  it('says what they do, and what is wrong', () => {
    const range = readRange(setRule(OWN, undefined, RULE));
    expect(range.rules.map((r) => ruleText(r, range.vms, 'JD', 2))).toEqual([
      'Allow network 10 → network 20, tcp 80', 'Block people on the VPN → JD-web (10.2.20.11), tcp 80,443',
    ]);
    expect(range.rules.map((r) => ruleHint(r, range.vms))).toEqual([undefined, undefined]);
    expect(ruleHint(range.rules[1], range.vms.slice(0, 1))).toContain('network 20');
    expect(ruleHint({ ...RULE, to: { net: 20, octet: '99' } }, range.vms)).toContain('20.99');
    expect(ruleHint({ ...RULE, from: { net: 20, octet: '' } }, range.vms)).toContain('same network');
    const problem = (r: Partial<Rule>) => findProblems({ ...range, rules: [{ ...RULE, ...r }] }, 'JD', [SRV, DEB]).length;
    expect(['443', '80, 443', '8000:8100', 'all'].map((ports) => problem({ ports }))).toEqual([0, 0, 0, 0]);
    expect(['', '0', '70000', '9:8', '1:2:3', 'http', '80,'].map((ports) => problem({ ports }))).toEqual([1, 1, 1, 1, 1, 1, 1]);
    expect(problem({ protocol: 'icmp', ports: '80' })).toBe(1);
  });
});

it('writes a range of ports in quotes, because Ansible reads 10:20 as a number', () => {
  const net = { net: 10, octet: '' } as const;
  const rule = { name: 'a', from: net, to: net, protocol: 'tcp', ports: '10:20', action: 'ACCEPT' } as const;
  expect(setRule('lanista: []\n', undefined, { ...rule })).toContain('ports: "10:20"');
  expect(setRule('lanista: []\n', undefined, { ...rule, ports: '443' })).toContain('ports: 443\n');
});
