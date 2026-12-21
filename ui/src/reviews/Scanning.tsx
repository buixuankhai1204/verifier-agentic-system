import { useCallback, useEffect, useRef, useState } from 'react';
import { Pages } from '../lessons/Pages';
import { listRepositories, type Repository } from '../settings/api';
import { useLoaded } from '../settings/useLoaded';
import { scanStatus, type RepositoryScan } from './api';

export const SCAN_POLL_MS = 5000;

export function Scanning() {
  const [page, setPage] = useState(1);
  const load = useCallback(async () => {
    const [status, watched] = await Promise.all([scanStatus(page), listRepositories(page)]);
    return { status, watched: watched.items };
  }, [page]);
  const { loaded, reload } = useLoaded(load);
  const heading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    if (loaded.status === 'loading') {
      return;
    }
    const timer = setTimeout(reload, SCAN_POLL_MS);
    return () => clearTimeout(timer);
  }, [loaded, reload]);

  return (
    <section aria-labelledby="scanning-heading">
      <h2 id="scanning-heading" ref={heading} tabIndex={-1}>
        Scanning
      </h2>
      {loaded.status === 'loading' ? <p>Loading scan state…</p> : null}
      {loaded.status === 'failed' ? (
        <p role="alert" className="danger">
          The scan state could not be read: {loaded.reason}
        </p>
      ) : null}
      {loaded.status === 'ready' ? (
        <>
          <p className="muted">{progress(loaded.value.status)}</p>
          {loaded.value.status.repositories.total === 0 ? (
            <p className="muted">No repository is watched.</p>
          ) : null}
          <ul className="watched">
            {loaded.value.status.repositories.items.map((scan) => (
              <Watched key={scan.repositoryId} scan={scan} watched={loaded.value.watched} />
            ))}
          </ul>
          <Pages
            label="Scanned repository pages"
            found={loaded.value.status.repositories}
            page={page}
            show={(next) => {
              setPage(next);
              heading.current?.focus();
            }}
          />
        </>
      ) : null}
    </section>
  );
}

function progress({
  scanning,
  lastFinishedAt,
}: {
  scanning: boolean;
  lastFinishedAt: string | null;
}) {
  if (scanning) {
    return 'Scanning for pull requests…';
  }
  if (lastFinishedAt) {
    return `Last scan finished ${new Date(lastFinishedAt).toLocaleString()}.`;
  }
  return 'No scan has finished yet.';
}

function Watched({ scan, watched }: { scan: RepositoryScan; watched: Repository[] }) {
  const repository = watched.find((one) => one.id === scan.repositoryId);
  const name = repository ? `${repository.owner}/${repository.name}` : 'A repository just changed';

  return (
    <li aria-label={name}>
      <strong>{name}</strong>
      {scan.dailyLimitReached ? (
        <p>Daily review limit reached. No new review is queued for now.</p>
      ) : null}
      {scan.error !== null ? <p className="danger text">{scan.error}</p> : null}
    </li>
  );
}
