import { useCallback, useEffect, useRef, useState } from 'react';
import { scanStatus } from '../reviews/api';
import { Button } from '../ui/Button';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Skeleton } from '../ui/Skeleton';
import { done, failed, type Outcome } from '../ui/Status';
import { useLoaded } from '../ui/useLoaded';
import { listRepositories, scanNow } from './api';

export const SCAN_POLL_MS = 2000;

const REFUSALS = ['already running', 'daily review limit', 'not watched'];

const isRefusal = (reason: string) => REFUSALS.some((known) => reason.includes(known));

export function ScanControl() {
  const load = useCallback(async () => {
    const [status, watched] = await Promise.all([scanStatus(1), listRepositories(1)]);
    return { status, watched: watched.items };
  }, []);
  const { loaded, reload, retry } = useLoaded(load);
  const [target, setTarget] = useState('');
  const [starting, setStarting] = useState(false);
  const [started, setStarted] = useState(false);
  const staleAtStart = useRef<unknown>(null);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const scanning = loaded.status === 'ready' && loaded.value.status.scanning;
  const running = starting || started || scanning;

  useEffect(() => {
    if (loaded.status !== 'ready' || !running || starting) {
      return;
    }
    if (started && loaded !== staleAtStart.current) {
      setStarted(false);
    }
    const timer = setTimeout(reload, SCAN_POLL_MS);
    return () => clearTimeout(timer);
  }, [loaded, running, starting, started, reload]);

  async function start() {
    setStarting(true);
    setOutcome(null);
    try {
      await scanNow(target === '' ? undefined : target);
      staleAtStart.current = loaded;
      setStarted(true);
      setOutcome(done('Scan started.'));
      reload();
    } catch (reason) {
      setOutcome(failed(reason));
    }
    setStarting(false);
  }

  const refused = outcome?.failed === true && isRefusal(outcome.text);

  return (
    <section aria-labelledby="scan-heading">
      <h2 id="scan-heading">Scan now</h2>
      {loaded.status === 'loading' ? <Skeleton label="Loading scan state…" /> : null}
      {loaded.status === 'failed' ? <ErrorRetry reason={loaded.reason} retry={retry} /> : null}
      {loaded.status === 'ready' ? (
        <>
          <label>
            Repository
            <select
              value={target}
              disabled={running}
              onChange={(event) => {
                setTarget(event.target.value);
                setOutcome(null);
              }}
            >
              <option value="">All repositories</option>
              {loaded.value.watched.map((repository) => (
                <option key={repository.id} value={repository.id}>
                  {repository.owner}/{repository.name}
                </option>
              ))}
            </select>
          </label>
          <div className="actions">
            <Button disabled={running} onClick={() => void start()}>
              {running ? 'Scanning…' : 'Scan now'}
            </Button>
          </div>
          {refused ? (
            <p role="alert" className="note danger" data-state="refused">
              Scan refused: {outcome.text}
            </p>
          ) : null}
          {outcome?.failed && !refused ? (
            <p role="alert" className="note danger" data-state="failed">
              Scan failed: {outcome.text}
            </p>
          ) : null}
          {outcome && !outcome.failed ? (
            <p role="status" className="note success">
              {outcome.text}
            </p>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
