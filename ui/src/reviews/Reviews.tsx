import { useCallback, useRef, useState } from 'react';
import { Pages } from '../Pages';
import { LoadFailed } from '../settings/Status';
import { useLoaded } from '../settings/useLoaded';
import '../settings/settings.css';
import { listReviews } from './api';
import { ReviewCard } from './ReviewCard';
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
      <section aria-labelledby="reviews-heading">
        <h2 id="reviews-heading" ref={heading} tabIndex={-1}>
          Reviews
        </h2>
        {loaded.status === 'loading' ? <p>Loading reviews…</p> : null}
        {loaded.status === 'failed' ? (
          <LoadFailed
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
            {loaded.value.total === 0 ? <p className="muted">No review yet.</p> : null}
            <ul className="cards">
              {loaded.value.items.map((review) => (
                <ReviewCard key={review.id} review={review} />
              ))}
            </ul>
            <Pages label="Review pages" loaded={loaded.value} page={page} show={show} />
          </>
        ) : null}
      </section>
    </div>
  );
}
