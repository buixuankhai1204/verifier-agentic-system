import { FindingsSection, type DraftingContext } from './Findings';
import { Timeline } from './Timeline';
import type { Review } from './api';

interface ReviewDetailProps {
  review: Review;
  drafting: DraftingContext;
  focusToggle: () => void;
  changed: () => void;
}

export function ReviewDetail({ review, drafting, focusToggle, changed }: ReviewDetailProps) {
  return (
    <div className="details">
      {review.summary ? <p className="text">{review.summary}</p> : null}
      <FindingsSection
        reviewId={review.id}
        status={review.status}
        drafting={drafting}
        focusToggle={focusToggle}
      />
      <Timeline reviewId={review.id} running={review.status === 'running'} changed={changed} />
      <Entries title="Files read" entries={review.filesRead} />
      <Entries title="Files skipped" entries={review.filesSkipped} />
      <Entries title="Related code skipped" entries={review.relatedSkipped} />
      <Entries title="Checks applied" entries={review.checksApplied} />
      {review.notes.length > 0 ? <Entries title="Notes" entries={review.notes} /> : null}
    </div>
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
