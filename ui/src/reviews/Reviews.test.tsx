import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { answer, never, type Call } from '../settings/testing';
import { Reviews } from './Reviews';
import { finding, page, review } from './testing';

async function openDetails() {
  fireEvent.click(await screen.findByRole('button', { name: 'Show details' }));
}

const listed = (title: string) => {
  const heading = screen.getByRole('heading', { level: 4, name: title });
  return heading.nextElementSibling as HTMLElement;
};

test('a slow list says it is loading', () => {
  answer({ list_reviews: never });

  render(<Reviews />);

  expect(screen.getByText('Loading reviews…')).toBeInTheDocument();
});

test('an empty list says there is no review yet', async () => {
  answer();

  render(<Reviews />);

  expect(await screen.findByText('No review yet.')).toBeInTheDocument();
});

test('a refused list shows why and can be tried again', async () => {
  let attempts = 0;
  answer({
    list_reviews: () =>
      (attempts += 1) === 1 ? Promise.reject('the database is locked') : page([review()]),
  });
  render(<Reviews />);

  expect(await screen.findByRole('alert')).toHaveTextContent('the database is locked');
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

  expect(await screen.findByRole('article')).toHaveTextContent('#7 Cache the session');
  expect(screen.getByRole('heading', { name: 'Reviews' })).toHaveFocus();
});

test('a review shows its comments by severity, what was read and skipped, and the rejected ones', async () => {
  answer({
    list_reviews: () => page([review()]),
    list_findings: () =>
      page([
        finding(),
        finding({ id: 'b', severity: 'nit', path: null, line: null, body: 'Rename it.' }),
        finding({
          id: 'c',
          severity: 'question',
          body: 'Is this locked?',
          rejectionReason: 'The caller holds the lock.',
        }),
      ]),
  });
  render(<Reviews />);

  await openDetails();

  expect(await screen.findByText('Blocker')).toBeInTheDocument();
  const comments = listed('Comments');
  expect(comments).toHaveTextContent('Blocker src/session.rs:42');
  expect(comments).toHaveTextContent('The session is never expired.');
  expect(comments).toHaveTextContent('Scenario: A stolen cookie works forever.');
  expect(comments).toHaveTextContent('Nit');
  expect(comments).not.toHaveTextContent('Is this locked?');
  const rejected = listed('Rejected candidates');
  expect(rejected).toHaveTextContent('Is this locked?');
  expect(rejected).toHaveTextContent('Rejected because: The caller holds the lock.');
  expect(listed('Files read')).toHaveTextContent('src/session.rs');
  expect(listed('Files skipped')).toHaveTextContent('Cargo.lock: generated');
  expect(listed('Related code skipped')).toHaveTextContent('callers of expire: too many');
  expect(listed('Checks applied')).toHaveTextContent('src/**/*.rs');
  expect(listed('Notes')).toHaveTextContent('a fallback model answered part of this review');
});

test('empty records say none', async () => {
  answer({
    list_reviews: () =>
      page([
        review({
          filesRead: [],
          filesSkipped: [],
          relatedSkipped: [],
          checksApplied: [],
          notes: [],
        }),
      ]),
    list_findings: () => page([]),
  });
  render(<Reviews />);

  await openDetails();
  await screen.findByText('This review has no comments and no rejected candidates.');

  expect(screen.getAllByText('None.')).toHaveLength(4);
  expect(screen.queryByRole('heading', { name: 'Notes' })).not.toBeInTheDocument();
});

test('findings beyond the first call are loaded too', async () => {
  const many = Array.from({ length: 101 }, (_, at) => finding({ id: `${at}`, body: `n${at}` }));
  const calls = answer({
    list_reviews: () => page([review()]),
    list_findings: (args) => page(args.page === 1 ? many.slice(0, 100) : many.slice(100), 101),
  });
  render(<Reviews />);

  await openDetails();

  expect(await screen.findByText('n100')).toBeInTheDocument();
  expect(calls.filter((call) => call.command === 'list_findings').map((call) => call.args)).toEqual(
    [1, 2].map((number) => ({ reviewId: 'r1', page: number, perPage: 100 })),
  );
});

