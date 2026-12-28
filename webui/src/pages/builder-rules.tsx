import { useState } from 'react';
import {
  fullName, hasPorts, moveRule, removeRule, ruleHint, ruleProblem, ruleText, setRule, sideText,
  type BuilderVM, type Rule, type RuleNet, type RuleSide, type Traffic,
} from '../builder';

const NEW: Rule = { name: '', from: { net: 'all', octet: '' }, to: { net: 'all', octet: '' }, protocol: 'tcp', ports: '', action: 'ACCEPT' };
const PROTOCOLS: Record<string, string> = { all: 'everything', tcp: 'tcp', udp: 'udp', icmp: 'icmp (ping)' };

/** The firewall rules of the range. `edit` changes the text of the config. */
export function Rules({ rules, vms, vlans, rangeID, rangeNumber, edit }: {
  rules: Rule[];
  vms: BuilderVM[];
  vlans: number[];
  rangeID: string;
  rangeNumber?: number;
  edit: (fn: (text: string) => string) => boolean;
}) {
  /** Without an index: a new rule. */
  const [draft, setDraft] = useState<{ index?: number; rule: Rule }>();
  const text = (r: Rule) => ruleText(r, vms, rangeID, rangeNumber);
  return (
    <section aria-label="Firewall rules">
      <h3>Firewall rules</h3>
      <p className="muted small">
        Exceptions from the two settings above, for example one port of one VM.{rules.length > 1 ? ' If more than one rule fits, the lowest in the list wins. Rules about people on the VPN come before all others.' : ''}
      </p>
      {rules.length ? (
        <ul className="rules">
          {rules.map((r, i) => (
            <li key={i}>
              <span>
                {text(r)} <span className="muted small">{r.name}</span>
                {ruleHint(r, vms) ? <div className="muted small">⚠ {ruleHint(r, vms)}</div> : null}
              </span>
              <button className="link" disabled={!!draft || i === 0} aria-label={`Move ${r.name} up`} onClick={() => edit((t) => moveRule(t, i, i - 1))}>
                up
              </button>
              <button className="link" disabled={!!draft || i === rules.length - 1} aria-label={`Move ${r.name} down`} onClick={() => edit((t) => moveRule(t, i, i + 1))}>
                down
              </button>
              <button className="link" disabled={!!draft} aria-label={`Edit ${r.name}`} onClick={() => setDraft({ index: i, rule: r })}>
                edit
              </button>
              <button className="link" disabled={!!draft} aria-label={`Delete ${r.name}`} onClick={() => edit((t) => removeRule(t, i))}>
                delete
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      {draft ? (
        <RuleForm
          rule={draft.rule}
          vms={vms}
          vlans={vlans}
          rangeID={rangeID}
          rangeNumber={rangeNumber}
          onCancel={() => setDraft(undefined)}
          onDone={(rule) => {
            const name = rule.name.trim() || text({ ...rule, ports: 'all' }).replace('→', 'to');
            if (edit((t) => setRule(t, draft.index, { ...rule, name }))) setDraft(undefined);
          }}
        />
      ) : (
        <button onClick={() => setDraft({ rule: NEW })}>Add a rule</button>
      )}
    </section>
  );
}

const keyOf = (s: RuleSide) => (s.octet ? `${s.net}.${s.octet}` : String(s.net));
function sideOf(key: string): RuleSide {
  const [net, octet = ''] = key.split('.');
  return { net: /^\d+$/.test(net) ? Number(net) : (net as RuleNet), octet };
}

function RuleForm({ rule, vms, vlans, rangeID, rangeNumber, onDone, onCancel }: {
  rule: Rule;
  vms: BuilderVM[];
  vlans: number[];
  rangeID: string;
  rangeNumber?: number;
  onDone: (rule: Rule) => void;
  onCancel: () => void;
}) {
  const [r, setR] = useState<Rule>(rule.ports === 'all' ? { ...rule, ports: '' } : rule);
  const [tried, setTried] = useState(false);
  const change = (c: Partial<Rule>) => setR({ ...r, ...c });
  const done: Rule = { ...r, ports: hasPorts(r.protocol) && r.ports.trim() ? r.ports : 'all' };
  const problem = ruleProblem(done);
  const side = (key: 'from' | 'to', label: string) => {
    const now = keyOf(r[key]);
    const vmKeys = vms.map((v) => ({ key: `${v.vlan}.${v.octet}`, name: fullName(v.vmName, rangeID) }));
    const known = ['all', 'public', 'wireguard', ...vlans.map(String), ...vmKeys.map((v) => v.key)];
    return (
      <label className="field">
        <span className="small muted">{label}</span>
        <select aria-label={label} value={now} onChange={(e) => change({ [key]: sideOf(e.target.value) })}>
          {known.includes(now) ? null : <option value={now}>{sideText(r[key], vms, rangeID, rangeNumber)}</option>}
          <option value="all">all networks of the range</option>
          {vlans.map((v) => (
            <option key={v} value={v}>
              network {v}
            </option>
          ))}
          {vmKeys.map((v, i) => (
            <option key={i} value={v.key}>
              {v.name}
            </option>
          ))}
          <option value="public">the internet</option>
          <option value="wireguard">people on the VPN</option>
        </select>
      </label>
    );
  };
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        setTried(true);
        if (!problem) onDone(done);
      }}
    >
      <div className="rule-form">
        <label className="field">
          <span className="small muted">What to do</span>
          <select aria-label="What to do" value={r.action} onChange={(e) => change({ action: e.target.value as Traffic })}>
            <option value="ACCEPT">Allow</option>
            <option value="REJECT">Block</option>
            {rule.action === 'DROP' ? <option value="DROP">Block silently</option> : null}
          </select>
        </label>
        {side('from', 'From')}
        {side('to', 'To')}
        <label className="field">
          <span className="small muted">Protocol</span>
          <select aria-label="Protocol" value={r.protocol} onChange={(e) => change({ protocol: e.target.value })}>
            {rule.protocol in PROTOCOLS ? null : <option>{rule.protocol}</option>}
            {Object.entries(PROTOCOLS).map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
        </label>
        {hasPorts(r.protocol) ? (
          <label className="field">
            <span className="small muted">Ports</span>
            <input value={r.ports} placeholder="all, or 80,443 or 8000:8100" onChange={(e) => change({ ports: e.target.value })} />
          </label>
        ) : null}
        <label className="field">
          <span className="small muted">Name</span>
          <input value={r.name} placeholder="optional" maxLength={100} onChange={(e) => change({ name: e.target.value })} />
        </label>
      </div>
      {tried && problem ? <div className="alert error">Please {problem}</div> : null}
      <div className="row">
        <button className="primary" type="submit">
          {rule === NEW ? 'Add rule' : 'Change rule'}
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}
