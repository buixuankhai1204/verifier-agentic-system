import { useCallback, useEffect, useRef, useState } from 'react';

export type Loaded<T> =
  { status: 'loading' } | { status: 'failed'; reason: string } | { status: 'ready'; value: T };

export function useLoaded<T>(load: () => Promise<T>) {
  const [loaded, setLoaded] = useState<Loaded<T>>({ status: 'loading' });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let current = true;
    load().then(
      (value) => current && setLoaded({ status: 'ready', value }),
      (reason: unknown) => current && setLoaded({ status: 'failed', reason: String(reason) }),
    );
    return () => {
      current = false;
    };
  }, [load, attempt]);

  const reload = useCallback(() => setAttempt((count) => count + 1), []);
  const retry = () => {
    setLoaded({ status: 'loading' });
    reload();
  };

  return { loaded, reload, retry };
}

export function useReloadOnShow(shown: boolean, reload: () => void, held = false) {
  const wasShown = useRef(shown);
  const due = useRef(false);

  useEffect(() => {
    due.current ||= shown && !wasShown.current;
    wasShown.current = shown;
    if (due.current && shown && !held) {
      due.current = false;
      reload();
    }
  }, [shown, reload, held]);
}
