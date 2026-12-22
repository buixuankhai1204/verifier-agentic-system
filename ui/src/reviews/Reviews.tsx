import { useCallback, useRef, useState } from 'react';
import { ErrorRetry } from '../ui/ErrorRetry';
import { EmptyState } from '../ui/EmptyState';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded } from '../ui/useLoaded';
import { listReviews } from './api';
import { ReviewCard } from './ReviewCard';
import { Scanning } from './Scanning';
import './reviews.css';

export function Reviews() {
  const [page, setPage] = useState(1);
  const load = useCallback(() => listReviews(page), [page]);
  const { loaded, reload, retry } = useLoaded(load);
  const heading = useRef<HTMLHeadingElement>(null);

  function show(next: number) {
    setPage(next);
    heading.current?.focus();
  }

  return (
    <div className="reviews">
      <Scanning />
      <section aria-labelledby="reviews-heading">
        <h2 id="reviews-heading" ref={heading} tabIndex={-1}>
          Reviews
        </h2>
        {loaded.status === 'loading' ? <Skeleton label="Loading reviews…" /> : null}
        {loaded.status === 'failed' ? (
          <ErrorRetry
            reason={loaded.reason}
            retry={() => {
              retry();
              heading.current?.focus();
            }}
          />
        ) : null}
        {loaded.status === 'ready' ? (
          <>
            <div className="actions">
              <button type="button" className="secondary" onClick={reload}>
                Refresh reviews
              </button>
            </div>
            {loaded.value.total === 0 ? <EmptyState message="No review yet." /> : null}
            <ul className="cards">
              {loaded.value.items.map((review) => (
                <ReviewCard key={review.id} review={review} changed={reload} />
              ))}
            </ul>
            {loaded.value.total > loaded.value.perPage ? (
              <nav className="actions" aria-label="Review pages">
                <button
                  type="button"
                  className="secondary"
                  disabled={page === 1 || loaded.value.page !== page}
                  onClick={() => show(page - 1)}
                >
                  Previous page
                </button>
                <span>
                  Page {loaded.value.page} of {Math.ceil(loaded.value.total / loaded.value.perPage)}
                </span>
                <button
                  type="button"
                  className="secondary"
                  disabled={
                    page * loaded.value.perPage >= loaded.value.total || loaded.value.page !== page
                  }
                  onClick={() => show(page + 1)}
                >
                  Next page
                </button>
              </nav>
            ) : null}
          </>
        ) : null}
      </section>
    </div>
  );
}
