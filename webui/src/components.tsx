import { useEffect, useRef, useState, type ReactNode } from 'react';
import { ApiError } from './api/client';
import type { LogChunk, LogEntry } from './api/types';
import { useInterval } from './hooks';

export function ErrorBox({ error }: { error: unknown }) {
  if (!error) return null;
  if (error instanceof ApiError && error.notAvailable && /^(not found|the requested resource wasn't found\.?)?$/i.test(error.message)) return <NotAvailable />;
  const msg = error instanceof Error ? error.message : String(error);
  return (
    <div className="alert error" role="alert">
      {error instanceof ApiError && error.status ? <strong>{error.status}: </strong> : null}
      <span className="pre">{msg}</span>
    </div>
  );
}

export function NotAvailable({ what }: { what?: string }) {
  return <div className="alert muted">{what ?? 'This feature'} is not available on this server.</div>;
}

export function Notice({ message }: { message?: string }) {
  if (!message) return null;
  return <div className="alert ok pre">{message}</div>;
}

export function Card({ title, actions, children }: { title: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className="card">
      <header>
        <h2>{title}</h2>
        {actions ? <div className="actions">{actions}</div> : null}
      </header>
      {children}
    </section>
  );
}

export function Loading({ show }: { show: boolean }) {
  return show ? <p className="muted">Loading…</p> : null;
}

/** Polls an incremental log endpoint (result + line cursor) and shows the text. */
export function LogViewer({ fetchChunk, follow }: { fetchChunk: (cursor: number) => Promise<LogChunk>; follow: boolean }) {
  const [text, setText] = useState('');
  const [error, setError] = useState<unknown>();
  const cursor = useRef(0);
  const inFlight = useRef(false);
  const pre = useRef<HTMLPreElement>(null);
  const [stick, setStick] = useState(true);

  const poll = async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const chunk = await fetchChunk(cursor.current);
      if (chunk.cursor < cursor.current) {
        // the log was rotated (new deploy/build): start over
        cursor.current = 0;
        setText('');
      } else {
        cursor.current = chunk.cursor;
        if (chunk.result) setText((t) => t + chunk.result);
      }
      setError(undefined);
    } catch (e) {
      setError(e);
    } finally {
      inFlight.current = false;
    }
  };

  useEffect(() => {
    cursor.current = 0;
    setText('');
    void poll();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fetchChunk]);
  useInterval(() => void poll(), 2000, follow);

  useEffect(() => {
    if (stick && pre.current) pre.current.scrollTop = pre.current.scrollHeight;
  }, [text, stick]);

  return (
    <div>
      <ErrorBox error={error} />
      <div className="row small">
        <label>
          <input type="checkbox" checked={stick} onChange={(e) => setStick(e.target.checked)} /> auto-scroll
        </label>
        <button className="link" onClick={() => { cursor.current = 0; setText(''); void poll(); }}>
          reload
        </button>
        {follow ? <span className="muted">polling every 2s</span> : null}
      </div>
      <pre className="log" ref={pre}>{text || '(no log output)'}</pre>
    </div>
  );
}

export function CopyButton({ text, label = 'copy' }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <button type="button" className="link" onClick={() => void copy()} aria-label={`${label} ${text}`}>
      {copied ? 'copied' : label}
    </button>
  );
}

export function download(filename: string, content: string | Blob, type = 'text/plain') {
  const url = URL.createObjectURL(new Blob([content], { type }));
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

/** For actions that cannot be undone: the person types the name of what goes. */
export function confirmByTyping(question: string, name: string): boolean {
  return window.prompt(`${question}\n\nThis cannot be undone. Type ${name} to go on.`)?.trim() === name;
}

/** A range's state as a coloured label. */
export function StateBadge({ state }: { state?: string }) {
  return <span className={`badge state-${(state ?? '').toLowerCase().replace(/\s+/g, '-')}`}>{(state || 'unknown').toLowerCase()}</span>;
}

export const fmtDate = (s?: string): string => {
  if (!s || s.startsWith('0001-')) return '';
  const d = new Date(s);
  return isNaN(d.getTime()) ? s : d.toLocaleString();
};

/** A button to choose a file, or with `folder` a whole folder. */
export function PickButton({ label, folder, accept, disabled, title, onPick }: { label: string; folder?: boolean; accept?: string; disabled?: boolean; title?: string; onPick: (files: File[]) => void }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <button type="button" disabled={disabled} title={title} onClick={() => input.current?.click()}>
        {label}
      </button>
      <input
        ref={input}
        type="file"
        hidden
        aria-label={label}
        accept={accept}
        {...(folder ? { webkitdirectory: '' } : {})}
        onChange={(e) => {
          const files = [...(e.target.files ?? [])];
          e.target.value = '';
          if (files.length) onPick(files);
        }}
      />
    </>
  );
}

/** Earlier deploys or builds, each with its log. */
export function LogHistory({ list, open, name }: { list: () => Promise<LogEntry[]>; open: (id: string) => Promise<string>; name: string }) {
  const [entries, setEntries] = useState<LogEntry[]>();
  const [shown, setShown] = useState<{ id: string; text: string }>();
  const [all, setAll] = useState(false);
  const [error, setError] = useState<unknown>();
  const run = async (fn: () => Promise<void>) => {
    try {
      setError(undefined);
      await fn();
    } catch (e) {
      setError(e);
    }
  };
  const reload = () => run(async () => setEntries(await list()));
  const show = (id: string) => (shown?.id === id ? Promise.resolve(setShown(undefined)) : run(async () => setShown({ id, text: await open(id) })));
  const minutes = (e: LogEntry) => {
    const ms = new Date(e.end ?? '').getTime() - new Date(e.start ?? '').getTime();
    return ms > 0 && !e.end?.startsWith('0001-') ? `${Math.max(1, Math.round(ms / 60000))} min` : '';
  };
  return (
    <details onToggle={(e) => e.currentTarget.open && void reload()}>
      <summary>Earlier {name}</summary>
      <ErrorBox error={error} />
      {entries?.length === 0 ? <p className="muted">None yet.</p> : null}
      {entries?.length ? (
        <div className="table-scroll">
          <table>
            <tbody>
              {(all ? entries : entries.slice(0, 10)).map((e) => (
                <tr key={e.id}>
                  <td>{fmtDate(e.start) || fmtDate(e.created)}</td>
                  {entries.some((x) => x.template) ? <td>{e.template}</td> : null}
                  <td>
                    <StateBadge state={e.status} />
                  </td>
                  <td className="muted small">{minutes(e)}</td>
                  <td>
                    <button onClick={() => void show(e.id)}>{shown?.id === e.id ? 'Close' : 'Show log'}</button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
      {entries && entries.length > 10 && !all ? (
        <button className="link" onClick={() => setAll(true)}>
          show all {entries.length}
        </button>
      ) : null}
      {shown ? (
        <>
          <div className="row small">
            <button className="link" onClick={() => download(`${name}-${shown.id}.log`, shown.text)}>
              download
            </button>
          </div>
          <pre className="log">{shown.text || '(no log output)'}</pre>
        </>
      ) : null}
    </details>
  );
}
