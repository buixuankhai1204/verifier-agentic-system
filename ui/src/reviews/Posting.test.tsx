import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { answer, never, refuse, type Call } from '../settings/testing';
import { Reviews } from './Reviews';
import { finding, page, review } from './testing';

const button = (name: string) => screen.getByRole('button', { name });

const made = (calls: Call[], command: string) =>
  calls.filter((call) => call.command === command).map((call) => call.args);

async function openDraft() {
  render(<Reviews />);
  fireEvent.click(await screen.findByRole('button', { name: 'Show details' }));
  await screen.findByRole('button', { name: 'Edit' });
}

function held() {
  let resolve: (value: unknown) => void = () => {};
  const promise = new Promise((settle) => {
    resolve = settle;
  });
  return { handler: () => promise, resolve: (value: unknown) => resolve(value) };
}

function draftWith(handlers: Parameters<typeof answer>[0] = {}) {
  return answer({
    list_reviews: () => page([review()]),
    list_findings: () => page([finding()]),
    ...handlers,
  });
}

function type(text: string) {
  fireEvent.change(screen.getByRole('textbox', { name: 'Comment' }), { target: { value: text } });
}

test('reading and editing a draft posts nothing', async () => {
  const calls = draftWith({ edit_comment: () => finding({ body: 'Expire it.' }) });
  await openDraft();

  fireEvent.click(button('Edit'));
  type('Expire it.');
  fireEvent.click(button('Save comment'));
  await screen.findByRole('button', { name: 'Edit' });

  expect(made(calls, 'post_review')).toEqual([]);
});

test('an edited comment is saved, shown as cleaned and the review is read again', async () => {
  let saved = false;
  const calls = draftWith({
    list_reviews: () => page([review({ summary: saved ? 'New summary.' : 'Old summary.' })]),
    list_findings: () => page([finding(saved ? { body: 'Expire it.' } : {})]),
    edit_comment: () => {
      saved = true;
      return finding({ body: 'Expire it.' });
    },
  });
  await openDraft();

  fireEvent.click(button('Edit'));
  expect(screen.getByRole('textbox', { name: 'Comment' })).toHaveFocus();
  type('Expire it.  ');
  fireEvent.click(button('Save comment'));

  expect(await screen.findByText('New summary.')).toBeInTheDocument();
  expect(screen.getByText('Expire it.', { selector: 'p' })).toBeInTheDocument();
  expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
  expect(button('Edit')).toHaveFocus();
  expect(made(calls, 'edit_comment')).toEqual([{ findingId: 'a', body: 'Expire it.  ' }]);
});

test('a saved comment is shown before the list has been read again', async () => {
  let lists = 0;
  draftWith({
    list_reviews: () => ((lists += 1) === 1 ? page([review()]) : never()),
    edit_comment: () => finding({ body: 'Expire it.' }),
  });
  await openDraft();

  fireEvent.click(button('Edit'));
  type('Expire it.');
  fireEvent.click(button('Save comment'));

  expect(await screen.findByText('Expire it.', { selector: 'p' })).toBeInTheDocument();
});

test('a cancelled edit changes nothing', async () => {
  const calls = draftWith();
  await openDraft();

  fireEvent.click(button('Edit'));
  type('Something else.');
  fireEvent.click(button('Cancel'));

  expect(screen.getByText('The session is never expired.')).toBeInTheDocument();
  expect(button('Edit')).toHaveFocus();
  expect(made(calls, 'edit_comment')).toEqual([]);
});

test('a refused edit says why and keeps what was typed', async () => {
  draftWith({ edit_comment: refuse('a comment cannot be empty, remove it instead') });
  await openDraft();

  fireEvent.click(button('Edit'));
  type(' ');
  fireEvent.click(button('Save comment'));

  expect(await screen.findByRole('alert')).toHaveTextContent('a comment cannot be empty');
  expect(screen.getByRole('textbox', { name: 'Comment' })).toHaveValue(' ');
  fireEvent.click(button('Cancel'));
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});

