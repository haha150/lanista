import { useCallback, useEffect, useRef, useState } from 'react';

export interface AsyncState<T> {
  data: T | undefined;
  error: unknown;
  loading: boolean;
  reload: () => void;
}

/** Run an async loader on mount and whenever deps change; `reload` re-runs it. */
export function useAsync<T>(fn: () => Promise<T>, deps: unknown[]): AsyncState<T> {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<unknown>();
  const [loading, setLoading] = useState(true);
  const [tick, setTick] = useState(0);
  const fnRef = useRef(fn);
  fnRef.current = fn;

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    fnRef
      .current()
      .then((d) => {
        if (!cancelled) {
          setData(d);
          setError(undefined);
        }
      })
      .catch((e) => {
        if (!cancelled) setError(e);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, tick]);

  const reload = useCallback(() => setTick((t) => t + 1), []);
  return { data, error, loading, reload };
}

/** Run `fn` every `ms` while `enabled`. */
export function useInterval(fn: () => void, ms: number, enabled = true): void {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    if (!enabled) return;
    // Not in a hidden tab: requests count as use of the range, which would keep it from shutting down
    const id = setInterval(() => document.hidden || ref.current(), ms);
    const back = () => document.hidden || ref.current();
    document.addEventListener('visibilitychange', back);
    return () => {
      clearInterval(id);
      document.removeEventListener('visibilitychange', back);
    };
  }, [ms, enabled]);
}

/** Wrap a mutating action: tracks busy state and the last message/error. */
export function useAction() {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string>();
  const [error, setError] = useState<unknown>();
  const run = useCallback(async (fn: () => Promise<unknown>, okMessage?: (r: unknown) => string | undefined) => {
    setBusy(true);
    setError(undefined);
    setMessage(undefined);
    try {
      const r = await fn();
      const fromServer =
        r && typeof r === 'object' && typeof (r as { result?: unknown }).result === 'string'
          ? ((r as { result: string }).result)
          : undefined;
      setMessage(okMessage?.(r) ?? fromServer ?? 'Done');
      return r;
    } catch (e) {
      setError(e);
      return undefined;
    } finally {
      setBusy(false);
    }
  }, []);
  return { busy, message, error, run, clear: () => { setMessage(undefined); setError(undefined); } };
}
