import { useCallback, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import type { Repository } from '../settings/api';
import { done, Status, type Outcome } from '../ui/Status';
import { EmptyState } from '../ui/EmptyState';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded, useReloadOnShow } from '../ui/useLoaded';
import { listLessons, type LessonStatus } from './api';
import { LessonRow } from './LessonRow';
import { Pages } from './Pages';

export function LessonList({
  repository,
  status,
  shown,
  held,
  hold,
  busy,
  running,
}: {
  repository: Repository;
  status: LessonStatus;
  shown: boolean;
  held: boolean;
  hold: Dispatch<SetStateAction<number>>;
  busy: boolean;
  running: (change: 1 | -1) => void;
}) {
  const [page, setPage] = useState(1);
  const load = useCallback(async () => {
    const found = await listLessons(repository.id, status, page);
    if (found.items.length === 0 && page > 1) {
      setPage(page - 1);
    }
    return found;
  }, [repository.id, status, page]);
  const { loaded, reload, retry } = useLoaded(load);
  useReloadOnShow(shown, reload, held);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const heading = useRef<HTMLHeadingElement>(null);

  function show(next: number) {
    setPage(next);
    setOutcome(null);
    heading.current?.focus();
  }

  function changed(message: string, left: boolean) {
    setOutcome(done(message));
    reload();
    if (left) {
      heading.current?.focus();
    }
  }

  return (
    <>
      <h3 ref={heading} tabIndex={-1}>
        {status.charAt(0).toUpperCase() + status.slice(1)} lessons of {repository.owner}/
        {repository.name}
      </h3>
      <Status outcome={outcome} />
      {loaded.status === 'loading' ? <Skeleton label="Loading lessons…" /> : null}
      {loaded.status === 'failed' ? <ErrorRetry reason={loaded.reason} retry={retry} /> : null}
      {loaded.status === 'ready' && loaded.value.total === 0 ? (
        <EmptyState
          message={`No ${status} lesson.`}
          action={
            <p className="muted">
              Lessons are proposed from what reviewers say on watched repositories. Choose another
              status above to see the rest.
            </p>
          }
        />
      ) : null}
      {loaded.status === 'ready' && loaded.value.total > 0 ? (
        <>
          <ul className="lesson-list">
            {loaded.value.items.map((lesson) => (
              <LessonRow
                key={lesson.id}
                lesson={lesson}
                started={() => setOutcome(null)}
                changed={changed}
                running={running}
                hold={hold}
              />
            ))}
          </ul>
          <Pages
            label="Lesson pages"
            found={loaded.value}
            page={page}
            show={show}
            disabled={busy}
          />
        </>
      ) : null}
    </>
  );
}
