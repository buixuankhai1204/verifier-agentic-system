import { useCallback, useRef, useState } from 'react';
import { listRepositories, type Page, type Repository } from '../settings/api';
import { Button } from '../ui/Button';
import { EmptyState } from '../ui/EmptyState';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded } from '../ui/useLoaded';
import type { LessonStatus } from './api';
import { LessonList } from './LessonList';
import { Pages } from './Pages';
import './lessons.css';

const statuses: [LessonStatus, string][] = [
  ['proposed', 'Proposed'],
  ['accepted', 'Accepted'],
  ['retired', 'Retired'],
];

export function LessonsScreen() {
  const [open, setOpen] = useState(false);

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
        {open ? <ByRepository /> : null}
      </section>
    </div>
  );
}

function ByRepository() {
  const [page, setPage] = useState(1);
  const load = useCallback(() => listRepositories(page), [page]);
  const { loaded, retry } = useLoaded(load);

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
  return <Chosen found={loaded.value} page={page} show={setPage} />;
}

function Chosen({
  found,
  page,
  show,
}: {
  found: Page<Repository>;
  page: number;
  show: (next: number) => void;
}) {
  const [picked, setPicked] = useState('');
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
          busy={busy}
          running={(change) => setRunning((count) => count + change)}
        />
      ) : null}
    </>
  );
}
