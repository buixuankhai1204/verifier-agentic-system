import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { Repositories } from './Repositories';
import { answer, never, refuse, repository } from './testing';

function watch(owner: string, name: string) {
  fireEvent.change(screen.getByLabelText('Owner'), { target: { value: owner } });
  fireEvent.change(screen.getByLabelText('Repository'), { target: { value: name } });
  fireEvent.click(screen.getByRole('button', { name: 'Watch repository' }));
}

const listed = (names: string[], total = names.length, page = 1) => ({
  items: names.map(repository),
  total,
  page,
  perPage: 20,
});

test('adding says code is sent to the AI provider, before and after', async () => {
  let added = false;
  const calls = answer({
    add_repository: () => {
      added = true;
      return repository('web');
    },
    list_repositories: () => listed(added ? ['web'] : []),
  });
  render(<Repositories />);
  expect(screen.getByRole('button', { name: 'Watch repository' })).toHaveAccessibleDescription(
    /sends code .* to the AI provider/,
  );
  await screen.findByText('No repository is watched yet.');

  watch('acme', 'web');

  expect(await screen.findByRole('form', { name: 'acme/web' })).toBeInTheDocument();
  expect(screen.getByText(/Watching acme\/web\./)).toHaveTextContent('sent to the AI provider');
  expect(screen.getByLabelText('Owner')).toHaveValue('');
  expect(screen.getByLabelText('Owner')).toHaveFocus();
  expect(calls).toContainEqual({
    command: 'add_repository',
    args: { owner: 'acme', name: 'web' },
  });
});

test('a refused repository says why and keeps what was typed', async () => {
  answer({ add_repository: refuse('this repository is already watched') });
  render(<Repositories />);

  watch('acme', 'web');

  expect(await screen.findByRole('alert')).toHaveTextContent('already watched');
  expect(screen.getByLabelText('Owner')).toHaveValue('acme');
});

test('a repository being added cannot be added twice', async () => {
  const calls = answer({ add_repository: never });
  render(<Repositories />);

  watch('acme', 'web');
  fireEvent.click(screen.getByRole('button', { name: 'Watch repository' }));

  expect(calls.filter((call) => call.command === 'add_repository')).toHaveLength(1);
});

test('pattern and auto-post are saved for their repository', async () => {
  const calls = answer({
    list_repositories: () => listed(['web']),
    update_repository: (args) => ({ ...repository('web'), ...args, branchPattern: 'fix/*' }),
  });
  render(<Repositories />);
  const form = await screen.findByRole('form', { name: 'acme/web' });
  const pattern = within(form).getByLabelText('Branch pattern');

  fireEvent.change(pattern, { target: { value: ' fix/* ' } });
  fireEvent.click(within(form).getByRole('checkbox'));
  fireEvent.click(within(form).getByRole('button', { name: 'Save repository' }));

  expect(await within(form).findByText('acme/web saved.')).toBeInTheDocument();
  expect(pattern).toHaveValue('fix/*');
  expect(calls).toContainEqual({
    command: 'update_repository',
    args: { id: 'web', branchPattern: ' fix/* ', autoPost: true },
  });
});

test('a refused change says why on its repository', async () => {
  answer({
    list_repositories: () => listed(['web']),
    update_repository: refuse('the branch pattern is not a branch glob such as task/*'),
  });
  render(<Repositories />);
  const form = await screen.findByRole('form', { name: 'acme/web' });

  fireEvent.click(within(form).getByRole('button', { name: 'Save repository' }));

  expect(await within(form).findByRole('alert')).toHaveTextContent('not a branch glob');
});

test('the list is read page by page', async () => {
  const calls = answer({
    list_repositories: ({ page }) => (page === 1 ? listed(['api'], 21, 1) : listed(['web'], 21, 2)),
  });
  render(<Repositories />);
  await screen.findByText('Page 1 of 2');
  expect(screen.getByRole('button', { name: 'Previous page' })).toBeDisabled();

  fireEvent.click(screen.getByRole('button', { name: 'Next page' }));

  expect(await screen.findByText('Page 2 of 2')).toBeInTheDocument();
  expect(screen.getByRole('form', { name: 'acme/web' })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Next page' })).toBeDisabled();
  expect(screen.getByRole('heading', { name: 'Watched repositories' })).toHaveFocus();
  expect(calls).toContainEqual({ command: 'list_repositories', args: { page: 2 } });
});

test('a list that cannot be read can be tried again', async () => {
  let reads = 0;
  answer({
    list_repositories: () =>
      reads++ === 0 ? Promise.reject('the database failed: busy') : listed(['web']),
  });
  render(<Repositories />);
  expect(screen.getByText('Loading repositories…')).toBeInTheDocument();

  fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));

  expect(await screen.findByRole('form', { name: 'acme/web' })).toBeInTheDocument();
});

test('the page buttons wait while the next page is read', async () => {
  answer({
    list_repositories: ({ page }) => (page === 1 ? listed(['api'], 41, 1) : never()),
  });
  render(<Repositories />);

  fireEvent.click(await screen.findByRole('button', { name: 'Next page' }));

  expect(screen.getByRole('button', { name: 'Next page' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Previous page' })).toBeDisabled();
});

test('a slow earlier read does not replace the list read after adding', async () => {
  let finishFirst: (value: unknown) => void = () => {};
  let reads = 0;
  answer({
    add_repository: () => repository('web'),
    list_repositories: () =>
      reads++ === 0 ? new Promise((resolve) => (finishFirst = resolve)) : listed(['web']),
  });
  render(<Repositories />);
  watch('acme', 'web');
  await screen.findByRole('form', { name: 'acme/web' });

  await act(async () => finishFirst(listed([])));

  expect(screen.getByRole('form', { name: 'acme/web' })).toBeInTheDocument();
});

test('a list being read shows a busy placeholder', () => {
  answer({ list_repositories: never });
  render(<Repositories />);

  const busy = screen.getByText('Loading repositories…').closest('[aria-busy="true"]');
  expect(busy).not.toBeNull();
  expect(busy).toHaveAttribute('role', 'status');
});

test('an empty list names the next step', async () => {
  answer({ list_repositories: () => listed([]) });
  render(<Repositories />);

  const message = await screen.findByText('No repository is watched yet.');
  expect(message.closest('.ui-empty')).toHaveTextContent('Enter the owner and name above');
});

test('trying again replaces the error with the placeholder', async () => {
  let reads = 0;
  answer({
    list_repositories: () => (reads++ === 0 ? Promise.reject('the database failed') : never()),
  });
  render(<Repositories />);

  fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));

  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(screen.getByText('Loading repositories…')).toBeInTheDocument();
});

test('each repository is a card whose chip follows the auto-post choice', async () => {
  answer({ list_repositories: () => listed(['web']) });
  render(<Repositories />);

  const form = await screen.findByRole('form', { name: 'acme/web' });
  expect(form.closest('.ui-card')).not.toBeNull();
  expect(within(form).getByText('Asks before posting')).toHaveClass('ui-chip');
  fireEvent.click(within(form).getByLabelText('Post reviews without asking me'));
  expect(within(form).getByText('Posts without asking')).toHaveClass('ui-chip-success');
});
