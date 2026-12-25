import { useEffect, useState, type KeyboardEvent } from 'react';
import { Card, ErrorBox, Loading, Notice, download } from '../components';
import type { RangePlan } from '../api/types';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

export function ConfigPage() {
  const { client, settings } = useSession();
  const config = useAsync(() => client.getConfig(), [client]);
  const [text, setText] = useState('');
  const [force, setForce] = useState(false);
  const save = useAction();
  const example = useAction();
  const planning = useAction();
  const [plan, setPlan] = useState<RangePlan>();

  useEffect(() => {
    if (config.data !== undefined) setText(config.data);
  }, [config.data]);

  const dirty = config.data !== undefined && text !== config.data;

  const onSave = async () => {
    const r = await save.run(() => client.putConfig(text, force));
    if (r) config.reload();
  };

  const onPlan = async () => {
    const r = await planning.run(() => client.plan(text), () => undefined);
    setPlan(r as RangePlan | undefined);
  };

  // Tab inserts two spaces instead of leaving the textarea (YAML is indentation-sensitive).
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Tab' && !e.shiftKey) {
      e.preventDefault();
      const el = e.currentTarget;
      const { selectionStart: s, selectionEnd: end } = el;
      const next = text.slice(0, s) + '  ' + text.slice(end);
      setText(next);
      requestAnimationFrame(() => el.setSelectionRange(s + 2, s + 2));
    } else if ((e.ctrlKey || e.metaKey) && e.key === 's') {
      e.preventDefault();
      void onSave();
    }
  };

  const loadExample = async () => {
    if (dirty && !window.confirm('Replace your unsaved edits with the example config?')) return;
    const r = await example.run(() => client.getConfigExample(), () => 'Example loaded (not saved yet)');
    if (typeof r === 'string') setText(r);
  };

  return (
    <Card
      title="Range config"
      actions={
        <>
          <button className="link" onClick={loadExample}>
            load example
          </button>
          <button className="link" onClick={() => download(`${settings.rangeID ?? 'range'}-config.yml`, text, 'application/x-yaml')}>
            download
          </button>
          <button className="link" onClick={() => (!dirty || window.confirm('Discard unsaved edits?')) && config.reload()}>
            revert
          </button>
        </>
      }
    >
      <Loading show={config.loading && config.data === undefined} />
      <ErrorBox error={config.error} />
      <textarea
        className="code"
        spellCheck={false}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={onKeyDown}
        rows={30}
      />
      <div className="row">
        <button className="primary" disabled={save.busy || !text.trim()} onClick={onSave}>
          {save.busy ? 'Saving…' : 'Save config'}
        </button>
        <button disabled={planning.busy || !text.trim()} onClick={onPlan}>
          {planning.busy ? 'Checking…' : 'Preview deploy'}
        </button>
        <label className="small">
          <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> force (allow while
          testing is enabled)
        </label>
        {dirty ? <span className="muted small">unsaved changes</span> : null}
      </div>
      <p className="muted small">The server validates the config against the range-config schema on save. Deploy from the Range page. To
        put a range together without writing text, use the <a href="#/builder">Builder</a>.</p>
      <Notice message={save.message ?? example.message} />
      <ErrorBox error={save.error ?? example.error ?? planning.error} />
      {plan ? <PlanView plan={plan} /> : null}
    </Card>
  );
}

const ACTIONS = { create: 'Create', configure: 'Configure again', leftover: 'Not in config' } as const;

export function PlanView({ plan }: { plan: RangePlan }) {
  return (
    <>
      <h2>What a deploy would do</h2>
      {plan.problems.map((p) => (
        <div className="alert error" key={p}>
          {p}
        </div>
      ))}
      {plan.warnings.map((w) => (
        <div className="alert muted" key={w}>
          {w}
        </div>
      ))}
      <table>
        <thead>
          <tr>
            <th>Action</th>
            <th>VM</th>
            <th>IP</th>
            <th>Notes</th>
          </tr>
        </thead>
        <tbody>
          {plan.vms.map((v) => (
            <tr key={v.name}>
              <td>
                <span className={`badge ${v.action === 'create' ? 'ok' : v.action === 'leftover' ? 'warn' : ''}`}>{ACTIONS[v.action]}</span>
              </td>
              <td>{v.name}</td>
              <td>{v.ip}</td>
              <td className="small">
                {(v.notes ?? []).map((n) => (
                  <div key={n}>{n}</div>
                ))}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
