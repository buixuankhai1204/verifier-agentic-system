import type { Page } from './settings/api';

interface Props {
  label: string;
  loaded: Page<unknown>;
  page: number;
  show: (page: number) => void;
}

export function Pages({ label, loaded, page, show }: Props) {
  if (loaded.total <= loaded.perPage) {
    return null;
  }
  return (
    <nav className="actions" aria-label={label}>
      <button
        type="button"
        className="secondary"
        disabled={page === 1 || loaded.page !== page}
        onClick={() => show(page - 1)}
      >
        Previous page
      </button>
      <span>
        Page {loaded.page} of {Math.ceil(loaded.total / loaded.perPage)}
      </span>
      <button
        type="button"
        className="secondary"
        disabled={page * loaded.perPage >= loaded.total || loaded.page !== page}
        onClick={() => show(page + 1)}
      >
        Next page
      </button>
    </nav>
  );
}
