import { useCallback, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { listRepositories, type Page, type Repository } from '../settings/api';
import { Button } from '../ui/Button';
import { EmptyState } from '../ui/EmptyState';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded, useReloadOnShow } from '../ui/useLoaded';
import { commentResults, type CommentResults, type LessonStatus } from './api';
import { LessonList } from './LessonList';
import { Pages } from './Pages';
import './lessons.css';

const statuses: [LessonStatus, string][] = [
  ['proposed', 'Proposed'],
  ['accepted', 'Accepted'],
  ['retired', 'Retired'],
];

export function LessonsScreen({ shown = true }: { shown?: boolean }) {
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(0);
  const held = editing > 0;

  return (
    <div className="settings lessons">
      <section aria-labelledby="lessons-heading">
        <h2 id="lessons-heading">Lessons</h2>
        <p className="muted">Only accepted lessons are used in later reviews of a repository.</p>
        <div className="actions">
          <Button aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? 'Hide lessons' : 'Show lessons'}
          </Button>
        </div>
        {open ? <ByRepository shown={shown} held={held} hold={setEditing} /> : null}
      </section>
    </div>
  );
}

interface Visit {
  shown: boolean;
  held: boolean;
  hold: Dispatch<SetStateAction<number>>;
}

function ByRepository({ shown, held, hold }: Visit) {
  const [page, setPage] = useState(1);
  const load = useCallback(async () => {
    const found = await listRepositories(page);
    if (found.items.length === 0 && page > 1) {
      setPage(page - 1);
    }
    return found;
  }, [page]);
  const { loaded, reload, retry } = useLoaded(load);
  useReloadOnShow(shown, reload, held);

  if (loaded.status === 'loading') {
    return <Skeleton label="Loading repositories…" />;
  }
  if (loaded.status === 'failed') {
    return <ErrorRetry reason={loaded.reason} retry={retry} />;
  }
  if (loaded.value.total === 0) {
    return (
      <EmptyState
        message="No repository is watched yet."
        action={
          <p className="muted">
            Watch a repository to collect lessons about it. Add one in Settings.
          </p>
        }
      />
    );
  }
  return (
    <Chosen found={loaded.value} page={page} show={setPage} shown={shown} held={held} hold={hold} />
  );
}

function Chosen({
  found,
  page,
  show,
  shown,
  held,
  hold,
}: Visit & {
  found: Page<Repository>;
  page: number;
  show: (next: number) => void;
}) {
  const [picked, setPicked] = useState(found.items[0]?.id ?? '');
  const [status, setStatus] = useState<LessonStatus>('proposed');
  const [running, setRunning] = useState(0);
  const busy = running > 0;
  const select = useRef<HTMLSelectElement>(null);
  const repository = found.items.find((item) => item.id === picked) ?? found.items[0];

  return (
    <>
      <label>
        Lessons of
        <select
          ref={select}
          disabled={busy}
          value={repository?.id ?? ''}
          onChange={(event) => setPicked(event.target.value)}
        >
          {found.items.map((item) => (
            <option key={item.id} value={item.id}>
              {item.owner}/{item.name}
            </option>
          ))}
        </select>
      </label>
      <Pages
        label="Repositories to choose from"
        found={found}
        page={page}
        disabled={busy}
        show={(next) => {
          show(next);
          select.current?.focus();
        }}
      />
      {repository ? <Results key={repository.id} repository={repository} shown={shown} /> : null}
      <div className="actions" role="group" aria-label="Lesson status">
        {statuses.map(([value, name]) => (
          <Button
            key={value}
            variant={value === status ? 'primary' : 'secondary'}
            aria-pressed={value === status}
            disabled={busy}
            onClick={() => setStatus(value)}
          >
            {name}
          </Button>
        ))}
      </div>
      {repository ? (
        <LessonList
          key={`${repository.id}:${status}`}
          repository={repository}
          status={status}
          shown={shown}
          held={held}
          hold={hold}
          busy={busy}
          running={(change) => setRunning((count) => count + change)}
        />
      ) : null}
    </>
  );
}

function Results({ repository, shown }: { repository: Repository; shown: boolean }) {
  const load = useCallback(() => commentResults(repository.id), [repository.id]);
  const { loaded, reload, retry } = useLoaded(load);
  useReloadOnShow(shown, reload);
  const heading = useRef<HTMLHeadingElement>(null);

  return (
    <>
      <h3 ref={heading} tabIndex={-1}>
        Comment results of {repository.owner}/{repository.name}
      </h3>
      {loaded.status === 'loading' ? <Skeleton label="Loading comment results…" lines={1} /> : null}
      {loaded.status === 'failed' ? (
        <ErrorRetry
          reason={loaded.reason}
          retry={() => {
            retry();
            heading.current?.focus();
          }}
        />
      ) : null}
      {loaded.status === 'ready' ? <Settled {...loaded.value} /> : null}
    </>
  );
}

function Settled({ changed, unchanged, removed }: CommentResults) {
  const settled = changed + unchanged + removed;
  if (settled === 0) {
    return (
      <EmptyState
        message="No comment has a result yet."
        action={
          <p className="muted">
            A comment gets one when you remove it from a draft, or when its pull request is merged.
          </p>
        }
      />
    );
  }
  return (
    <p>
      Last {settled} {settled === 1 ? 'comment' : 'comments'} with a result (up to 50): {changed}{' '}
      changed, {unchanged} merged unchanged, {removed} removed.
    </p>
  );
}
