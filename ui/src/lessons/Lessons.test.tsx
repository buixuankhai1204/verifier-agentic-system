import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { answer, never, refuse, repository } from '../settings/testing';
import { LessonsScreen } from './LessonsScreen';

const lesson = (text: string, status = 'proposed') => ({
  id: text,
  repositoryId: 'web',
  status,
  text,
  path: null,
  evidence: [
    { source: 'reviewComment', reference: 'comment/9', author: 'mai', excerpt: 'Return early.' },
  ],
  createdAt: '2026-12-01T00:00:00Z',
});

const page = <T,>(items: T[], total = items.length, number = 1) => ({
  items,
  total,
  page: number,
  perPage: 20,
});

const watched = () => page([repository('web')]);

async function show(handlers: Parameters<typeof answer>[0] = {}) {
  const calls = answer({ list_repositories: watched, ...handlers });
  render(<LessonsScreen />);
  fireEvent.click(screen.getByRole('button', { name: 'Show lessons' }));
  return calls;
}

const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

const listOf = (...lessons: ReturnType<typeof lesson>[]) => ({
  list_lessons: () => page(lessons),
});

test('a proposed lesson is shown with its evidence and can be accepted', async () => {
  let accepted = false;
  const calls = await show({
    list_lessons: () => page(accepted ? [] : [lesson('Use early returns')]),
    accept_lesson: () => {
      accepted = true;
      return lesson('Use early returns', 'accepted');
    },
  });
  const row = await screen.findByRole('listitem', { name: 'Use early returns' });
  expect(row).toHaveTextContent('Review comment by mai, comment/9');
  expect(row).toHaveTextContent('Return early.');

  click('Accept');

  expect(await screen.findByText('No proposed lesson.')).toBeInTheDocument();
  expect(screen.getByRole('status')).toHaveTextContent('Lesson accepted.');
  expect(screen.getByRole('heading', { level: 3 })).toHaveFocus();
  expect(calls).toContainEqual({ command: 'accept_lesson', args: { id: 'Use early returns' } });
});

test('nothing is loaded until the lessons are shown, and each showing loads again', async () => {
  const calls = answer({ list_repositories: watched, ...listOf() });
  render(<LessonsScreen />);
  expect(calls).toEqual([]);

  click('Show lessons');
  await screen.findByText('No proposed lesson.');
  click('Hide lessons');
  click('Show lessons');
  await screen.findByText('No proposed lesson.');

  expect(calls.filter((call) => call.command === 'list_lessons')).toHaveLength(2);
});

