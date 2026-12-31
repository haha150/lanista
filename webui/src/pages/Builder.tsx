import { useEffect, useMemo, useRef, useState, type DragEvent, type ReactNode } from 'react';
import {
  addVM, changeRouter, changeVM, findProblems, freeVlan, fullName, isServer, moveVM, readRange, removeVM, setTraffic, shortName, templateLabel,
  type BuilderVM, type DomainRole, type OS, type Traffic, type VMChange,
} from '../builder';
import { Card, ErrorBox, Loading, Notice } from '../components';
import type { ClusterNode, RangePlan, Template } from '../api/types';
import { useSession } from '../context';
import { partText } from '../deployTags';
import { useAction, useAsync } from '../hooks';
import { PlanView } from './Config';
import { DeployTags } from './DeployTags';
import { Rules } from './builder-rules';

/** Unsaved work per range, so that it survives a visit to another page. */
const drafts = new Map<string, { base: string; text: string }>();

const EMPTY = 'lanista: []\n';
const DRAG = 'application/x-lanista';
type Dragged = { template: string } | { vm: number };

const osOf = (t?: Template): OS => (t?.os === 'windows' || t?.os === 'macos' ? t.os : 'linux');

export function BuilderPage() {
  const { client, settings } = useSession();
  const range = useAsync(() => client.getRange(), [client]);
  const config = useAsync(() => client.getConfig(), [client]);
  const templates = useAsync(() => client.templates(), [client]);
  const roles = useAsync(() => client.roles(), [client]);
  const cluster = useAsync(() => client.cluster(), [client]);
  const [tags, setTags] = useState<string[]>([]);
  const nodes = cluster.data?.cluster ? cluster.data.nodes : [];
  const key = settings.rangeID ?? '';

  const [text, setText] = useState<string>();
  const [undo, setUndo] = useState<string[]>([]);
  const [selected, setSelected] = useState<number | 'router'>();
  const [extraVlans, setExtraVlans] = useState<number[]>([]);
  const [target, setTarget] = useState<number>();
  const [editError, setEditError] = useState<unknown>();
  const [plan, setPlan] = useState<RangePlan>();
  const [over, setOver] = useState<number>();
  const save = useAction();
  const inspector = useRef<HTMLElement>(null);
  /** On a small screen the settings are below the networks. */
  const show = (what: number | 'router') => {
    setSelected(what);
    requestAnimationFrame(() => inspector.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }));
  };

  useEffect(() => {
    if (config.data === undefined) return;
    const draft = drafts.get(key);
    // Someone changed the saved config since: their version wins.
    setText(draft?.base === config.data ? draft.text : config.data);
    setUndo([]);
  }, [config.data, key]);

  const dirty = text !== undefined && text !== config.data;
  useEffect(() => {
    if (text === undefined || config.data === undefined) return;
    if (dirty) drafts.set(key, { base: config.data, text });
    else drafts.delete(key);
    const warn = (e: BeforeUnloadEvent) => dirty && e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [text, config.data, dirty, key]);

  const parsed = useMemo(() => {
    try {
      return text === undefined ? {} : { range: readRange(text) };
    } catch (error) {
      return { error };
    }
  }, [text]);

  const loadError = config.error ?? range.error ?? templates.error;
  if (loadError) return <ErrorBox error={loadError} />;
  if (text === undefined || !templates.data || !range.data) return <Loading show />;
  if (!parsed.range) {
    return (
      <Card title="Builder">
        <ErrorBox error={parsed.error} />
        <p>
          The builder can't read this range config. Fix it on the <a href="#/config">Config</a> page.
        </p>
      </Card>
    );
  }

  const { vms, betweenNetworks, internet, rules, router } = parsed.range;
  const rangeID = range.data.rangeID ?? key;
  const rangeNumber = range.data.rangeNumber;
  const built = templates.data.filter((t) => t.built).sort((a, b) => templateLabel(a.name).localeCompare(templateLabel(b.name)));
  const notBuilt = templates.data.length - built.length;
  const used = [...new Set(vms.map((v) => v.vlan))];
  const vlans = [...new Set([...used, ...extraVlans])].sort((a, b) => a - b);
  if (vlans.length === 0) vlans.push(10);
  const current = target !== undefined && vlans.includes(target) ? target : vlans[0];
  const problems = findProblems(parsed.range, rangeID, built.map((t) => t.name));
  const vm = typeof selected === 'number' ? vms[selected] : undefined;
  const deployedRouter = range.data.VMs?.find((v) => v.isRouter);
  const routerNeeds = !deployedRouter && !built.some((t) => t.name === router.template) ? templateLabel(router.template) : undefined;

  const edit = (fn: (t: string) => string): boolean => {
    try {
      const next = fn(text);
      if (next !== text) {
        setUndo((u) => [...u.slice(-49), text]);
        setText(next);
        setPlan(undefined);
        save.clear();
      }
      setEditError(undefined);
      return true;
    } catch (e) {
      setEditError(e);
      return false;
    }
  };

  const add = (name: string, vlan: number) => {
    const os = osOf(built.find((t) => t.name === name));
    if (edit((t) => addVM(t, name, os, vlan))) setSelected(vms.length);
    setTarget(vlan);
  };

  const drop = (e: DragEvent, vlan: number) => {
    e.preventDefault();
    setOver(undefined);
    const raw = e.dataTransfer.getData(DRAG);
    if (!raw) return;
    const what = JSON.parse(raw) as Dragged;
    if ('template' in what) add(what.template, vlan);
    else if (vms[what.vm]?.vlan !== vlan) {
      edit((t) => moveVM(t, what.vm, vlan));
      setSelected(what.vm);
      setTarget(vlan);
    }
  };
  const drag = (e: DragEvent, what: Dragged) => {
    e.dataTransfer.setData(DRAG, JSON.stringify(what));
    e.dataTransfer.effectAllowed = 'copyMove';
  };

  const remove = (i: number) => {
    // Keep the network on screen when its last VM goes.
    setExtraVlans((x) => [...x, vms[i].vlan]);
    if (edit((t) => removeVM(t, i))) setSelected(undefined);
  };

  const store = async () => {
    await client.putConfig(text);
    drafts.delete(key);
    config.reload();
  };
  const onSave = () => void save.run(store, () => 'Saved. Nothing is deployed yet.');
  const onPreview = () => void save.run(async () => setPlan(await client.plan(text)), () => ' ');
  const onDeploy = () =>
    void save.run(
      async () => {
        const p = await client.plan(text);
        setPlan(p);
        if (p.problems.length > 0) throw new Error('This range cannot be deployed yet. See the preview below.');
        const create = p.summary.create ?? 0;
        const again = p.summary.configure ?? 0;
        const left = p.vms.filter((v) => v.action === 'leftover').map((v) => v.name);
        const leftovers = left.length ? `\n\nNot in this config, but they keep running: ${left.join(', ')}. You can delete them on the Range page.` : '';
        const warnings = p.warnings.length ? `\n\n${p.warnings.join('\n')}` : '';
        const what = partText(tags, create) || `${create} VM(s) to create, ${again} to configure again.`;
        if (!window.confirm(`Save and deploy range ${rangeID}? ${what}${leftovers}${warnings}`)) return false;
        await store();
        await client.deploy({ tags: tags.join(',') });
        window.location.hash = '#/range';
        return true;
      },
      () => ' ',
    );

  return (
    <>
      <Card
        title={`Build range ${rangeID}`}
        actions={
          <>
            <button
              className="link"
              disabled={undo.length === 0}
              onClick={() => {
                setText(undo[undo.length - 1]);
                setUndo(undo.slice(0, -1));
                setPlan(undefined);
                setSelected(undefined);
              }}
            >
              undo
            </button>
            <button
              className="link"
              disabled={vms.length === 0}
              onClick={() => {
                if (window.confirm('Remove all VMs and firewall rules from this config? Deployed VMs keep running.') && edit(() => EMPTY)) setSelected(undefined);
              }}
            >
              start empty
            </button>
            <button className="link" disabled={!dirty} onClick={() => window.confirm('Discard unsaved changes?') && edit(() => config.data ?? '')}>
              discard changes
            </button>
            <a href="#/config">edit as text</a>
          </>
        }
      >
        <div className="builder">
          <section className="palette">
            <h3>Add a VM</h3>
            <p className="muted small">Drag onto a network, or click to add to network {current}.</p>
            {(['windows', 'linux', 'macos'] as OS[]).map((os) => {
              const list = built.filter((t) => osOf(t) === os);
              if (list.length === 0) return null;
              return (
                <div key={os}>
                  <h4 className="muted small">{{ windows: 'Windows', linux: 'Linux', macos: 'macOS' }[os]}</h4>
                  {list.map((t) => (
                    <button key={t.name} className="tile" title={t.name} draggable onDragStart={(e) => drag(e, { template: t.name })} onClick={() => add(t.name, current)}>
                      {templateLabel(t.name)}
                    </button>
                  ))}
                </div>
              );
            })}
            {built.length === 0 ? <p>No templates are built yet.</p> : null}
            {notBuilt > 0 ? (
              <p className="small">
                {notBuilt} more can be <a href="#/templates">built</a>.
              </p>
            ) : null}
          </section>

          <section className="networks">
            <button className={`tile vm router ${selected === 'router' ? 'selected' : ''}`} onClick={() => show('router')}>
              <b>Router</b>
              <span className="muted small">
                Made for you · connects the networks and the internet · .254 on every network · {router.cpus} CPU · {router.ram} GB
              </span>
              {routerNeeds ? <span className="small error-text">Needs the template {routerNeeds}, which is not built yet</span> : null}
            </button>
            {vlans.map((vlan) => (
              <div
                key={vlan}
                className={`network ${over === vlan ? 'over' : ''} ${current === vlan ? 'current' : ''}`}
                data-vlan={vlan}
                onDragOver={(e) => {
                  e.preventDefault();
                  if (over !== vlan) setOver(vlan);
                }}
                onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setOver(undefined)}
                onDrop={(e) => drop(e, vlan)}
                onClick={() => setTarget(vlan)}
              >
                <header>
                  <b>Network {vlan}</b> <span className="muted small">10.{rangeNumber}.{vlan}.0/24</span>
                </header>
                {vms.map((v, i) =>
                  v.vlan !== vlan ? null : (
                    <button
                      key={i}
                      className={`tile vm ${selected === i ? 'selected' : ''}`}
                      draggable
                      onDragStart={(e) => drag(e, { vm: i })}
                      onClick={() => show(i)}
                    >
                      <b>{fullName(v.vmName, rangeID)}</b>
                      <span className="small">{templateLabel(v.template)}</span>
                      <span className="muted small">
                        .{v.octet} · {v.cpus} CPU · {v.ram} GB
                      </span>
                      {v.domain ? (
                        <span className="muted small">
                          {v.domain.role === 'member' ? 'in' : 'controls'} {v.domain.fqdn}
                        </span>
                      ) : null}
                    </button>
                  ),
                )}
                {used.includes(vlan) ? null : <p className="muted small">Drop a VM here</p>}
              </div>
            ))}
            <button
              className="network add"
              onDragOver={(e) => e.preventDefault()}
              onDrop={(e) => drop(e, freeVlan(vlans))}
              onClick={() => {
                const v = freeVlan(vlans);
                setExtraVlans([...extraVlans, ...vlans, v]);
                setTarget(v);
              }}
            >
              + Add a network
            </button>
          </section>

          <section className="inspector" ref={inspector}>
            {selected === 'router' ? (
              <>
                <h3>Router</h3>
                <p className="muted small">Every range has one. A deploy creates it first, and it can't be removed.</p>
                <div className="pair">
                  <Field label="CPU">
                    <SizeSelect value={router.cpus} sizes={[1, 2, 4, 6, 8]} unit="CPU" onChange={(cpus) => edit((t) => changeRouter(t, { cpus }))} />
                  </Field>
                  <Field label="RAM">
                    <SizeSelect value={router.ram} sizes={[1, 2, 4, 6, 8]} unit="GB" onChange={(ram) => edit((t) => changeRouter(t, { ram }))} />
                  </Field>
                </div>
                <NodeSelect value={router.node} nodes={nodes} onChange={(node) => edit((t) => changeRouter(t, { node }))} />
                {deployedRouter ? <p className="muted small">It is deployed already: a deploy does not change its CPU and RAM.</p> : null}
                <p className="muted small">
                  VPN and other router settings are on the <a href="#/config">Config</a> page.
                </p>
              </>
            ) : vm && typeof selected === 'number' ? (
              <VMForm
                key={selected}
                vm={vm}
                rangeID={rangeID}
                vlans={vlans}
                templates={built}
                nodes={nodes}
                roles={roles.data ?? []}
                domains={[...new Set(vms.flatMap((v) => (v.domain ? [v.domain.fqdn] : [])))]}
                controlled={vms.filter((v, i) => i !== selected && v.domain?.role === 'primary-dc').map((v) => v.domain!.fqdn)}
                onChange={(c) => edit((t) => changeVM(t, selected, c))}
                onMove={(vlan) => {
                  edit((t) => moveVM(t, selected, vlan));
                  setTarget(vlan);
                }}
                onRemove={() => remove(selected)}
              />
            ) : (
              <p className="muted small">Click a VM to change it.</p>
            )}
          </section>
        </div>

        <div className="row wrap traffic">
          <TrafficSelect label="Traffic between networks" value={betweenNetworks} onChange={(v) => edit((t) => setTraffic(t, 'betweenNetworks', v))} />
          <TrafficSelect label="Traffic to the internet" value={internet} onChange={(v) => edit((t) => setTraffic(t, 'internet', v))} />
        </div>
        <Rules rules={rules} vms={vms} vlans={vlans} rangeID={rangeID} rangeNumber={rangeNumber} edit={edit} />
        <p className="muted small">
          {vms.length} VM{vms.length === 1 ? '' : 's'} and the router · {vms.reduce((n, v) => n + (v.cpus || 0), router.cpus)} CPU ·{' '}
          {vms.reduce((n, v) => n + (v.ram || 0), router.ram)} GB RAM
        </p>
        {problems.length > 0 ? (
          <div className="alert error">
            {problems.map((p) => (
              <div key={p}>{p}</div>
            ))}
          </div>
        ) : null}
        <ErrorBox error={editError} />
        <details className="small">
          <summary className="muted">Choose what to deploy</summary>
          <DeployTags value={tags} onChange={setTags} />
        </details>
        <div className="row wrap">
          <button className="primary" disabled={save.busy || vms.length === 0 || problems.length > 0} onClick={onDeploy}>
            {tags.length ? 'Save and deploy only a part' : 'Save and deploy'}
          </button>
          <button disabled={save.busy || !dirty || problems.length > 0} onClick={onSave}>
            Save
          </button>
          <button disabled={save.busy || vms.length === 0} onClick={onPreview}>
            Preview deploy
          </button>
          {save.busy ? <span className="muted small">Working…</span> : dirty ? <span className="muted small">unsaved changes</span> : null}
        </div>
        <Notice message={save.message?.trim()} />
        <ErrorBox error={save.error} />
        {plan ? <PlanView plan={plan} /> : null}
      </Card>
    </>
  );
}

