import { useCallback, useId, useMemo, useRef, useState } from 'react';
import { Chip } from '../ui/Chip';
import { done, failed, Status, type Outcome } from '../ui/Status';
import {
  postReview,
  reviewNow,
  type Complexity,
  type ListedReview,
  type Review,
  type ReviewStatus,
} from './api';
import { ageOf } from './age';
import { ReviewDetail } from './ReviewDetail';

const statusNames: Record<ReviewStatus, string> = {
  queued: 'Waiting to be reviewed',
  running: 'Being reviewed',
  draft: 'Draft',
  posting: 'Posting',
  posted: 'Posted',
  stale: 'Stale',
  failed: 'Failed',
};

const complexityNames: Record<Complexity, string> = {
  low: 'Small pull request',
  medium: 'Medium pull request',
  high: 'Large pull request',
};

const hasDetails = (status: ReviewStatus) => status !== 'queued';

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

interface Answered {
  status: ReviewStatus;
  outcome: Outcome;
}

function postedResult(review: Review): Answered {
  const outcome =
    review.status === 'posted'
      ? done('Posted to GitHub.')
      : failed(explanation(review) ?? 'Not posted.');
  return { status: review.status, outcome };
}

const queuedResult = (review: Review): Answered => ({
  status: review.status,
  outcome: done('Queued for review.'),
});

const toneOf = (status: ReviewStatus) =>
  status === 'posted'
    ? 'success'
    : status === 'failed' || status === 'stale'
      ? 'danger'
      : 'neutral';

export function ReviewCard({ review, changed }: { review: ListedReview; changed: () => void }) {
  const [now] = useState(Date.now);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [sending, setSending] = useState(false);
  const [editors, setEditors] = useState(0);
  const [answered, setAnswered] = useState<{ from: ListedReview; to: Review } | null>(null);
  const [result, setResult] = useState<Answered | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const action = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const holdId = useId();
  const current = useMemo(
    () => (answered?.from === review ? { ...review, ...answered.to } : review),
    [answered, review],
  );
  const outcome = result?.status === current.status ? result.outcome : null;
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

  const send = (
    command: (reviewId: string) => Promise<Review>,
    resultOf: (sent: Review) => Answered,
    refusal: string,
  ) =>
    exclusively(async () => {
      setSending(true);
      setResult(null);
      try {
        const sent = await command(review.id);
        if (document.activeElement === action.current) {
          heading.current?.focus();
        }
        setAnswered({ from: review, to: sent });
        setResult(resultOf(sent));
      } catch (reason) {
        setResult({ status: review.status, outcome: failed(`${refusal}: ${String(reason)}`) });
      }
      setSending(false);
      changed();
    });

  return (
    <li>
      <article aria-labelledby={titleId}>
        <h3 id={titleId} ref={heading} tabIndex={-1}>
          #{current.number} {current.title}
        </h3>
        <p className="review-meta muted">
          <Chip tone={toneOf(current.status)}>{statusNames[current.status]}</Chip>
          <span>{current.repository}</span>
          <time dateTime={current.createdAt} title={current.createdAt}>
            {ageOf(current.createdAt, now)}
          </time>
          <span>commit {shortSha(current.headSha)}</span>
        </p>
        {current.complexity || current.routedModel ? (
          <p className="review-meta muted" aria-label="Routing">
            {current.complexity ? <Chip>{complexityNames[current.complexity]}</Chip> : null}
            {current.routedModel ? <Chip>Routed to {current.routedModel}</Chip> : null}
          </p>
        ) : null}
        {why && why !== outcome?.text ? (
          <p className={current.status === 'failed' || draft ? 'danger' : undefined}>{why}</p>
        ) : null}
        {hasDetails(current.status) ? (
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
                  ref={action}
                  type="button"
                  aria-describedby={held ? `${titleId} ${holdId}` : titleId}
                  aria-disabled={busy || held}
                  onClick={() => {
                    if (!held) {
                      void send(postReview, postedResult, 'Not posted');
                    }
                  }}
                >
                  {sending ? 'Posting…' : 'Post review'}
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
        {current.status === 'failed' ? (
          <div className="actions">
            <button
              ref={action}
              type="button"
              aria-describedby={titleId}
              aria-disabled={busy}
              onClick={() => void send(reviewNow, queuedResult, 'Not queued')}
            >
              {sending ? 'Queueing…' : 'Review now'}
            </button>
          </div>
        ) : null}
        <Status outcome={outcome} />
        {open && hasDetails(current.status) ? (
          <ReviewDetail
            review={current}
            drafting={draft ? { busy, exclusively, holdPosting, changed } : null}
            focusToggle={() => toggle.current?.focus()}
            changed={changed}
          />
        ) : null}
      </article>
    </li>
  );
}