test('an edit refused because the review moved on shows the new state without edit controls', async () => {
  let refused = false;
  draftWith({
    list_reviews: () => page([review({ status: refused ? 'posted' : 'draft' })]),
    edit_comment: () => {
      refused = true;
      return Promise.reject('the review is no longer a draft');
    },
  });
  await openDraft();

  fireEvent.click(button('Edit'));
  fireEvent.click(button('Save comment'));

  await waitFor(() => expect(screen.getByRole('article')).toHaveTextContent('Posted'));
  expect(screen.getByRole('alert')).toHaveTextContent('the review is no longer a draft');
  expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
});

test('a removed comment goes away and focus moves to the comments heading', async () => {
  let lists = 0;
  const calls = draftWith({
    list_reviews: () => ((lists += 1) === 1 ? page([review()]) : never()),
    remove_comment: () => null,
  });
  await openDraft();

  button('Remove').focus();
  fireEvent.click(button('Remove'));

  await waitFor(() =>
    expect(screen.queryByText('The session is never expired.')).not.toBeInTheDocument(),
  );
  expect(screen.getByRole('heading', { name: 'Comments' })).toHaveFocus();
  expect(made(calls, 'remove_comment')).toEqual([{ findingId: 'a' }]);
  expect(lists).toBe(2);
});

test('removing twice at once removes once and holds back posting', async () => {
  const removal = held();
  const calls = draftWith({ remove_comment: removal.handler });
  await openDraft();

  fireEvent.click(button('Remove'));
  fireEvent.click(button('Remove'));
  fireEvent.click(button('Edit'));
  fireEvent.click(button('Post review'));

  expect(made(calls, 'remove_comment')).toHaveLength(1);
  expect(made(calls, 'post_review')).toEqual([]);
  expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
  expect(button('Post review')).toHaveAttribute('aria-disabled', 'true');
});

test('a refused removal says why and keeps the comment', async () => {
  draftWith({ remove_comment: refuse('the database is locked') });
  await openDraft();

  fireEvent.click(button('Remove'));

  expect(await screen.findByRole('alert')).toHaveTextContent('the database is locked');
  expect(screen.getByText('The session is never expired.')).toBeInTheDocument();
});

test('posting waits for an open edit to be saved or cancelled', async () => {
  const calls = draftWith();
  await openDraft();

  fireEvent.click(button('Edit'));
  fireEvent.click(button('Post review'));

  expect(made(calls, 'post_review')).toEqual([]);
  expect(button('Post review')).toHaveAccessibleDescription(
    '#7 Cache the session Save or cancel the open edit before posting.',
  );
  fireEvent.click(button('Cancel'));
  expect(button('Post review')).toHaveAttribute('aria-disabled', 'false');
});

test('closing the details with an edit open discards it and allows posting', async () => {
  draftWith();
  await openDraft();
  fireEvent.click(button('Edit'));

  fireEvent.click(button('Hide details'));

  expect(button('Post review')).toHaveAttribute('aria-disabled', 'false');
});

test('a save in progress cannot be sent twice or cancelled', async () => {
  const saving = held();
  const calls = draftWith({ edit_comment: saving.handler });
  await openDraft();
  fireEvent.click(button('Edit'));

  fireEvent.click(button('Save comment'));
  fireEvent.click(button('Save comment'));
  fireEvent.click(button('Cancel'));

  expect(made(calls, 'edit_comment')).toHaveLength(1);
  expect(screen.getByRole('textbox', { name: 'Comment' })).toHaveAttribute('readonly');
});