function TrafficSelect({ label, value, onChange }: { label: string; value: Traffic; onChange: (v: Traffic) => void }) {
  return (
    <Field label={label}>
      <select value={value} onChange={(e) => onChange(e.target.value as Traffic)}>
        <option value="ACCEPT">Allowed</option>
        <option value="REJECT">Blocked</option>
        {value === 'DROP' ? <option value="DROP">Blocked silently</option> : null}
      </select>
    </Field>
  );
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="field">
      <span className="small muted">{label}</span>
      {children}
    </label>
  );
}

/** An input that hands over its value when the person is done with it, not on every letter. */
function DoneInput({ value, onDone, ...rest }: { value: string; onDone: (v: string) => void; list?: string; placeholder?: string; type?: string; min?: number; max?: number }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const done = () => {
    const v = draft.trim();
    if (v !== value) onDone(v);
  };
  return <input {...rest} value={draft} onChange={(e) => setDraft(e.target.value)} onBlur={done} onKeyDown={(e) => e.key === 'Enter' && done()} />;
}

/** The same for several lines. */
function DoneText({ value, onDone, placeholder }: { value: string; onDone: (v: string) => void; placeholder: string }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <textarea
      className="code"
      spellCheck={false}
      rows={Math.min(12, Math.max(3, draft.split('\n').length))}
      value={draft}
      placeholder={placeholder}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => draft.trim() !== value.trim() && onDone(draft)}
    />
  );
}

