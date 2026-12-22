import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { ALREADY_SCANNING, DAILY_LIMIT_REACHED, SCAN_POLL_MS, ScanControl } from './ScanControl';
import { answer, refuse, repository } from './testing';

const status = (scanning: boolean) => ({
  scanning,
  lastFinishedAt: null,
  repositories: { items: [], total: 0, page: 1, perPage: 20 },
});

const press = () => fireEvent.click(screen.getByRole('button', { name: /Scan now|Scanning/ }));

beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }));
afterEach(() => vi.useRealTimers());

test('scan now for all repositories starts a scan and shows it running', async () => {
  let scanning = false;
  const calls = answer({
    scan_status: () => status(scanning),
    scan_now: () => {
      scanning = true;
      return { started: true };
    },
  });
  render(<ScanControl />);
  await screen.findByText('All repositories');

  press();

  expect(await screen.findByRole('button', { name: 'Scanning…' })).toBeDisabled();
  expect(calls).toContainEqual({ command: 'scan_now', args: {} });
});

test('a scan that ends is shown idle again after the next poll', async () => {
  let scanning = true;
  answer({ scan_status: () => status(scanning) });
  render(<ScanControl />);
  expect(await screen.findByRole('button', { name: 'Scanning…' })).toBeDisabled();

  scanning = false;
  await act(() => vi.advanceTimersByTimeAsync(SCAN_POLL_MS));

  expect(await screen.findByRole('button', { name: 'Scan now' })).toBeEnabled();
});

test('one repository can be scanned by its id', async () => {
  const calls = answer({
    list_repositories: () => ({
      items: [repository('web')],
      total: 1,
      page: 1,
      perPage: 20,
    }),
    scan_now: () => ({ started: true }),
  });
  render(<ScanControl />);
  fireEvent.change(await screen.findByLabelText('Repository'), { target: { value: 'web' } });

  press();
  await screen.findByText('Scan started.');

  expect(calls).toContainEqual({ command: 'scan_now', args: { repositoryId: 'web' } });
});

test('a scan refused because one is running says so and keeps the button usable', async () => {
  answer({ scan_now: refuse(ALREADY_SCANNING) });
  render(<ScanControl />);
  await screen.findByText('All repositories');

  press();

  expect(await screen.findByRole('alert')).toHaveTextContent(`Scan refused: ${ALREADY_SCANNING}`);
  expect(screen.getByRole('button', { name: 'Scan now' })).toBeEnabled();
});

test('a scan refused for the daily limit is shown as refused', async () => {
  answer({ scan_now: refuse(DAILY_LIMIT_REACHED) });
  render(<ScanControl />);
  await screen.findByText('All repositories');

  press();

  expect(await screen.findByRole('alert')).toHaveTextContent('Scan refused');
});

test('a scan that fails names the reason as a failure', async () => {
  answer({ scan_now: refuse('the GitHub token could not be read: locked') });
  render(<ScanControl />);
  await screen.findByText('All repositories');

  press();

  expect(await screen.findByRole('alert')).toHaveTextContent(
    'Scan failed: the GitHub token could not be read: locked',
  );
});

test('a second press while the start is pending sends one request', async () => {
  const calls = answer({ scan_now: () => new Promise(() => {}) });
  render(<ScanControl />);
  await screen.findByText('All repositories');

  press();
  press();

  expect(calls.filter((call) => call.command === 'scan_now')).toHaveLength(1);
});

test('a scan state that cannot be read shows the shared error and retries', async () => {
  let reads = 0;
  answer({
    scan_status: () =>
      reads++ === 0 ? Promise.reject('the database failed: busy') : status(false),
  });
  render(<ScanControl />);

  expect(await screen.findByRole('alert')).toHaveTextContent('the database failed: busy');
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

  expect(await screen.findByRole('button', { name: 'Scan now' })).toBeEnabled();
});

test('the scan state shows a loading placeholder first', () => {
  answer({ scan_status: () => new Promise(() => {}) });
  render(<ScanControl />);

  expect(screen.getByText('Loading scan state…')).toBeInTheDocument();
});

test('a repository beyond the first page can be picked for a single scan', async () => {
  const names = Array.from({ length: 25 }, (_, index) => `repo${index}`);
  const calls = answer({
    list_repositories: ({ page }) => {
      const from = ((page as number) - 1) * 20;
      return {
        items: names.slice(from, from + 20).map(repository),
        total: 25,
        page,
        perPage: 20,
      };
    },
    scan_now: () => ({ started: true }),
  });
  render(<ScanControl />);
  const chooser = await screen.findByLabelText('Repository');
  await screen.findByRole('option', { name: 'acme/repo24' });
  fireEvent.change(chooser, { target: { value: 'repo24' } });

  press();
  await screen.findByText('Scan started.');

  expect(calls).toContainEqual({ command: 'scan_now', args: { repositoryId: 'repo24' } });
});

test('with no watched repository the shared empty state says nothing is watched', async () => {
  answer();
  render(<ScanControl />);

  expect(await screen.findByText(/No repository is watched yet/)).toBeInTheDocument();
});