test('slow and refused comments are shown and tried again', async () => {
  let attempts = 0;
  answer({
    list_reviews: () => page([review()]),
    list_findings: () => ((attempts += 1) === 1 ? Promise.reject('no database') : never()),
  });
  render(<Reviews />);

  await openDetails();
  expect(await screen.findByRole('alert')).toHaveTextContent('no database');
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

  expect(screen.getByText('Loading comments…')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Hide details' })).toHaveFocus();
});

test('hidden details can be closed again', async () => {
  answer({ list_reviews: () => page([review()]), list_findings: () => page([]) });
  render(<Reviews />);
  await openDetails();

  fireEvent.click(screen.getByRole('button', { name: 'Hide details' }));

  expect(screen.queryByRole('heading', { name: 'Files read' })).not.toBeInTheDocument();
});

test.each([
  ['failed', 'the AI provider rejected the key', 'the AI provider rejected the key'],
  ['stale', 'an earlier timeout', 'got a new commit after this review of 0123456.'],
  ['queued', 'GitHub is unreachable', 'The last attempt failed: GitHub is unreachable'],
  ['draft', 'GitHub refused the review', 'Not posted: GitHub refused the review'],
] as const)('a %s review says why', async (status, reason, shown) => {
  answer({ list_reviews: () => page([review({ status, reason })]) });

  render(<Reviews />);

  expect(await screen.findByRole('article')).toHaveTextContent(shown);
});

test('a failed review with no recorded reason says so', async () => {
  answer({ list_reviews: () => page([review({ status: 'failed', reason: null })]) });

  render(<Reviews />);

  expect(await screen.findByRole('article')).toHaveTextContent('No reason was recorded.');
});

test.each(['posted', 'stale', 'running'] as const)(
  'a %s review does not show the reason of an earlier attempt',
  async (status) => {
    answer({ list_reviews: () => page([review({ status, reason: 'an earlier timeout' })]) });

    render(<Reviews />);

    expect(await screen.findByRole('article')).not.toHaveTextContent('an earlier timeout');
  },
);

test('a queued review has no details to show', async () => {
  answer({ list_reviews: () => page([review({ status: 'queued' })]) });

  render(<Reviews />);

  const card = await screen.findByRole('article');
  expect(within(card).queryByRole('button')).not.toBeInTheDocument();
});

test('pull request text is shown as text, not as markup', async () => {
  answer({
    list_reviews: () => page([review({ title: '<img src=x onerror=alert(1)>' })]),
    list_findings: () => page([finding({ body: '<script>alert(1)</script>' })]),
  });
  render(<Reviews />);

  await openDetails();

  expect(await screen.findByText('<script>alert(1)</script>')).toBeInTheDocument();
  expect(screen.getByRole('article')).toHaveTextContent('<img src=x onerror=alert(1)>');
  expect(document.querySelector('img, script')).toBeNull();
});

test('refreshing shows the new state and reloads the open comments', async () => {
  let lists = 0;
  let reads = 0;
  answer({
    list_reviews: () => page([review({ status: (lists += 1) === 1 ? 'draft' : 'posted' })]),
    list_findings: () => page([finding({ body: `read ${(reads += 1)}` })]),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('read 1');

  fireEvent.click(screen.getByRole('button', { name: 'Refresh reviews' }));

  expect(await screen.findByText('read 2')).toBeInTheDocument();
  expect(screen.getByRole('article')).toHaveTextContent('Posted');
});

test('the next page of reviews can be asked for', async () => {
  const calls = answer({
    list_reviews: (args) => ({
      ...page([review({ id: `r${String(args.page)}`, number: Number(args.page) })], 21),
      page: args.page,
    }),
  });
  render(<Reviews />);

  fireEvent.click(await screen.findByRole('button', { name: 'Next page' }));

  expect(await screen.findByText('#2 Cache the session')).toBeInTheDocument();
  const asked = calls.filter((call) => call.command === 'list_reviews');
  expect(asked.map((call) => call.args)).toEqual([{ page: 1 }, { page: 2 }]);
  expect(screen.getByRole('heading', { name: 'Reviews' })).toHaveFocus();
});

const hoursAgo = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();

const asked = (calls: Call[]) =>
  calls.filter((call) => call.command === 'list_reviews').map((call) => call.args);

const chooseStatus = (name: string) =>
  fireEvent.change(screen.getByRole('combobox', { name: 'Status' }), {
    target: { value: name },
  });

test('each review shows a status chip, its repository, pull request number and age, and the list its count', async () => {
  answer({
    list_reviews: () =>
      page([
        review({ createdAt: hoursAgo(3), repository: 'acme/web', status: 'posted' }),
        review({ id: 'r2', number: 8, repository: 'acme/api', status: 'failed', reason: 'x' }),
      ]),
  });

  render(<Reviews />);

  const [first] = (await screen.findAllByRole('article')) as [HTMLElement, ...HTMLElement[]];
  expect(within(first).getByText('Posted', { selector: '.ui-chip' })).toBeInTheDocument();
  expect(first).toHaveTextContent('#7 Cache the session');
  expect(first).toHaveTextContent('acme/web');
  expect(first).toHaveTextContent('3 hours ago');
  expect(screen.getByText('2 reviews')).toBeInTheDocument();
});

test('choosing a status asks for that status from the first page and names it in the count', async () => {
  const calls = answer({
    list_reviews: (args) =>
      args.status === 'failed'
        ? page([review({ status: 'failed', reason: 'x' })], 1)
        : { ...page([review()], 25), page: args.page },
  });
  render(<Reviews />);
  fireEvent.click(await screen.findByRole('button', { name: 'Next page' }));
  await screen.findByText('Page 2 of 2');

  chooseStatus('failed');

  expect(await screen.findByText('1 review (failed)')).toBeInTheDocument();
  expect(asked(calls)).toEqual([{ page: 1 }, { page: 2 }, { page: 1, status: 'failed' }]);
});

test('changing the filter shows the loading state again until the new list arrives', async () => {
  let resolve: (value: unknown) => void = () => {};
  answer({
    list_reviews: (args) =>
      args.status === 'draft'
        ? new Promise((done) => {
            resolve = done;
          })
        : page([review({ title: 'Everything' })]),
  });
  render(<Reviews />);
  await screen.findByText('#7 Everything');

  chooseStatus('draft');

  expect(screen.getByText('Loading reviews…')).toBeInTheDocument();
  expect(screen.queryByText('#7 Everything')).not.toBeInTheDocument();
  resolve(page([review({ title: 'Only drafts' })]));
  expect(await screen.findByText('#7 Only drafts')).toBeInTheDocument();
});

test('a late answer for an earlier filter does not replace the list for the current one', async () => {
  const noop: (value: unknown) => void = () => {};
  const pending = { all: noop, draft: noop, posted: noop };
  answer({
    list_reviews: (args) =>
      new Promise((done) => {
        pending[(args.status ?? 'all') as keyof typeof pending] = done;
      }),
  });
  render(<Reviews />);
  chooseStatus('draft');
  chooseStatus('posted');

  pending.posted(page([review({ title: 'Posted one', status: 'posted' })]));
  expect(await screen.findByText('#7 Posted one')).toBeInTheDocument();
  pending.draft(page([review({ title: 'Draft one' })]));
  pending.all(page([review({ title: 'Anything' })]));

  await new Promise((later) => setTimeout(later, 20));
  expect(screen.getByText('#7 Posted one')).toBeInTheDocument();
  expect(screen.queryByText('#7 Draft one')).not.toBeInTheDocument();
  expect(screen.queryByText('#7 Anything')).not.toBeInTheDocument();
});

test('a filter with no match says so and can go back to every review', async () => {
  const calls = answer({
    list_reviews: (args) => (args.status ? page([]) : page([review()])),
  });
  render(<Reviews />);
  await screen.findByRole('article');
  chooseStatus('stale');

  expect(await screen.findByText('No stale review.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Show all reviews' }));

  expect(await screen.findByRole('article')).toHaveTextContent('#7 Cache the session');
  expect(screen.getByRole('combobox', { name: 'Status' })).toHaveValue('all');
  expect(screen.getByRole('heading', { name: 'Reviews' })).toHaveFocus();
  expect(asked(calls).at(-1)).toEqual({ page: 1 });
});

test('a refused filtered list is tried again with the same filter', async () => {
  let attempts = 0;
  const calls = answer({
    list_reviews: (args) =>
      args.status && (attempts += 1) === 1 ? Promise.reject('the database is locked') : page([]),
  });
  render(<Reviews />);
  await screen.findByText('No review yet.');
  chooseStatus('draft');
  expect(await screen.findByRole('alert')).toHaveTextContent('the database is locked');

  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

  expect(await screen.findByText('No draft review.')).toBeInTheDocument();
  expect(asked(calls).slice(-2)).toEqual([
    { page: 1, status: 'draft' },
    { page: 1, status: 'draft' },
  ]);
});

test('an empty list tells the user how reviews start', async () => {
  answer();

  render(<Reviews />);

  expect(await screen.findByText(/Watch a repository in Settings/)).toBeInTheDocument();
});

test('a routed review shows its level and the model it was routed to', async () => {
  answer({
    list_reviews: () => page([review({ complexity: 'high', routedModel: 'claude-opus-5' })]),
  });
  render(<Reviews />);

  const routing = await screen.findByLabelText('Routing');

  expect(routing).toHaveTextContent('Large pull request');
  expect(routing).toHaveTextContent('Routed to claude-opus-5');
});

test('a review without a level or model shows no routing badges', async () => {
  answer({ list_reviews: () => page([review({ complexity: null, routedModel: null })]) });
  render(<Reviews />);

  await screen.findByRole('article');

  expect(screen.queryByLabelText('Routing')).not.toBeInTheDocument();
});
