import type { Page } from '../settings/api';

export function Pages({
  label,
  found,
  page,
  show,
  disabled = false,
}: {
  label: string;
  found: Page<unknown>;
  page: number;
  show: (next: number) => void;
  disabled?: boolean;
}) {
  if (found.total <= found.perPage) {
    return null;
  }
  const moving = disabled || found.page !== page;
  return (
    <nav className="actions" aria-label={label}>
      <button
        type="button"
        className="secondary"
        disabled={moving || page === 1}
        onClick={() => show(page - 1)}
      >
        Previous page
      </button>
      <span>
        Page {found.page} of {Math.ceil(found.total / found.perPage)}
      </span>
      <button
        type="button"
        className="secondary"
        disabled={moving || page * found.perPage >= found.total}
        onClick={() => show(page + 1)}
      >
        Next page
      </button>
    </nav>
  );
}
