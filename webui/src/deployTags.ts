/** What the steps of a deploy do. The server says which there are; one that is not here is shown with its name only. */
const GROUPS: [string, [tag: string, does: string][]][] = [
  [
    'VMs',
    [
      ['vm-deploy', 'Create missing VMs and turn all on'],
      ['assign-ip', 'Set addresses and computer names'],
      ['sysprep', 'Run Sysprep on Windows VMs that ask for it'],
      ['bootstrap-auth', 'Set up SSH keys, if the range uses them'],
    ],
  ],
  [
    'Network',
    [
      ['network', 'Networks, firewall rules, VPN, range links and Tailscale'],
      ['dns-rewrites', 'Names of the VMs, and your own DNS entries'],
      ['access-control', 'Only the firewall rules and Tailscale'],
      ['links', 'Only the links to other ranges'],
      ['tailscale', 'Only Tailscale'],
    ],
  ],
  [
    'Windows',
    [
      ['windows', 'Basic settings: sign-in, firewall, remote desktop, file sharing'],
      ['dcs', 'Domain controllers'],
      ['domain-join', 'Join VMs to the domain'],
      ['custom-choco', 'Your Chocolatey packages'],
      ['additional-tools', 'Browsers, 7-Zip, VS Code and other tools, for VMs that ask for them'],
      ['install-office', 'Microsoft Office'],
      ['install-visual-studio', 'Visual Studio'],
    ],
  ],
  [
    'Linux and roles',
    [
      ['linux-packages', 'Your Linux packages'],
      ['user-defined-roles', 'Your Ansible roles'],
      ['custom-groups', 'Your Ansible groups'],
    ],
  ],
  [
    'Not in a full deploy',
    [
      ['share', 'Create the file share VM'],
      ['allow-share-access', 'Let Windows VMs open file shares without a password'],
      ['nexus', 'Create the Nexus cache VM'],
    ],
  ],
];
/** The first is for working on Lanista. The server refuses the others in a deploy. */
const HIDDEN = ['debug', 'generate-rdp', 'user-management'];

export function groupTags(tags: string[]): [string, { tag: string; does: string }[]][] {
  const known = GROUPS.map(([name, all]): [string, { tag: string; does: string }[]] => [name, all.filter(([tag]) => tags.includes(tag)).map(([tag, does]) => ({ tag, does }))]);
  const named = [...HIDDEN, ...GROUPS.flatMap(([, all]) => all.map(([tag]) => tag))];
  const other = tags.filter((t) => !named.includes(t)).map((tag) => ({ tag, does: '' }));
  return [...known, ['Other', other] as (typeof known)[number]].filter(([, all]) => all.length > 0);
}

/** What the person agrees to. `create` is the number of VMs that are not there yet. */
export function partText(tags: string[], create = 0): string {
  if (tags.length === 0) return '';
  const missing = create > 0 && !tags.includes('vm-deploy') ? `\n\n${create} VM(s) of this config do not exist yet, and this deploy does not create them. Tick vm-deploy for that.` : '';
  return `Only these steps run: ${tags.join(', ')}.${missing}`;
}