test('each status filter asks for its own lessons and drops the previous list', async () => {
  const calls = await show({
    list_lessons: ({ status }) =>
      status === 'proposed' ? page([lesson('Old proposal')]) : never(),
  });
  await screen.findByRole('listitem', { name: 'Old proposal' });

  click('Retired');

  expect(screen.getByText('Loading lessons…')).toBeInTheDocument();
  expect(screen.queryByRole('listitem', { name: 'Old proposal' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Retired' })).toHaveAttribute('aria-pressed', 'true');
  expect(calls.at(-1)?.args).toEqual({ repositoryId: 'web', status: 'retired', page: 1 });
});

test('the offered actions depend on the status', async () => {
  await show({
    list_lessons: ({ status }) => page([lesson('a lesson', String(status))]),
  });
  const offered = () =>
    within(screen.getByRole('listitem', { name: 'a lesson' }))
      .getAllByRole('button')
      .map((button) => button.textContent);

  await screen.findByRole('listitem', { name: 'a lesson' });
  expect(offered()).toEqual(['Accept', 'Edit', 'Retire', 'Delete']);
  click('Accepted');
  await screen.findByRole('listitem', { name: 'a lesson' });
  expect(offered()).toEqual(['Edit', 'Retire', 'Delete']);
  click('Retired');
  await screen.findByRole('listitem', { name: 'a lesson' });
  expect(offered()).toEqual(['Accept', 'Edit', 'Delete']);
});

test('retiring a lesson removes it from the list', async () => {
  let retired = false;
  const calls = await show({
    list_lessons: () => page(retired ? [] : [lesson('a lesson')]),
    retire_lesson: () => {
      retired = true;
      return lesson('a lesson', 'retired');
    },
  });
  await screen.findByRole('listitem', { name: 'a lesson' });

  click('Retire');

  expect(await screen.findByText('No proposed lesson.')).toBeInTheDocument();
  expect(screen.getByRole('status')).toHaveTextContent('Lesson retired.');
  expect(calls).toContainEqual({ command: 'retire_lesson', args: { id: 'a lesson' } });
});

test('an edit is saved with its text and path', async () => {
  let text = 'before';
  const calls = await show({
    list_lessons: () => page([{ ...lesson(text), id: 'one' }]),
    edit_lesson: (args) => {
      text = String(args.text);
      return lesson(text);
    },
  });
  await screen.findByRole('listitem', { name: 'before' });

  click('Edit');
  expect(screen.getByLabelText('Lesson')).toHaveFocus();
  fireEvent.change(screen.getByLabelText('Lesson'), { target: { value: 'after' } });
  fireEvent.change(screen.getByLabelText(/Only for paths/), { target: { value: 'core/**' } });
  click('Save lesson');

  expect(await screen.findByRole('listitem', { name: 'after' })).toBeInTheDocument();
  expect(screen.queryByRole('form', { name: 'Edit lesson' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Edit' })).toHaveFocus();
  expect(calls).toContainEqual({
    command: 'edit_lesson',
    args: { id: 'one', text: 'after', path: 'core/**' },
  });
});

test('a refused edit says why and keeps what was typed', async () => {
  await show({
    ...listOf(lesson('before')),
    edit_lesson: refuse('the path must be a glob such as core/**'),
  });
  await screen.findByRole('listitem', { name: 'before' });
  click('Edit');
  fireEvent.change(screen.getByLabelText('Lesson'), { target: { value: 'typed' } });

  click('Save lesson');

  expect(await screen.findByRole('alert')).toHaveTextContent('must be a glob');
  expect(screen.getByLabelText('Lesson')).toHaveValue('typed');
});

test('a cancelled edit changes nothing and returns focus to its button', async () => {
  const calls = await show(listOf(lesson('before')));
  await screen.findByRole('listitem', { name: 'before' });
  click('Edit');

  click('Cancel');

  expect(screen.getByRole('button', { name: 'Edit' })).toHaveFocus();
  expect(calls.map((call) => call.command)).not.toContain('edit_lesson');
});

test('delete asks first and keeping the lesson deletes nothing', async () => {
  const calls = await show(listOf(lesson('a lesson')));
  await screen.findByRole('listitem', { name: 'a lesson' });

  click('Delete');
  expect(screen.getByRole('button', { name: 'Keep lesson' })).toHaveFocus();
  click('Keep lesson');

  expect(screen.getByRole('button', { name: 'Delete' })).toHaveFocus();
  expect(calls.map((call) => call.command)).not.toContain('delete_lesson');
});

test('a confirmed delete removes the lesson', async () => {
  let deleted = false;
  const calls = await show({
    list_lessons: () => page(deleted ? [] : [lesson('a lesson')]),
    delete_lesson: () => {
      deleted = true;
    },
  });
  await screen.findByRole('listitem', { name: 'a lesson' });

  click('Delete');
  click('Delete lesson');

  expect(await screen.findByText('No proposed lesson.')).toBeInTheDocument();
  expect(screen.getByRole('status')).toHaveTextContent('Lesson deleted.');
  expect(calls).toContainEqual({ command: 'delete_lesson', args: { id: 'a lesson' } });
});

test.each([
  ['accept_lesson', ['Accept']],
  ['retire_lesson', ['Retire']],
  ['delete_lesson', ['Delete', 'Delete lesson']],
])('a failed %s says why and can be tried again', async (command, buttons) => {
  await show({ ...listOf(lesson('a lesson')), [command]: refuse('there is no such lesson') });
  await screen.findByRole('listitem', { name: 'a lesson' });

  buttons.forEach(click);

  expect(await screen.findByRole('alert')).toHaveTextContent('there is no such lesson');
  expect(screen.getByRole('button', { name: buttons.at(-1) })).toBeEnabled();
  expect(screen.getByText('a lesson', { selector: 'p' })).toHaveFocus();
});

test('a lesson being accepted cannot be changed again', async () => {
  const calls = await show({ ...listOf(lesson('a lesson')), accept_lesson: never });
  await screen.findByRole('listitem', { name: 'a lesson' });

  click('Accept');
  click('Accept');
  click('Retire');

  for (const name of ['Accept', 'Edit', 'Retire', 'Delete']) {
    expect(screen.getByRole('button', { name })).toBeDisabled();
  }
  expect(calls.filter((call) => call.command !== 'list_repositories')).toHaveLength(2);
});

test.each([
  ['succeeds', () => lesson('a lesson', 'accepted')],
  ['fails', () => Promise.reject('the database is locked')],
])('the list cannot be left until an action %s', async (_, settle) => {
  let release = () => {};
  await show({
    list_repositories: () => page([repository('web')], 21),
    list_lessons: () => page([lesson('a lesson')], 21),
    accept_lesson: () =>
      new Promise<void>((resolve) => {
        release = resolve;
      }).then(settle),
  });
  await screen.findByRole('listitem', { name: 'a lesson' });
  const leaving = () => [
    screen.getByLabelText('Lessons of'),
    ...['Proposed', 'Accepted', 'Retired'].map((name) => screen.getByRole('button', { name })),
    ...screen.getAllByRole('button', { name: 'Next page' }),
  ];

  click('Accept');
  leaving().forEach((control) => expect(control).toBeDisabled());
  await act(async () => release());

  leaving().forEach((control) => expect(control).toBeEnabled());
});

test('lesson and evidence text is rendered as text', async () => {
  const markup = '<img src=x onerror=alert(1)>';
  const hostile = lesson(markup);
  hostile.evidence = [{ source: 'file', reference: markup, author: markup, excerpt: markup }];
  await show(listOf(hostile));

  const row = await screen.findByRole('listitem', { name: markup });

  expect(row.querySelector('img')).toBeNull();
  expect(row).toHaveTextContent(`File by ${markup}, ${markup}`);
});

test('lessons are paginated, and an emptied last page goes back', async () => {
  let deleted = false;
  const calls = await show({
    list_lessons: ({ page: number }) => {
      if (number === 1) return page([lesson('first')], deleted ? 20 : 21);
      return page(deleted ? [] : [lesson('last')], deleted ? 20 : 21, 2);
    },
    delete_lesson: () => {
      deleted = true;
    },
  });
  await screen.findByRole('listitem', { name: 'first' });
  click('Next page');
  await screen.findByRole('listitem', { name: 'last' });
  expect(screen.getByRole('button', { name: 'Next page' })).toBeDisabled();

  click('Delete');
  click('Delete lesson');

  expect(await screen.findByRole('listitem', { name: 'first' })).toBeInTheDocument();
  expect(calls.at(-1)?.args).toMatchObject({ page: 1 });
});

test('a page still loading cannot be left for another', async () => {
  await show({
    list_lessons: ({ page: number }) => (number === 1 ? page([lesson('first')], 41) : never()),
  });
  await screen.findByRole('listitem', { name: 'first' });

  click('Next page');

  expect(screen.getByRole('button', { name: 'Next page' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Previous page' })).toBeDisabled();
});

test('another repository shows its own lessons, from any page of repositories', async () => {
  const calls = await show({
    list_repositories: ({ page: number }) =>
      number === 1
        ? page([repository('web'), repository('api')], 21)
        : page([repository('infra')], 21, 2),
    list_lessons: ({ repositoryId }) => page([lesson(`about ${String(repositoryId)}`)]),
  });
  await screen.findByRole('listitem', { name: 'about web' });

  fireEvent.change(screen.getByLabelText('Lessons of'), { target: { value: 'api' } });
  expect(await screen.findByRole('listitem', { name: 'about api' })).toBeInTheDocument();

  click('Next page');
  expect(await screen.findByRole('listitem', { name: 'about infra' })).toBeInTheDocument();
  expect(calls).toContainEqual({ command: 'list_repositories', args: { page: 2 } });
});

test('with no repository there is nothing to list', async () => {
  const calls = await show({ list_repositories: () => page([]) });

  expect(await screen.findByText(/Watch a repository/)).toBeInTheDocument();
  expect(calls).toHaveLength(1);
});

test.each(['list_repositories', 'list_lessons'])(
  'a %s that fails says why and can be tried again',
  async (command) => {
    let fails = true;
    await show({
      ...listOf(),
      [command]: () => {
        if (fails) return Promise.reject('the database is locked');
        return command === 'list_lessons' ? page([]) : watched();
      },
    });
    expect(await screen.findByRole('alert')).toHaveTextContent('the database is locked');
    fails = false;

    click('Try again');

    expect(await screen.findByText('No proposed lesson.')).toBeInTheDocument();
  },
);

test('loading is said while the repositories are read', async () => {
  await show({ list_repositories: never });

  expect(screen.getByText('Loading repositories…')).toBeInTheDocument();
});

test('repositories being read show a busy placeholder and no list', async () => {
  await show({ list_repositories: never });

  const busy = screen.getByRole('status');
  expect(busy).toHaveAttribute('aria-busy', 'true');
  expect(busy).toHaveTextContent('Loading repositories…');
  expect(screen.queryByLabelText('Lessons of')).not.toBeInTheDocument();
});

test('lessons being read show a busy placeholder under the heading', async () => {
  await show({ list_lessons: never });

  const busy = await screen.findByText('Loading lessons…');
  expect(busy.closest('[aria-busy="true"]')).not.toBeNull();
  expect(screen.queryByRole('listitem')).not.toBeInTheDocument();
});

test('a status without lessons says so and points to the other statuses', async () => {
  await show(listOf());

  const message = await screen.findByText('No proposed lesson.');
  expect(message.closest('.ui-empty')).toHaveTextContent('Choose another status');
});

test('with no repository the empty state names the next step', async () => {
  await show({ list_repositories: () => page([]) });

  const message = await screen.findByText('No repository is watched yet.');
  expect(message.closest('.ui-empty')).toHaveTextContent('Add one in Settings');
});

test('trying again replaces the error with the placeholder until the answer arrives', async () => {
  let reads = 0;
  await show({
    list_lessons: () => (reads++ === 0 ? Promise.reject('the database is locked') : never()),
  });
  await screen.findByRole('alert');

  click('Try again');

  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
  expect(screen.getByText('Loading lessons…')).toBeInTheDocument();
});

test('each lesson is a card with a chip for its status', async () => {
  await show({ list_lessons: () => page([lesson('Use early returns', 'accepted')]) });

  const row = await screen.findByRole('listitem', { name: 'Use early returns' });
  expect(row.querySelector('.ui-card .ui-chip-success')).toHaveTextContent('Accepted');
});
