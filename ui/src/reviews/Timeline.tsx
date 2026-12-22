import { useEffect, useRef, useState } from 'react';
import { Button } from '../ui/Button';
import { Chip } from '../ui/Chip';
import { EmptyState } from '../ui/EmptyState';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Skeleton } from '../ui/Skeleton';
import { listReviewSteps, type ReviewStep } from './api';

export const POLL_MS = 3000;

interface Steps {
  items: ReviewStep[];
  total: number;
  truncated: boolean;
  pages: number;
}

type Load =
  { status: 'loading' } | { status: 'failed'; reason: string } | { status: 'ready'; steps: Steps };

type More = { status: 'idle' } | { status: 'loading' } | { status: 'failed'; reason: string };

async function stepsThrough(reviewId: string, pages: number): Promise<Steps> {
  const items: ReviewStep[] = [];
  let last = await listReviewSteps(reviewId, 1);
  items.push(...last.items);
  for (let page = 2; page <= pages && last.items.length > 0; page += 1) {
    last = await listReviewSteps(reviewId, page);
    items.push(...last.items);
  }
  return { items, total: last.total, truncated: last.truncated, pages };
}

interface TimelineProps {
  reviewId: string;
  running: boolean;
  changed: () => void;
}

export function Timeline({ reviewId, running, changed }: TimelineProps) {
  const [load, setLoad] = useState<Load>({ status: 'loading' });
  const [more, setMore] = useState<More>({ status: 'idle' });
  const [refreshFailed, setRefreshFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const busy = useRef(false);
  const mounted = useRef(true);
  const loaded = useRef<Steps | null>(null);
  const wasRunning = useRef(false);
  const finalPending = useRef(false);
  const refreshing = useRef<() => Promise<void>>(async () => {});

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    let current = true;
    busy.current = true;
    loaded.current = null;
    stepsThrough(reviewId, 1).then(
      (steps) => {
        if (current) {
          loaded.current = steps;
          busy.current = false;
          setLoad({ status: 'ready', steps });
          if (finalPending.current) {
            finalPending.current = false;
            void refreshing.current();
          }
        }
      },
      (reason: unknown) => {
        if (current) {
          busy.current = false;
          finalPending.current = false;
          setLoad({ status: 'failed', reason: String(reason) });
        }
      },
    );
    return () => {
      current = false;
      busy.current = false;
      finalPending.current = false;
    };
  }, [reviewId, attempt]);

  useEffect(() => {
    async function refresh() {
      if (busy.current || loaded.current === null) {
        return;
      }
      busy.current = true;
      try {
        const steps = await stepsThrough(reviewId, loaded.current.pages);
        if (mounted.current) {
          loaded.current = steps;
          setLoad({ status: 'ready', steps });
          setRefreshFailed(false);
        }
      } catch {
        if (mounted.current) {
          setRefreshFailed(true);
        }
      }
      busy.current = false;
      if (finalPending.current && mounted.current) {
        finalPending.current = false;
        await refresh();
        return;
      }
      if (mounted.current) {
        changed();
      }
    }

    refreshing.current = refresh;

    if (!running) {
      if (wasRunning.current) {
        wasRunning.current = false;
        if (busy.current) {
          finalPending.current = true;
        } else {
          void refresh();
        }
      }
      return;
    }
    wasRunning.current = true;
    const timer = setInterval(() => void refresh(), POLL_MS);
    return () => clearInterval(timer);
  }, [running, reviewId, changed]);

  async function loadMore() {
    if (busy.current || loaded.current === null) {
      return;
    }
    busy.current = true;
    setMore({ status: 'loading' });
    const before = loaded.current;
    try {
      const next = await listReviewSteps(reviewId, before.pages + 1);
      const steps = {
        items: [...before.items, ...next.items],
        total: next.total,
        truncated: next.truncated,
        pages: before.pages + 1,
      };
      loaded.current = steps;
      setLoad({ status: 'ready', steps });
      setMore({ status: 'idle' });
    } catch (reason) {
      setMore({ status: 'failed', reason: String(reason) });
    } finally {
      busy.current = false;
      if (finalPending.current && mounted.current) {
        finalPending.current = false;
        void refreshing.current();
      }
    }
  }

  return (
    <>
      <h4>Activity</h4>
      {running ? (
        <p role="status" className="running">
          <span className="running-dot" aria-hidden="true" />
          Review in progress. Steps appear as the agent works.
        </p>
      ) : null}
      {load.status === 'loading' ? <Skeleton label="Loading steps…" /> : null}
      {load.status === 'failed' ? (
        <ErrorRetry
          reason={load.reason}
          retry={() => {
            setLoad({ status: 'loading' });
            setAttempt((count) => count + 1);
          }}
        />
      ) : null}
      {load.status === 'ready' ? (
        <StepList
          steps={load.steps}
          more={more}
          refreshFailed={refreshFailed}
          loadMore={() => void loadMore()}
        />
      ) : null}
    </>
  );
}

interface StepsProps {
  steps: Steps;
  more: More;
  refreshFailed: boolean;
  loadMore: () => void;
}

function StepList({ steps, more, refreshFailed, loadMore }: StepsProps) {
  if (steps.items.length === 0) {
    return <EmptyState message="No steps recorded for this review." />;
  }
  return (
    <>
      <ol className="steps">
        {steps.items.map((step) => (
          <li key={step.id}>
            <span className="step-position muted">{step.position}</span>
            <span className="step-tool">{step.tool}</span>
            <span className="step-target" title={step.target}>
              {step.target}
            </span>
            <Chip tone={step.outcome === 'ok' ? 'success' : 'danger'}>{step.outcome}</Chip>
          </li>
        ))}
      </ol>
      {steps.truncated ? (
        <p className="muted">
          Only the first {steps.total} steps are kept. Later steps were not recorded.
        </p>
      ) : null}
      {refreshFailed ? (
        <p className="danger">Could not refresh the steps. Showing the last ones read.</p>
      ) : null}
      {more.status === 'failed' ? <ErrorRetry reason={more.reason} retry={loadMore} /> : null}
      {steps.items.length < steps.total && more.status !== 'failed' ? (
        <Button variant="secondary" disabled={more.status === 'loading'} onClick={loadMore}>
          {more.status === 'loading' ? 'Loading…' : 'Load more steps'}
        </Button>
      ) : null}
    </>
  );
}
