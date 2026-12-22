import { useCallback, useRef, useState, type SyntheticEvent } from 'react';
import { addRepository, listRepositories, updateRepository, type Repository } from './api';
import { notifySetupChanged } from '../onboarding/setupChanged';
import { done, failed, Status, type Outcome } from '../ui/Status';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Chip } from '../ui/Chip';
import { Field } from '../ui/Field';
import { ErrorRetry } from '../ui/ErrorRetry';
import { EmptyState } from '../ui/EmptyState';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded } from '../ui/useLoaded';

export function Repositories() {
  const [page, setPage] = useState(1);
  const load = useCallback(() => listRepositories(page), [page]);
  const { loaded, reload, retry } = useLoaded(load);
  const heading = useRef<HTMLHeadingElement>(null);

  function show(next: number) {
    setPage(next);
    heading.current?.focus();
  }

  return (
    <section aria-labelledby="repositories-heading">
      <h2 id="repositories-heading" ref={heading} tabIndex={-1}>
        Watched repositories
      </h2>
      <AddRepository added={reload} />
      {loaded.status === 'loading' ? <Skeleton label="Loading repositories…" /> : null}
      {loaded.status === 'failed' ? <ErrorRetry reason={loaded.reason} retry={retry} /> : null}
      {loaded.status === 'ready' && loaded.value.total === 0 ? (
        <EmptyState
          message="No repository is watched yet."
          action={<p className="muted">Enter the owner and name above to watch one.</p>}
        />
      ) : null}
      {loaded.status === 'ready' && loaded.value.total > 0 ? (
        <>
          <ul className="repositories">
            {loaded.value.items.map((repository) => (
              <RepositoryRow key={repository.id} repository={repository} />
            ))}
          </ul>
          {loaded.value.total > loaded.value.perPage ? (
            <nav className="actions" aria-label="Repository pages">
              <Button
                variant="secondary"
                disabled={page === 1 || loaded.value.page !== page}
                onClick={() => show(page - 1)}
              >
                Previous page
              </Button>
              <span>
                Page {loaded.value.page} of {Math.ceil(loaded.value.total / loaded.value.perPage)}
              </span>
              <Button
                variant="secondary"
                disabled={
                  page * loaded.value.perPage >= loaded.value.total || loaded.value.page !== page
                }
                onClick={() => show(page + 1)}
              >
                Next page
              </Button>
            </nav>
          ) : null}
        </>
      ) : null}
    </section>
  );
}

function AddRepository({ added }: { added: () => void }) {
  const [owner, setOwner] = useState('');
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const first = useRef<HTMLInputElement>(null);

  async function submit(event: SyntheticEvent) {
    event.preventDefault();
    setBusy(true);
    setOutcome(null);
    try {
      const repository = await addRepository(owner, name);
      setOwner('');
      setName('');
      setOutcome(
        done(
          `Watching ${repository.owner}/${repository.name}. Code from its pull requests is sent to the AI provider.`,
        ),
      );
      added();
      notifySetupChanged();
    } catch (reason) {
      setOutcome(failed(reason));
    }
    setBusy(false);
    first.current?.focus();
  }

  return (
    <form onSubmit={(event) => void submit(event)}>
      <Field
        label="Owner"
        ref={first}
        data-setup="repository"
        required
        readOnly={busy}
        autoCapitalize="off"
        spellCheck={false}
        value={owner}
        onChange={(event) => {
          setOwner(event.target.value);
          setOutcome(null);
        }}
      />
      <Field
        label="Repository"
        required
        readOnly={busy}
        autoCapitalize="off"
        spellCheck={false}
        value={name}
        onChange={(event) => {
          setName(event.target.value);
          setOutcome(null);
        }}
      />
      <p id="code-leaves" className="note">
        Watching a repository sends code from its pull requests to the AI provider you chose.
      </p>
      <div className="actions">
        <Button type="submit" disabled={busy} aria-describedby="code-leaves">
          Watch repository
        </Button>
      </div>
      <Status outcome={outcome} />
    </form>
  );
}

function RepositoryRow({ repository }: { repository: Repository }) {
  const [edited, setEdited] = useState(repository);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const pattern = useRef<HTMLInputElement>(null);
  const fullName = `${repository.owner}/${repository.name}`;

  function edit(change: Partial<Repository>) {
    setEdited({ ...edited, ...change });
    setOutcome(null);
  }

  async function submit(event: SyntheticEvent) {
    event.preventDefault();
    setBusy(true);
    setOutcome(null);
    try {
      setEdited(await updateRepository(edited));
      setOutcome(done(`${fullName} saved.`));
    } catch (reason) {
      setOutcome(failed(reason));
    }
    setBusy(false);
    pattern.current?.focus();
  }

  return (
    <li>
      <Card>
        <form aria-label={fullName} onSubmit={(event) => void submit(event)}>
          <h3>{fullName}</h3>
          <Chip tone={edited.autoPost ? 'success' : 'neutral'}>
            {edited.autoPost ? 'Posts without asking' : 'Asks before posting'}
          </Chip>
          <Field
            label="Branch pattern"
            ref={pattern}
            required
            readOnly={busy}
            spellCheck={false}
            value={edited.branchPattern}
            onChange={(event) => edit({ branchPattern: event.target.value })}
          />
          <label className="check">
            <input
              type="checkbox"
              disabled={busy}
              checked={edited.autoPost}
              onChange={(event) => edit({ autoPost: event.target.checked })}
            />
            Post reviews without asking me
          </label>
          <div className="actions">
            <Button type="submit" disabled={busy}>
              Save repository
            </Button>
          </div>
          <Status outcome={outcome} />
        </form>
      </Card>
    </li>
  );
}
