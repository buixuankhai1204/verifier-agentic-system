import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { answer, never, refuse, repository } from '../settings/testing';
import type { RepositoryScan, ScanStatus } from './api';
import { Scanning, SCAN_POLL_MS } from './Scanning';
import { page } from './testing';

afterEach(() => {
  vi.useRealTimers();
});

const scan = (name: string, changed: Partial<RepositoryScan> = {}): RepositoryScan => ({
  repositoryId: name,
  dailyLimitReached: false,
  error: null,
  ...changed,
});

const status = (
  items: RepositoryScan[] = [scan('api')],
  changed: Partial<ScanStatus> = {},
): ScanStatus => ({
  scanning: false,
  lastFinishedAt: null,
  repositories: page(items),
  ...changed,
});

const watching = () => page([repository('api'), repository('web')]);

const watched = (name: string) => screen.getByRole('listitem', { name: `acme/${name}` });

const wait = (ms = SCAN_POLL_MS) => act(() => vi.advanceTimersByTimeAsync(ms));

test('a slow scan state says it is loading and is not asked for again meanwhile', async () => {
  vi.useFakeTimers();
  const calls = answer({ scan_status: never });
  render(<Scanning />);

  await wait(SCAN_POLL_MS * 3);

  expect(screen.getByText('Loading scan state…')).toBeInTheDocument();
  expect(calls.filter((call) => call.command === 'scan_status')).toHaveLength(1);
});

test('with nothing watched and no scan yet, both are said', async () => {
  answer();

  render(<Scanning />);

  expect(await screen.findByText('No repository is watched.')).toBeInTheDocument();
  expect(screen.getByText('No scan has finished yet.')).toBeInTheDocument();
});

test('a finished scan says when it finished', async () => {
  const lastFinishedAt = '2026-12-22T08:30:00+00:00';
  answer({ scan_status: () => status([], { lastFinishedAt }) });

  render(<Scanning />);

  const at = new Date(lastFinishedAt).toLocaleString();
  expect(await screen.findByText(`Last scan finished ${at}.`)).toBeInTheDocument();
});

test('a running scan is shown and the state follows it until it ends', async () => {
  vi.useFakeTimers();
  let asked = 0;
  answer({ scan_status: () => status([], { scanning: (asked += 1) === 1 }) });
  render(<Scanning />);

  await wait(0);
  expect(screen.getByText('Scanning for pull requests…')).toBeInTheDocument();
  await wait();

  expect(screen.queryByText('Scanning for pull requests…')).not.toBeInTheDocument();
  await wait();
  expect(asked).toBe(3);
});

test('leaving drops the pending ask for the scan state', async () => {
  vi.useFakeTimers();
  answer();
  const { unmount } = render(<Scanning />);
  await wait(0);
  expect(vi.getTimerCount()).toBe(1);

  unmount();

  expect(vi.getTimerCount()).toBe(0);
});

test('the daily limit is said for the repository that reached it', async () => {
  answer({
    list_repositories: watching,
    scan_status: () => status([scan('api', { dailyLimitReached: true }), scan('web')]),
  });

  render(<Scanning />);

  await screen.findByRole('listitem', { name: 'acme/api' });
  expect(watched('api')).toHaveTextContent('No new review is queued for now.');
  expect(watched('web')).not.toHaveTextContent('limit');
});

test('a repository error is shown for that repository only, as text', async () => {
  answer({
    list_repositories: watching,
    scan_status: () => status([scan('api'), scan('web', { error: '<img src=x> not found' })]),
  });

  render(<Scanning />);

  await screen.findByRole('listitem', { name: 'acme/web' });
  expect(within(watched('web')).getByText('<img src=x> not found')).toBeInTheDocument();
  expect(watched('api')).not.toHaveTextContent('not found');
  expect(document.querySelector('img')).toBeNull();
});

test('a status whose repository is no longer listed still shows its error', async () => {
  answer({ scan_status: () => status([scan('gone', { error: 'not found' })]) });

  render(<Scanning />);

  const item = await screen.findByRole('listitem', { name: 'A repository just changed' });
  expect(item).toHaveTextContent('not found');
});

test('a refused scan state says why and recovers on the next ask', async () => {
  vi.useFakeTimers();
  let asked = 0;
  answer({
    scan_status: () =>
      (asked += 1) === 1 ? refuse('the database is locked')() : status([], { scanning: true }),
  });
  render(<Scanning />);

  await wait(0);
  expect(screen.getByRole('alert')).toHaveTextContent('the database is locked');
  await wait();

  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(screen.getByText('Scanning for pull requests…')).toBeInTheDocument();
});

test('the next page of repositories can be asked for', async () => {
  const calls = answer({
    list_repositories: (args) => page([repository(`repo-${String(args.page)}`)], 21),
    scan_status: (args) => ({
      ...status(),
      repositories: { ...page([scan(`repo-${String(args.page)}`)], 21), page: args.page },
    }),
  });
  render(<Scanning />);

  fireEvent.click(await screen.findByRole('button', { name: 'Next page' }));

  expect(await screen.findByRole('listitem', { name: 'acme/repo-2' })).toBeInTheDocument();
  expect(calls.map((call) => call.args)).toEqual([
    { page: 1 },
    { page: 1 },
    { page: 2 },
    { page: 2 },
  ]);
  expect(screen.getByRole('heading', { name: 'Scanning' })).toHaveFocus();
});