/** The usual sizes, plus the one the VM has now. */
function SizeSelect({ value, sizes, unit, onChange }: { value: number; sizes: number[]; unit: string; onChange: (n: number) => void }) {
  const all = [...new Set([...sizes, value])].sort((a, b) => a - b);
  return (
    <select value={value} onChange={(e) => onChange(Number(e.target.value))}>
      {all.map((n) => (
        <option key={n} value={n}>
          {n} {unit}
        </option>
      ))}
    </select>
  );
}

const DOMAIN_ROLES: Record<DomainRole, string> = {
  'primary-dc': 'Domain controller (new domain)',
  'alt-dc': 'Additional domain controller',
  member: 'Joins a domain',
};

/** Where a VM goes in a cluster. Nothing on a single server. */
function NodeSelect({ value, nodes, onChange }: { value: string; nodes: ClusterNode[]; onChange: (node: string) => void }) {
  if (nodes.length === 0) return null;
  return (
    <Field label="Node (for a new VM)">
      <select value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">Automatic</option>
        {value && !nodes.some((n) => n.name === value) ? <option value={value}>{value} (not in the cluster)</option> : null}
        {nodes.map((n) => (
          <option key={n.name} value={n.name}>
            {n.name} · {n.online ? `${n.ram - n.ramUsed} GB free` : 'off'}
          </option>
        ))}
      </select>
    </Field>
  );
}

