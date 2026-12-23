import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { App } from './App';
import { answer, repository } from './settings/testing';

test('reviews is the default view and the navigation marks it as current', async () => {
  answer();

  render(<App />);

  const nav = screen.getByRole('navigation', { name: 'Views' });
  expect(within(nav).getByRole('button', { name: 'Reviews' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  expect(within(nav).getByRole('button', { name: 'Settings' })).not.toHaveAttribute('aria-current');
  expect(await screen.findByRole('heading', { level: 2, name: 'Reviews' })).toBeInTheDocument();
  expect(screen.queryByRole('heading', { level: 2, name: 'GitHub' })).not.toBeInTheDocument();
  expect(screen.queryByRole('heading', { level: 2, name: 'Lessons' })).not.toBeInTheDocument();
});

test('settings and lessons open from the navigation and mark the current view', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });

  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));
  expect(await screen.findByText('No repository is watched yet.')).toBeInTheDocument();
  for (const name of ['AI provider', 'GitHub', 'Watched repositories', 'Review preferences']) {
    expect(screen.getByRole('main')).toContainElement(
      screen.getByRole('heading', { level: 2, name }),
    );
  }
  expect(within(nav).getByRole('button', { name: 'Settings' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  expect(screen.queryByRole('heading', { level: 2, name: 'Reviews' })).not.toBeInTheDocument();

  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));
  expect(await screen.findByRole('heading', { level: 2, name: 'Lessons' })).toBeInTheDocument();
  expect(within(nav).getByRole('button', { name: 'Lessons' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  expect(within(nav).getByRole('button', { name: 'Settings' })).not.toHaveAttribute('aria-current');
});

test('a draft typed in settings survives a visit to lessons and back', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });

  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));
  fireEvent.change(await screen.findByLabelText('GitHub token'), {
    target: { value: 'draft-token' },
  });
  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));
  expect(screen.getByLabelText('GitHub token')).not.toBeVisible();
  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));

  expect(screen.getByLabelText('GitHub token')).toHaveValue('draft-token');
});

test('a checklist link opens settings and focuses the field', async () => {
  answer();
  render(<App />);

  fireEvent.click(await screen.findByRole('button', { name: 'Add repository' }));

  expect(screen.getByLabelText('Owner')).toHaveFocus();
  expect(
    within(screen.getByRole('navigation', { name: 'Views' })).getByRole('button', {
      name: 'Settings',
    }),
  ).toHaveAttribute('aria-current', 'page');
});

test('a checklist link focuses the field when settings is already open', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });
  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));

  fireEvent.click(await screen.findByRole('button', { name: 'Add repository' }));

  expect(screen.getByLabelText('Owner')).toHaveFocus();
});

test('a later navigation click does not move focus back to a checklist field', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });
  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Add repository' }));

  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));

  expect(screen.getByLabelText('Owner')).not.toHaveFocus();
  expect(screen.getByRole('main')).toHaveFocus();
});

test('opening lessons again reads the lessons and results again, not on leaving', async () => {
  let reads = 0;
  const calls = answer({
    list_repositories: () => ({ items: [repository('web')], total: 1, page: 1, perPage: 20 }),
    list_lessons: () => {
      const lesson = {
        id: 'one',
        repositoryId: 'web',
        status: 'proposed',
        text: reads ? 'After the scan' : 'Before the scan',
        path: null,
        evidence: [],
        createdAt: '2026-12-01T00:00:00Z',
        origin: null,
        record: { raised: reads, changed: reads, unchanged: 0, removed: 0 },
        notHelping: false,
      };
      return { items: [lesson], total: 1, page: 1, perPage: 20 };
    },
    comment_results: () => ({ changed: reads, unchanged: 0, removed: 0 }),
  });
  const made = () =>
    calls.filter((call) => ['list_lessons', 'comment_results'].includes(call.command)).length;
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });
  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));
  fireEvent.click(screen.getByRole('button', { name: 'Show lessons' }));
  await screen.findByRole('listitem', { name: 'Before the scan' });
  await screen.findByText('No comment has a result yet.');

  fireEvent.click(within(nav).getByRole('button', { name: 'Reviews' }));
  reads = 1;
  expect(made()).toBe(2);
  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));

  expect(await screen.findByRole('listitem', { name: 'After the scan' })).toHaveTextContent(
    'Raised 1 comment',
  );
  expect(await screen.findByText(/^Last 1 comment with a result/)).toBeInTheDocument();
  expect(made()).toBe(4);
});

const pageOf = (items: unknown[], total = items.length, page = 1) => ({
  items,
  total,
  page,
  perPage: 20,
});

const proposed = () =>
  pageOf([
    {
      id: 'one',
      repositoryId: 'web',
      status: 'proposed',
      text: 'Return early',
      path: null,
      evidence: [],
      createdAt: '2026-12-01T00:00:00Z',
      origin: null,
      record: { raised: 0, changed: 0, unchanged: 0, removed: 0 },
      notHelping: false,
    },
  ]);