test('posting shows that it is going on, is sent once and ends as posted', async () => {
  const sending = held();
  let posted = false;
  const calls = draftWith({
    list_reviews: () => page([review({ status: posted ? 'posted' : 'draft' })]),
    post_review: sending.handler,
  });
  await openDraft();

  button('Post review').focus();
  fireEvent.click(button('Post review'));
  fireEvent.click(button('Posting…'));
  fireEvent.click(button('Remove'));

  expect(made(calls, 'post_review')).toEqual([{ reviewId: 'r1' }]);
  expect(made(calls, 'remove_comment')).toEqual([]);
  posted = true;
  sending.resolve(review({ status: 'posted' }));

  expect(await screen.findByText('Posted to GitHub.')).toBeInTheDocument();
  expect(screen.getByRole('heading', { level: 3 })).toHaveFocus();
  expect(screen.queryByRole('button', { name: 'Post review' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
  expect(made(calls, 'list_reviews')).toHaveLength(2);
});

test('the answer to a post is shown before the list has been read again', async () => {
  let lists = 0;
  draftWith({
    list_reviews: () => ((lists += 1) === 1 ? page([review()]) : never()),
    post_review: () => review({ status: 'posted' }),
  });
  await openDraft();

  fireEvent.click(button('Post review'));

  expect(await screen.findByText('Posted to GitHub.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Post review' })).not.toBeInTheDocument();
});

test.each([
  ['stale', null, 'got a new commit after this review of 0123456.'],
  ['draft', 'GitHub refused the review', 'Not posted: GitHub refused the review'],
] as const)('a post that ends %s says so once', async (status, reason, shown) => {
  let sent = false;
  draftWith({
    list_reviews: () => page([review(sent ? { status, reason } : {})]),
    post_review: () => {
      sent = true;
      return review({ status, reason });
    },
  });
  await openDraft();

  fireEvent.click(button('Post review'));

  expect(await screen.findByRole('alert')).toHaveTextContent(shown);
  expect(screen.getAllByText(new RegExp(shown))).toHaveLength(1);
});

test('a failed post can be tried again', async () => {
  let attempts = 0;
  const calls = draftWith({
    post_review: () =>
      review((attempts += 1) === 1 ? { reason: 'GitHub is unreachable' } : { status: 'posted' }),
  });
  await openDraft();

  fireEvent.click(button('Post review'));
  await screen.findByRole('alert');
  fireEvent.click(button('Post review'));

  await waitFor(() => expect(made(calls, 'post_review')).toHaveLength(2));
});

test('a refused post says why and reads the review again', async () => {
  let lists = 0;
  draftWith({
    list_reviews: () => {
      lists += 1;
      return page([review()]);
    },
    post_review: refuse('the review is already being posted'),
  });
  await openDraft();

  fireEvent.click(button('Post review'));

  await waitFor(() => expect(lists).toBe(2));
  expect(screen.getByRole('alert')).toHaveTextContent(
    'Not posted: the review is already being posted',
  );
});

test.each([
  ['stale', 'Stale'],
  ['posted', 'Posted'],
  ['posting', 'Posting'],
] as const)(
  'a refused post is dropped when the review read after it is %s',
  async (status, shown) => {
    let refused = false;
    draftWith({
      list_reviews: () => page([review(refused ? { status } : {})]),
      post_review: () => {
        refused = true;
        return Promise.reject('the review is no longer a draft');
      },
    });
    await openDraft();

    fireEvent.click(button('Post review'));

    await waitFor(() =>
      expect(
        within(screen.getByRole('article')).getByText(shown, { selector: '.ui-chip' }),
      ).toBeInTheDocument(),
    );
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  },
);

test('an old post result is dropped once a refresh shows another state', async () => {
  let lists = 0;
  draftWith({
    list_reviews: () => page([review((lists += 1) < 3 ? {} : { status: 'posted' })]),
    post_review: () => review({ reason: 'GitHub is unreachable' }),
  });
  await openDraft();
  fireEvent.click(button('Post review'));
  await screen.findByRole('alert');

  fireEvent.click(button('Refresh reviews'));

  await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
});

test.each(['posting', 'posted', 'stale'] as const)(
  'a %s review cannot be changed or posted',
  async (status) => {
    answer({
      list_reviews: () => page([review({ status })]),
      list_findings: () => page([finding()]),
    });
    render(<Reviews />);
    fireEvent.click(await screen.findByRole('button', { name: 'Show details' }));
    await screen.findByText('The session is never expired.');

    const card = screen.getByRole('article');
    expect(
      within(card)
        .getAllByRole('button')
        .map((one) => one.textContent),
    ).toEqual([
      'Hide details',
      'All (1)',
      'Blocker (1)',
      'Should fix (0)',
      'Nit (0)',
      'Question (0)',
    ]);
  },
);