/** What most VMs do not need. */
function MoreSettings({ vm, onChange }: { vm: BuilderVM; onChange: (c: VMChange) => void }) {
  const [open] = useState(!!(vm.autologonUser || vm.autologonPassword || vm.additionalTools || vm.sysprep || vm.dnsNames.length || !vm.testing.snapshot || !vm.testing.blockInternet || vm.keep));
  const check = (label: string, checked: boolean, change: (on: boolean) => VMChange) => (
    <label className="check small">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(change(e.target.checked))} /> <span>{label}</span>
    </label>
  );
  return (
    <details open={open} className="more">
      <summary className="muted small">More settings</summary>
      {vm.os === 'windows' ? (
        <>
          <div className="pair">
            <Field label="Signs in by itself as">
              <DoneInput
                value={vm.autologonUser}
                placeholder={!vm.domain ? 'localuser' : vm.domain.role === 'member' ? "the domain's user" : "the domain's admin"}
                onDone={(autologonUser) => onChange({ autologonUser })}
              />
            </Field>
            <Field label="Its password">
              <DoneInput value={vm.autologonPassword} placeholder="the default" onDone={(autologonPassword) => onChange({ autologonPassword })} />
            </Field>
          </div>
          {check('Install browsers, VS Code, 7-Zip, Burp Suite and other tools', vm.additionalTools, (additionalTools) => ({ additionalTools }))}
          {check('Run Sysprep on the new VM, so that Windows is not a copy with the same IDs', vm.sysprep, (sysprep) => ({ sysprep }))}
        </>
      ) : null}
      <Field label="More DNS names in the range">
        <DoneInput
          value={vm.dnsNames.join(', ')}
          placeholder="www.example.com, *.corp.lab"
          onDone={(v) => onChange({ dnsNames: [...new Set(v.match(/(?:\{\{.*?\}\}|[^\s,])+/g) ?? [])] })}
        />
      </Field>
      {check('Testing mode takes a snapshot, and goes back to it at the end', vm.testing.snapshot, (snapshot) => ({ testing: { ...vm.testing, snapshot } }))}
      {check('Testing mode cuts it off from the internet', vm.testing.blockInternet, (blockInternet) => ({ testing: { ...vm.testing, blockInternet } }))}
      {check('Keep this VM when you delete all VMs of the range', vm.keep, (keep) => ({ keep }))}
    </details>
  );
}