function showLessons(handlers: Parameters<typeof answer>[0]) {
  const calls = answer({
    list_lessons: () => pageOf([]),
    comment_results: () => ({ changed: 0, unchanged: 0, removed: 0 }),
    ...handlers,
  });
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });
  const open = (name: string) => fireEvent.click(within(nav).getByRole('button', { name }));
  open('Lessons');
  fireEvent.click(screen.getByRole('button', { name: 'Show lessons' }));
  const leaveAndReturn = () => {
    open('Reviews');
    open('Lessons');
  };
  return { calls, leaveAndReturn };
}

const picker = () => screen.findByRole('combobox', { name: 'Lessons of' });

test('a repository watched meanwhile is in the picker when lessons are opened again', async () => {
  let watched: unknown[] = [];
  const { leaveAndReturn } = showLessons({ list_repositories: () => pageOf(watched) });
  await screen.findByText(/Watch a repository to collect lessons/);

  watched = [repository('web')];
  leaveAndReturn();

  expect(await picker()).toHaveValue('web');
});

test('a repository that now sorts first does not take over the chosen one', async () => {
  let watched = [repository('web')];
  const { leaveAndReturn } = showLessons({ list_repositories: () => pageOf(watched) });
  await picker();

  watched = [repository('api'), repository('web')];
  leaveAndReturn();

  expect(await screen.findByRole('option', { name: 'acme/api' })).toBeInTheDocument();
  expect(await picker()).toHaveValue('web');
});

test('a repository page that emptied meanwhile gives way to the one before it', async () => {
  let total = 21;
  const { leaveAndReturn } = showLessons({
    list_repositories: ({ page }) =>
      page === 2
        ? pageOf(total > 20 ? [repository('zed')] : [], total, 2)
        : pageOf([repository('web')], total),
  });
  const pages = await screen.findByRole('navigation', { name: 'Repositories to choose from' });
  fireEvent.click(within(pages).getByRole('button', { name: 'Next page' }));
  await screen.findByRole('option', { name: 'acme/zed' });

  total = 1;
  leaveAndReturn();

  expect(await screen.findByRole('option', { name: 'acme/web' })).toBeInTheDocument();
});

test('an open edit keeps its text when lessons are opened again and the read would fail', async () => {
  let broken = false;
  const { calls, leaveAndReturn } = showLessons({
    list_repositories: () =>
      broken ? Promise.reject('the database is locked') : pageOf([repository('web')]),
    list_lessons: () => (broken ? Promise.reject('the database is locked') : proposed()),
  });
  const reads = (command: string) => calls.filter((call) => call.command === command).length;
  fireEvent.click(await screen.findByRole('button', { name: 'Edit' }));
  fireEvent.change(screen.getByLabelText('Lesson'), { target: { value: 'half typed' } });
  const before = [reads('list_lessons'), reads('comment_results')];

  broken = true;
  leaveAndReturn();

  await waitFor(() => expect(reads('comment_results')).toBe(before[1]! + 1));
  expect(reads('list_lessons')).toBe(before[0]);
  expect(screen.getByLabelText('Lesson')).toHaveValue('half typed');

  broken = false;
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

  await waitFor(() => expect(reads('list_lessons')).toBe(before[0]! + 1));
  fireEvent.click(screen.getByRole('button', { name: 'Edit' }));
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  expect(reads('list_lessons')).toBe(before[0]! + 1);
});

test('a repository watched while an edit is open is in the picker once the edit is closed', async () => {
  let watched = [repository('web')];
  const { leaveAndReturn } = showLessons({
    list_repositories: () => pageOf(watched),
    list_lessons: proposed,
  });
  fireEvent.click(await screen.findByRole('button', { name: 'Edit' }));

  watched = [repository('api'), repository('web')];
  leaveAndReturn();
  expect(screen.queryByRole('option', { name: 'acme/api' })).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

  expect(await screen.findByRole('option', { name: 'acme/api' })).toBeInTheDocument();
});

function holdSecondRead() {
  let reads = 0;
  let release: () => void = () => {};
  const gate = new Promise<void>((resolve) => (release = resolve));
  const tokens = { aiKey: false, githubToken: false };
  answer({
    saved_tokens: () => (reads++ === 1 ? gate.then(() => tokens) : tokens),
  });
  return () => release();
}

test('a checklist link waits for a field that is still loading and focuses it once ready', async () => {
  const release = holdSecondRead();
  render(<App />);

  fireEvent.click(await screen.findByRole('button', { name: 'Add token' }));
  expect(screen.queryByLabelText('GitHub token')).not.toBeInTheDocument();
  release();

  await waitFor(() => expect(screen.getByLabelText('GitHub token')).toHaveFocus());
});

test('a checklist link that found no field does not steal focus after the user moved on', async () => {
  const release = holdSecondRead();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });
  fireEvent.click(await screen.findByRole('button', { name: 'Add token' }));

  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));
  release();

  await waitFor(() => expect(document.querySelector('[data-setup="github-token"]')).not.toBeNull());
  expect(screen.getByRole('main')).toHaveFocus();
});
