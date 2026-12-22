import type { Page } from '@playwright/test';

export const hoursAgo = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();

export async function filterByStatus(page: Page, reviews: { status: string }[]) {
  await page.addInitScript((all) => {
    const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } })
      .__TAURI_INTERNALS__;
    type Invoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;
    const original = internals.invoke;
    internals.invoke = (command, args) => {
      if (command !== 'list_reviews') return original(command, args);
      const status = args?.status;
      const items = status ? all.filter((review) => review.status === status) : all;
      return Promise.resolve({ items, total: items.length, page: 1, perPage: 20 });
    };
  }, reviews);
}

export const pageOf = (items: unknown[], extra: Record<string, unknown> = {}) => ({
  items,
  total: items.length,
  page: 1,
  perPage: 20,
  ...extra,
});

export const stepsOf = (count: number, truncated = false) =>
  pageOf(
    Array.from({ length: count }, (_, at) => ({
      id: `step-${at + 1}`,
      position: at + 1,
      tool: ['read_file', 'grep', 'read_file', 'list_dir', 'read_file'][at % 5],
      target: ['src/session.rs', 'expire', 'src/middleware.rs', 'src', 'tests/session.rs'][at % 5],
      outcome: at === 3 ? 'error' : 'ok',
    })),
    { truncated },
  );