function VMForm({
  vm, rangeID, vlans, templates, nodes, roles, domains, controlled, onChange, onMove, onRemove,
}: {
  vm: BuilderVM;
  rangeID: string;
  vlans: number[];
  templates: Template[];
  nodes: ClusterNode[];
  roles: string[];
  domains: string[];
  /** Domains that another VM is the first controller of. */
  controlled: string[];
  onChange: (c: VMChange) => void;
  onMove: (vlan: number) => void;
  onRemove: () => void;
}) {
  const short = shortName(vm.vmName);
  const server = isServer(vm.template);
  const setRole = (role: string) => {
    if (!role) return onChange({ domain: null });
    let fqdn = vm.domain?.fqdn ?? (role === 'primary-dc' ? domains.find((d) => !controlled.includes(d)) : (controlled[0] ?? domains[0]));
    if (!fqdn) for (let i = 1; !fqdn; i++) fqdn = controlled.includes(i === 1 ? 'corp.lab' : `corp${i}.lab`) ? undefined : i === 1 ? 'corp.lab' : `corp${i}.lab`;
    onChange({ domain: { fqdn, role: role as DomainRole } });
  };
  const free = roles.filter((r) => !vm.roles.includes(r));
  return (
    <>
      <h3>{fullName(vm.vmName, rangeID)}</h3>
      <Field label={short === vm.vmName ? 'Name' : `Name (after ${rangeID}-)`}>
        <DoneInput value={short} onDone={(name) => onChange({ name })} />
      </Field>
      <Field label="System">
        <select
          value={vm.template}
          onChange={(e) => onChange({ template: { name: e.target.value, os: osOf(templates.find((t) => t.name === e.target.value)) } })}
        >
          {templates.some((t) => t.name === vm.template) ? null : <option value={vm.template}>{templateLabel(vm.template)} (not built)</option>}
          {templates.map((t) => (
            <option key={t.name} value={t.name}>
              {templateLabel(t.name)}
            </option>
          ))}
        </select>
      </Field>
      <div className="pair">
        <Field label="CPU">
          <SizeSelect value={vm.cpus} sizes={[1, 2, 4, 6, 8, 12, 16]} unit="CPU" onChange={(cpus) => onChange({ cpus })} />
        </Field>
        <Field label="RAM">
          <SizeSelect value={vm.ram} sizes={[1, 2, 4, 6, 8, 12, 16, 24, 32]} unit="GB" onChange={(ram) => onChange({ ram })} />
        </Field>
      </div>
      <div className="pair">
        <Field label="Network">
          <select value={vm.vlan} onChange={(e) => onMove(Number(e.target.value))}>
            {vlans.map((v) => (
              <option key={v} value={v}>
                {v}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Address ends in">
          <DoneInput type="number" min={1} max={253} value={String(vm.octet)} onDone={(v) => onChange({ octet: Number(v) })} />
        </Field>
      </div>
      <NodeSelect value={vm.node} nodes={nodes} onChange={(node) => onChange({ node })} />
      {vm.os === 'windows' ? (
        <>
          <Field label="Active Directory">
            <select value={vm.domain?.role ?? ''} onChange={(e) => setRole(e.target.value)}>
              <option value="">None</option>
              {(Object.keys(DOMAIN_ROLES) as DomainRole[])
                .filter((r) => r === 'member' || server || vm.domain?.role === r)
                .map((r) => (
                  <option key={r} value={r}>
                    {DOMAIN_ROLES[r]}
                  </option>
                ))}
            </select>
          </Field>
          {vm.domain ? (
            <Field label="Domain name">
              <DoneInput list="builder-domains" value={vm.domain.fqdn} onDone={(fqdn) => onChange({ domain: { fqdn, role: vm.domain!.role } })} />
              <datalist id="builder-domains">
                {domains.map((d) => (
                  <option key={d} value={d} />
                ))}
              </datalist>
            </Field>
          ) : null}
          <div className="pair">
            <Field label="Office">
              <select value={vm.office ?? ''} onChange={(e) => onChange({ office: e.target.value ? Number(e.target.value) : null })}>
                <option value="">None</option>
                {[2013, 2016, 2019, 2021].map((y) => (
                  <option key={y}>{y}</option>
                ))}
              </select>
            </Field>
            <Field label="Visual Studio">
              <select value={vm.visualStudio ?? ''} onChange={(e) => onChange({ visualStudio: e.target.value ? Number(e.target.value) : null })}>
                <option value="">None</option>
                {[2017, 2019, 2022].map((y) => (
                  <option key={y}>{y}</option>
                ))}
              </select>
            </Field>
          </div>
        </>
      ) : null}
      {vm.os === 'macos' ? null : (
        <Field label={vm.os === 'windows' ? 'Programs (Chocolatey names)' : 'Programs (package names)'}>
          <DoneInput
            value={vm.packages.join(', ')}
            placeholder={vm.os === 'windows' ? 'firefox, 7zip' : 'nginx, git'}
            onDone={(v) => onChange({ packages: [...new Set(v.split(/[\s,]+/).filter(Boolean))] })}
          />
        </Field>
      )}
      <Field label="Roles">
        <select value="" disabled={free.length === 0} onChange={(e) => onChange({ roles: [...vm.roles, e.target.value] })}>
          <option value="">{free.length ? 'Add a role…' : roles.length ? 'All are added' : 'No roles installed'}</option>
          {free.map((r) => (
            <option key={r}>{r}</option>
          ))}
        </select>
      </Field>
      {vm.roles.map((r) => (
        <div key={r} className="row small role">
          <span>{r}</span>
          <button className="link" aria-label={`Remove role ${r}`} onClick={() => onChange({ roles: vm.roles.filter((x) => x !== r) })}>
            remove
          </button>
        </div>
      ))}
      {vm.roles.length || vm.roleVars ? (
        <Field label="Role settings, one per line">
          <DoneText value={vm.roleVars} placeholder={'docker_edition: ce\ntailscale_authkey: "tskey-auth-…"'} onDone={(roleVars) => onChange({ roleVars })} />
        </Field>
      ) : null}
      <MoreSettings vm={vm} onChange={onChange} />
      <button className="danger" onClick={onRemove}>
        Remove VM
      </button>
    </>
  );
}
