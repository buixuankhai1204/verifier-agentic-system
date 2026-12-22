import type { Page } from '../settings/api';
import { Button } from '../ui/Button';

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
      <Button variant="secondary" disabled={moving || page === 1} onClick={() => show(page - 1)}>
        Previous page
      </Button>
      <span>
        Page {found.page} of {Math.ceil(found.total / found.perPage)}
      </span>
      <Button
        variant="secondary"
        disabled={moving || page * found.perPage >= found.total}
        onClick={() => show(page + 1)}
      >
        Next page
      </Button>
    </nav>
  );
}
