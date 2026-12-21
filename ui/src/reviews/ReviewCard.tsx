import { useCallback, useId, useRef, useState } from 'react';
import { done, failed, LoadFailed, Status, type Outcome } from '../settings/Status';
import { useLoaded } from '../settings/useLoaded';
import { allFindings, postReview, type Finding, type Review, type ReviewStatus } from './api';
import { Candidate, Comment, type Drafting } from './Comment';

const statusNames: Record<ReviewStatus, string> = {
  queued: 'Waiting to be reviewed',
  running: 'Being reviewed',
  draft: 'Draft',
  posting: 'Posting',
  posted: 'Posted',
  stale: 'Stale',
  failed: 'Failed',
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
    return `Not posted: ${reason}`;
  }
  return null;
}

interface PostResult {
  status: ReviewStatus | null;
  asked: Review;
  outcome: Outcome;
}

function resultOf(asked: Review, review: Review): PostResult {
  const outcome =
    review.status === 'posted'
      ? done('Posted to GitHub.')
      : failed(explanation(review) ?? 'Not posted.');
  return { status: review.status, asked, outcome };
}

export function ReviewCard({ review, changed }: { review: Review; changed: () => void }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [posting, setPosting] = useState(false);
  const [editors, setEditors] = useState(0);
  const [answered, setAnswered] = useState<{ from: Review; to: Review } | null>(null);
  const [result, setResult] = useState<PostResult | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const post = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const holdId = useId();
  const current = answered?.from === review ? answered.to : review;
  if (result && result.status === null && result.asked !== review) {
    setResult({ ...result, status: review.status });
  }
  const outcome =
    result && (result.status === null || result.status === current.status) ? result.outcome : null;
  const why = explanation(current);
  const held = editors > 0;
  const draft = current.status === 'draft';

  async function exclusively(work: () => Promise<void>) {
    if (busy) {
      return;
    }
    setBusy(true);
    await work();
    setBusy(false);
  }

  const holdPosting = useCallback(() => {
    setEditors((count) => count + 1);
    return () => setEditors((count) => count - 1);
  }, []);

  const send = () =>
    exclusively(async () => {
      setPosting(true);
      setResult(null);
      try {
        const sent = await postReview(review.id);
        if (document.activeElement === post.current) {
          heading.current?.focus();
        }
        setAnswered({ from: review, to: sent });
        setResult(resultOf(review, sent));
      } catch (reason) {
        setResult({
          status: null,
          asked: review,
          outcome: failed(`Not posted: ${String(reason)}`),
        });
      }
      setPosting(false);
      changed();
    });

  return (
    <li>
      <article aria-labelledby={titleId}>
        <h3 id={titleId} ref={heading} tabIndex={-1}>
          #{current.number} {current.title}
        </h3>
        <p className="muted">
          {statusNames[current.status]} · commit {shortSha(current.headSha)}
        </p>
        {why && why !== outcome?.text ? (
          <p className={current.status === 'failed' || draft ? 'danger' : undefined}>{why}</p>
        ) : null}
        {hasDraft.has(current.status) ? (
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
              {draft ? (
                <button
                  ref={post}
                  type="button"
                  aria-describedby={held ? `${titleId} ${holdId}` : titleId}
                  aria-disabled={busy || held}
                  onClick={() => {
                    if (!held) {
                      void send();
                    }
                  }}
                >
                  {posting ? 'Posting…' : 'Post review'}
                </button>
              ) : null}
            </div>
            {draft && held ? (
              <p id={holdId} className="muted">
                Save or cancel the open edit before posting.
              </p>
            ) : null}
          </>
        ) : null}
        <Status outcome={outcome} />
        {hasDraft.has(current.status) && open ? (
          <Details
            review={current}
            drafting={draft ? { busy, exclusively, holdPosting, changed } : null}
            focusToggle={() => toggle.current?.focus()}
          />
        ) : null}
      </article>
    </li>
  );
}

interface DetailsProps {
  review: Review;
  drafting: Omit<Drafting, 'focusComments'> | null;
  focusToggle: () => void;
}

function Details({ review, drafting, focusToggle }: DetailsProps) {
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
      {loaded.status === 'ready' ? <Findings found={loaded.value} drafting={drafting} /> : null}
      <Entries title="Files read" entries={review.filesRead} />
      <Entries title="Files skipped" entries={review.filesSkipped} />
      <Entries title="Related code skipped" entries={review.relatedSkipped} />
      <Entries title="Checks applied" entries={review.checksApplied} />
      {review.notes.length > 0 ? <Entries title="Notes" entries={review.notes} /> : null}
    </div>
  );
}

function Findings({ found, drafting }: { found: Finding[]; drafting: DetailsProps['drafting'] }) {
  const [edits, setEdits] = useState<{ from: Finding[]; to: Finding[] } | null>(null);
  const findings = edits?.from === found ? edits.to : found;

  const apply = (change: (findings: Finding[]) => Finding[]) =>
    setEdits((last) => ({ from: found, to: change(last?.from === found ? last.to : found) }));

  return (
    <>
      <Comments
        findings={findings.filter((one) => one.rejectionReason === null)}
        drafting={drafting}
        saved={(saved) => apply((all) => all.map((one) => (one.id === saved.id ? saved : one)))}
        removed={(id) => apply((all) => all.filter((one) => one.id !== id))}
      />
      <Rejected findings={findings.filter((one) => one.rejectionReason !== null)} />
    </>
  );
}

interface CommentsProps {
  findings: Finding[];
  drafting: DetailsProps['drafting'];
  saved: (finding: Finding) => void;
  removed: (id: string) => void;
}

function Comments({ findings, drafting, saved, removed }: CommentsProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  const focusComments = () => heading.current?.focus();

  return (
    <>
      <h4 ref={heading} tabIndex={-1}>
        Comments
      </h4>
      {findings.length === 0 ? <p className="muted">None.</p> : null}
      <ul>
        {findings.map((finding) => (
          <li key={finding.id}>
            <Comment
              finding={finding}
              drafting={drafting && { ...drafting, focusComments }}
              saved={saved}
              removed={() => removed(finding.id)}
            />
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
