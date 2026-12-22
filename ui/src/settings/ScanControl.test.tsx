import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { SCAN_POLL_MS, ScanControl } from './ScanControl';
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
  answer({ scan_now: refuse('a scan is already running') });
  render(<ScanControl />);
  await screen.findByText('All repositories');

  press();

  expect(await screen.findByRole('alert')).toHaveTextContent('Scan refused: a scan is already');
  expect(screen.getByRole('button', { name: 'Scan now' })).toBeEnabled();
});

test('a scan refused for the daily limit is shown as refused', async () => {
  answer({ scan_now: refuse('every repository has reached its daily review limit') });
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
