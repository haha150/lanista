import { useState } from 'react';
import type { Limits } from './api/types';
import { ErrorBox, Loading, Notice } from './components';
import { useAction, type AsyncState } from './hooks';

export interface LimitRow {
  name: string;
  /** 0: no limit of its own. */
  own: Limits;
  /** Shown while there is no limit of its own. */
  otherwise: Record<keyof Limits, string>;
  used?: Limits;
}

const KEYS: [keyof Limits, string][] = [
  ['ram', 'RAM (GB)'],
  ['cpu', 'CPU'],
  ['vms', 'VMs'],
  ['ranges', 'Ranges'],
];

/** Limits of users or groups. An empty field means: no limit of its own. */
export function LimitsTable({ rows, save, who }: { rows: AsyncState<LimitRow[]>; save: (name: string, l: Limits) => Promise<unknown>; who: string }) {
  const action = useAction();
  const [drafts, setDrafts] = useState<Record<string, Limits>>({});
  return (
    <>
      <Loading show={rows.loading && !rows.data} />
      <ErrorBox error={rows.error} />
      {rows.data?.length === 0 ? <p className="muted">None yet.</p> : null}
      {rows.data?.length ? (
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>{who}</th>
                {KEYS.map(([k, label]) => (
                  <th key={k}>{label}</th>
                ))}
                <th />
              </tr>
            </thead>
            <tbody>
              {rows.data.map((r) => {
                const now = drafts[r.name] ?? r.own;
                const changed = KEYS.some(([k]) => now[k] !== r.own[k]);
                return (
                  <tr key={r.name}>
                    <td>{r.name}</td>
                    {KEYS.map(([k, label]) => (
                      <td key={k}>
                        <input
                          type="number"
                          min={0}
                          aria-label={`${label} for ${r.name}`}
                          style={{ width: '8.5em' }}
                          value={now[k] || ''}
                          placeholder={r.otherwise[k]}
                          onChange={(e) => setDrafts({ ...drafts, [r.name]: { ...now, [k]: Math.max(0, Math.floor(Number(e.target.value)) || 0) } })}
                        />
                        {r.used ? <div className="muted small">uses {r.used[k]}</div> : null}
                      </td>
                    ))}
                    <td>
                      <button
                        disabled={!changed || action.busy}
                        onClick={async () => {
                          if (!(await action.run(() => save(r.name, now)))) return;
                          const { [r.name]: _, ...rest } = drafts;
                          setDrafts(rest);
                          rows.reload();
                        }}
                      >
                        Save
                      </button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </>
  );
}
