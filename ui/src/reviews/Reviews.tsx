import { useCallback, useRef, useState, type RefObject } from 'react';
import { Button } from '../ui/Button';
import { ErrorRetry } from '../ui/ErrorRetry';
import { EmptyState } from '../ui/EmptyState';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded } from '../ui/useLoaded';
import { listReviews, type ReviewStatus } from './api';
import { ReviewCard } from './ReviewCard';
import { Scanning } from './Scanning';
import './reviews.css';

const filters: [ReviewStatus, string][] = [
  ['queued', 'Waiting'],
  ['running', 'Being reviewed'],
  ['draft', 'Draft'],
  ['posting', 'Posting'],
  ['posted', 'Posted'],
  ['stale', 'Stale'],
  ['failed', 'Failed'],
];

const ALL = 'all';

const nameOf = (status: ReviewStatus) => filters.find(([id]) => id === status)?.[1] ?? status;

export function Reviews() {
  const [status, setStatus] = useState<ReviewStatus | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);

  return (
    <div className="reviews">
      <Scanning />
      <section aria-labelledby="reviews-heading">
        <h2 id="reviews-heading" ref={heading} tabIndex={-1}>
          Reviews
        </h2>
        <label className="review-filter">
          <span>Status</span>
          <select
            value={status ?? ALL}
            onChange={(event) =>
              setStatus(event.target.value === ALL ? null : (event.target.value as ReviewStatus))
            }
          >
            <option value={ALL}>All</option>
            {filters.map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <ReviewList
          key={status ?? ALL}
          status={status}
          heading={heading}
          showAll={() => {
            setStatus(null);
            heading.current?.focus();
          }}
        />
      </section>
    </div>
  );
}

interface ReviewListProps {
  status: ReviewStatus | null;
  heading: RefObject<HTMLHeadingElement | null>;
  showAll: () => void;
}

function ReviewList({ status, heading, showAll }: ReviewListProps) {
  const [page, setPage] = useState(1);
  const load = useCallback(() => listReviews(page, status), [page, status]);
  const { loaded, reload, retry } = useLoaded(load);

  function show(next: number) {
    setPage(next);
    heading.current?.focus();
  }

  if (loaded.status === 'loading') {
    return <Skeleton label="Loading reviews…" />;
  }
  if (loaded.status === 'failed') {
    return (
      <ErrorRetry
        reason={loaded.reason}
        retry={() => {
          retry();
          heading.current?.focus();
        }}
      />
    );
  }
  const { value } = loaded;
  return (
    <>
      <div className="actions">
        <p role="status" className="muted">
          {value.total} {value.total === 1 ? 'review' : 'reviews'}
          {status ? ` (${nameOf(status).toLowerCase()})` : ''}
        </p>
        <button type="button" className="secondary" onClick={reload}>
          Refresh reviews
        </button>
      </div>
      {value.total === 0 ? (
        status ? (
          <EmptyState
            message={`No ${nameOf(status).toLowerCase()} review.`}
            action={
              <Button variant="secondary" onClick={showAll}>
                Show all reviews
              </Button>
            }
          />
        ) : (
          <EmptyState
            message="No review yet."
            action={
              <p className="muted">
                Watch a repository in Settings. Reviews appear here after the next scan.
              </p>
            }
          />
        )
      ) : null}
      <ul className="cards">
        {value.items.map((review) => (
          <ReviewCard key={review.id} review={review} changed={reload} />
        ))}
      </ul>
      {value.total > value.perPage ? (
        <nav className="actions" aria-label="Review pages">
          <button
            type="button"
            className="secondary"
            disabled={page === 1 || value.page !== page}
            onClick={() => show(page - 1)}
          >
            Previous page
          </button>
          <span>
            Page {value.page} of {Math.ceil(value.total / value.perPage)}
          </span>
          <button
            type="button"
            className="secondary"
            disabled={page * value.perPage >= value.total || value.page !== page}
            onClick={() => show(page + 1)}
          >
            Next page
          </button>
        </nav>
      ) : null}
    </>
  );
}
