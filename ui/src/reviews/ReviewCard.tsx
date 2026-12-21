import { useCallback, useId, useRef, useState } from 'react';
import { LoadFailed } from '../settings/Status';
import { useLoaded } from '../settings/useLoaded';
import { allFindings, type Finding, type Review, type ReviewStatus, type Severity } from './api';

const statusNames: Record<ReviewStatus, string> = {
  queued: 'Waiting to be reviewed',
  running: 'Being reviewed',
  draft: 'Draft',
  posting: 'Posting',
  posted: 'Posted',
  stale: 'Stale',
  failed: 'Failed',
};

const severityNames: Record<Severity, string> = {
  blocker: 'Blocker',
  shouldFix: 'Should fix',
  nit: 'Nit',
  question: 'Question',
};

const hasDraft: ReadonlySet<ReviewStatus> = new Set(['draft', 'posting', 'posted', 'stale']);

const shortSha = (sha: string) => sha.slice(0, 7);

function explanation({ status, reason, headSha }: Review) {
  if (status === 'stale') {
    return `Not posted: the pull request got a new commit after this review of ${shortSha(headSha)}.`;
  }
  if (status === 'failed') {
    return reason ?? 'No reason was recorded.';
  }
  if (status === 'queued' && reason) {
    return `The last attempt failed: ${reason}`;
  }
  if (status === 'draft' && reason) {
    return `Last problem: ${reason}`;
  }
  return null;
}

export function ReviewCard({ review }: { review: Review }) {
  const [open, setOpen] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const why = explanation(review);

  return (
    <li>
      <article aria-labelledby={titleId}>
        <h3 id={titleId}>
          #{review.number} {review.title}
        </h3>
        <p className="muted">
          {statusNames[review.status]} · commit {shortSha(review.headSha)}
        </p>
        {why ? <p className={review.status === 'failed' ? 'danger' : undefined}>{why}</p> : null}
        {hasDraft.has(review.status) ? (
          <>
            <div className="actions">
              <button
                ref={toggle}
                type="button"
                className="secondary"
                aria-expanded={open}
                aria-describedby={titleId}
                onClick={() => setOpen(!open)}
              >
                {open ? 'Hide details' : 'Show details'}
              </button>
            </div>
            {open ? <Details review={review} focusToggle={() => toggle.current?.focus()} /> : null}
          </>
        ) : null}
      </article>
    </li>
  );
}

function Details({ review, focusToggle }: { review: Review; focusToggle: () => void }) {
  const load = useCallback(() => allFindings(review.id), [review]);
  const { loaded, retry } = useLoaded(load);

  return (
    <div className="details">
      {review.summary ? <p className="text">{review.summary}</p> : null}
      {loaded.status === 'loading' ? <p>Loading comments…</p> : null}
      {loaded.status === 'failed' ? (
        <LoadFailed
          reason={loaded.reason}
          retry={() => {
            retry();
            focusToggle();
          }}
        />
      ) : null}
      {loaded.status === 'ready' ? (
        <>
          <Comments findings={loaded.value.filter((one) => one.rejectionReason === null)} />
          <Rejected findings={loaded.value.filter((one) => one.rejectionReason !== null)} />
        </>
      ) : null}
      <Entries title="Files read" entries={review.filesRead} />
      <Entries title="Files skipped" entries={review.filesSkipped} />
      <Entries title="Related code skipped" entries={review.relatedSkipped} />
      <Entries title="Checks applied" entries={review.checksApplied} />
      {review.notes.length > 0 ? <Entries title="Notes" entries={review.notes} /> : null}
    </div>
  );
}

function Comments({ findings }: { findings: Finding[] }) {
  return (
    <>
      <h4>Comments</h4>
      {findings.length === 0 ? <p className="muted">None.</p> : null}
      <ul>
        {findings.map((finding) => (
          <li key={finding.id}>
            <Candidate finding={finding} />
          </li>
        ))}
      </ul>
    </>
  );
}

function Rejected({ findings }: { findings: Finding[] }) {
  return (
    <>
      <h4>Rejected candidates</h4>
      {findings.length === 0 ? <p className="muted">None.</p> : null}
      <ul>
        {findings.map((finding) => (
          <li key={finding.id}>
            <Candidate finding={finding} />
            <p className="text">Rejected because: {finding.rejectionReason}</p>
          </li>
        ))}
      </ul>
    </>
  );
}

function Candidate({ finding }: { finding: Finding }) {
  return (
    <>
      <p>
        <strong>{severityNames[finding.severity]}</strong>
        {finding.path === null ? null : (
          <>
            {' '}
            <code>
              {finding.path}:{finding.line}
            </code>
            {finding.side === 'left' ? ' (removed line)' : null}
          </>
        )}
      </p>
      <p className="text">{finding.body}</p>
      {finding.scenario ? <p className="text muted">Scenario: {finding.scenario}</p> : null}
    </>
  );
}

function Entries({ title, entries }: { title: string; entries: string[] }) {
  return (
    <>
      <h4>{title}</h4>
      {entries.length === 0 ? <p className="muted">None.</p> : null}
      <ul>
        {entries.map((entry, at) => (
          <li key={at}>{entry}</li>
        ))}
      </ul>
    </>
  );
}
