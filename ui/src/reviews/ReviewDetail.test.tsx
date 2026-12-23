import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { answer, never, type Call } from '../settings/testing';
import { Reviews } from './Reviews';
import { POLL_MS } from './Timeline';
import { finding, page, review, step, stepPage } from './testing';
import type { Finding, TrailStep } from './api';

const callsTo = (calls: Call[], command: string) =>
  calls.filter((call) => call.command === command);

async function openDetails() {
  fireEvent.click(await screen.findByRole('button', { name: 'Show details' }));
}

const three = [
  finding({ id: 'a', severity: 'blocker', body: 'Never expired.' }),
  finding({ id: 'b', severity: 'nit', body: 'Rename it.', path: 'src/names.rs', line: 3 }),
  finding({ id: 'c', severity: 'nit', body: 'Shorten it.', path: 'src/names.rs', line: 9 }),
];

test('the open review shows its findings with severity, location and the step timeline', async () => {
  answer({
    list_reviews: () => page([review()]),
    list_findings: () => page(three),
    list_review_steps: () =>
      stepPage([step(), step({ id: 's2', position: 2, tool: 'grep', target: 'expire' })]),
  });
  render(<Reviews />);

  await openDetails();

  const card = await screen.findByRole('article');
  expect(await within(card).findByText('Never expired.')).toBeInTheDocument();
  expect(card).toHaveTextContent('One problem in session handling.');
  expect(card).toHaveTextContent('Blocker');
  expect(card).toHaveTextContent('src/session.rs:42');
  expect(within(card).getAllByText('ok')).toHaveLength(2);
  expect(card).toHaveTextContent('read_file');
  expect(card).toHaveTextContent('grep');
});

test('filtering by severity shows only those findings and the count follows', async () => {
  answer({ list_reviews: () => page([review()]), list_findings: () => page(three) });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('Never expired.');

  fireEvent.click(screen.getByRole('button', { name: 'Nit (2)' }));

  expect(screen.getByText('Showing 2 of 3 comments')).toBeInTheDocument();
  expect(screen.queryByText('Never expired.')).not.toBeInTheDocument();
  expect(screen.getByText('Rename it.')).toBeInTheDocument();
  expect(screen.getByText('Shorten it.')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Nit (2)' })).toHaveAttribute('aria-pressed', 'true');

  fireEvent.click(screen.getByRole('button', { name: 'All (3)' }));

  expect(screen.getByText('3 comments')).toBeInTheDocument();
  expect(screen.getByText('Never expired.')).toBeInTheDocument();
});

test('a severity with no findings shows a zero count and an empty list', async () => {
  answer({ list_reviews: () => page([review()]), list_findings: () => page(three) });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('Never expired.');

  fireEvent.click(screen.getByRole('button', { name: 'Question (0)' }));

  expect(screen.getByText('Showing 0 of 3 comments')).toBeInTheDocument();
  expect(screen.queryByText('Never expired.')).not.toBeInTheDocument();
});

test('findings and steps load, fail and retry independently', async () => {
  let findingReads = 0;
  const calls = answer({
    list_reviews: () => page([review()]),
    list_findings: () =>
      (findingReads += 1) === 1 ? Promise.reject('findings unavailable') : page(three),
    list_review_steps: () => never(),
  });
  render(<Reviews />);

  await openDetails();

  expect(await screen.findByText('findings unavailable')).toBeInTheDocument();
  expect(screen.getByText('Loading steps…')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
  expect(await screen.findByText('Never expired.')).toBeInTheDocument();
  expect(screen.getByText('Loading steps…')).toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(1);
});

test('a failed steps read keeps the findings and tries the steps again', async () => {
  let stepReads = 0;
  const calls = answer({
    list_reviews: () => page([review()]),
    list_findings: () => page(three),
    list_review_steps: () =>
      (stepReads += 1) === 1 ? Promise.reject('steps unavailable') : stepPage([step()]),
  });
  render(<Reviews />);

  await openDetails();

  expect(await screen.findByText('steps unavailable')).toBeInTheDocument();
  expect(screen.getByText('Never expired.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
  expect(await screen.findByText('read_file')).toBeInTheDocument();
  expect(screen.queryByText('steps unavailable')).not.toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(2);
  expect(callsTo(calls, 'list_findings')).toHaveLength(1);
});

test('a review with no steps says so', async () => {
  answer({ list_reviews: () => page([review()]), list_findings: () => page(three) });
  render(<Reviews />);

  await openDetails();

  expect(await screen.findByText('No steps recorded for this review.')).toBeInTheDocument();
});

test('more steps are loaded on request, once for a double click, and truncation is said', async () => {
  const calls = answer({
    list_reviews: () => page([review()]),
    list_findings: () => page([]),
    list_review_steps: (args) =>
      args.page === 1
        ? stepPage([step()], 2, true)
        : stepPage([step({ id: 's2', position: 2, target: 'src/second.rs' })], 2, true, 2),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('src/first-step.rs');
  expect(
    screen.getByText('Only the first 2 steps are kept. Later steps were not recorded.'),
  ).toBeInTheDocument();
  const more = screen.getByRole('button', { name: 'Load more steps' });

  fireEvent.click(more);
  fireEvent.click(more);

  expect(await screen.findByText('src/second.rs')).toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps').map((call) => call.args.page)).toEqual([1, 2]);
  expect(screen.queryByRole('button', { name: 'Load more steps' })).not.toBeInTheDocument();
});

test('a refused page of more steps keeps the ones shown and can be tried again', async () => {
  let second = 0;
  answer({
    list_reviews: () => page([review()]),
    list_findings: () => page([]),
    list_review_steps: (args) =>
      args.page === 1
        ? stepPage([step()], 2)
        : (second += 1) === 1
          ? Promise.reject('page two failed')
          : stepPage([step({ id: 's2', position: 2, target: 'src/second.rs' })], 2, false, 2),
  });
  render(<Reviews />);
  await openDetails();
  fireEvent.click(await screen.findByRole('button', { name: 'Load more steps' }));

  expect(await screen.findByText('page two failed')).toBeInTheDocument();
  expect(screen.getByText('src/first-step.rs')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

  expect(await screen.findByText('src/second.rs')).toBeInTheDocument();
  expect(screen.queryByText('page two failed')).not.toBeInTheDocument();
});

test('step text is shown as text and long targets are cut by the layout only', async () => {
  const long = `src/${'deep/'.repeat(60)}file.rs`;
  answer({
    list_reviews: () => page([review()]),
    list_findings: () => page([]),
    list_review_steps: () =>
      stepPage([
        step({ tool: '<b>bold</b>', target: '<img src=x onerror=alert(1)>', outcome: '<i>' }),
        step({ id: 's2', position: 2, target: long }),
      ]),
  });
  render(<Reviews />);

  await openDetails();

  expect(await screen.findByText('<img src=x onerror=alert(1)>')).toBeInTheDocument();
  expect(screen.getByText('<b>bold</b>')).toBeInTheDocument();
  expect(document.querySelector('img, b, i')).toBeNull();
  expect(screen.getByText(long)).toHaveAttribute('title', long);
});

test('a failed review shows its reason with the provider name', async () => {
  answer({
    list_reviews: () =>
      page([review({ status: 'failed', reason: 'OpenAI has no saved key. Add one in Settings.' })]),
  });
  render(<Reviews />);

  expect(await screen.findByRole('article')).toHaveTextContent(
    'OpenAI has no saved key. Add one in Settings.',
  );
});

test('a running review shows a running indicator and a finished one does not', async () => {
  answer({ list_reviews: () => page([review({ status: 'running' })]) });
  const { unmount } = render(<Reviews />);
  await openDetails();
  expect(await screen.findByText(/Review in progress/)).toBeInTheDocument();
  unmount();

  answer({ list_reviews: () => page([review({ status: 'draft' })]) });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('No steps recorded for this review.');
  expect(screen.queryByText(/Review in progress/)).not.toBeInTheDocument();
});

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
});

afterEach(() => {
  vi.useRealTimers();
});

const tick = () => act(() => vi.advanceTimersByTimeAsync(POLL_MS));

test('a running review refreshes its steps and the review every few seconds', async () => {
  let reads = 0;
  const calls = answer({
    list_reviews: () => page([review({ status: 'running' })]),
    list_findings: () => page([]),
    list_review_steps: () =>
      stepPage(
        Array.from({ length: (reads += 1) }, (_, at) =>
          step({ id: `${at}`, position: at + 1, target: `file-${at}` }),
        ),
      ),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('file-0');
  const reviewReads = callsTo(calls, 'list_reviews').length;

  await tick();

  expect(await screen.findByText('file-1')).toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(2);
  expect(callsTo(calls, 'list_reviews')).toHaveLength(reviewReads + 1);
});

test('polling asks again only after the previous read came back', async () => {
  const calls = answer({
    list_reviews: () => page([review({ status: 'running' })]),
    list_findings: () => page([]),
    list_review_steps: (args) =>
      args.page === 1 && callsTo(calls, 'list_review_steps').length > 1
        ? never()
        : stepPage([step()]),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('src/first-step.rs');

  await tick();
  await tick();
  await tick();

  expect(callsTo(calls, 'list_review_steps')).toHaveLength(2);
});

test('polling stops after the review finishes, with one last refresh', async () => {
  let listed = 0;
  let reads = 0;
  const calls = answer({
    list_reviews: () => page([review({ status: (listed += 1) < 3 ? 'running' : 'draft' })]),
    list_findings: () => page([]),
    list_review_steps: () =>
      stepPage(
        Array.from({ length: (reads += 1) }, (_, at) =>
          step({ id: `${at}`, position: at + 1, target: `file-${at}` }),
        ),
      ),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('file-0');

  await tick();
  await tick();

  expect(await screen.findByText('file-3')).toBeInTheDocument();
  const afterFinish = callsTo(calls, 'list_review_steps').length;
  await tick();
  await tick();
  await tick();

  expect(callsTo(calls, 'list_review_steps')).toHaveLength(afterFinish);
  expect(screen.queryByText(/Review in progress/)).not.toBeInTheDocument();
  expect(await screen.findByRole('button', { name: 'Post review' })).toBeInTheDocument();
});

test('closing the details stops the polling', async () => {
  const calls = answer({
    list_reviews: () => page([review({ status: 'running' })]),
    list_findings: () => page([]),
    list_review_steps: () => stepPage([step()]),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('src/first-step.rs');
  fireEvent.click(screen.getByRole('button', { name: 'Hide details' }));
  const before = callsTo(calls, 'list_review_steps').length;

  await tick();
  await tick();

  expect(callsTo(calls, 'list_review_steps')).toHaveLength(before);
});

test('leaving the screen stops the polling', async () => {
  const calls = answer({
    list_reviews: () => page([review({ status: 'running' })]),
    list_findings: () => page([]),
    list_review_steps: () => stepPage([step()]),
  });
  const { unmount } = render(<Reviews />);
  await openDetails();
  await screen.findByText('src/first-step.rs');
  unmount();
  const before = callsTo(calls, 'list_review_steps').length;

  await tick();
  await tick();

  expect(callsTo(calls, 'list_review_steps')).toHaveLength(before);
});

test('a refused refresh keeps the steps shown and says so', async () => {
  let reads = 0;
  answer({
    list_reviews: () => page([review({ status: 'running' })]),
    list_findings: () => page([]),
    list_review_steps: () => ((reads += 1) === 1 ? stepPage([step()]) : Promise.reject('gone')),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('src/first-step.rs');

  await tick();

  expect(await screen.findByText(/Could not refresh the steps/)).toBeInTheDocument();
  expect(screen.getByText('src/first-step.rs')).toBeInTheDocument();
});

test('a slow answer for hidden details changes nothing', async () => {
  let release: (value: unknown) => void = () => {};
  const calls = answer({
    list_reviews: () => page([review({ status: 'running' })]),
    list_findings: () => page([]),
    list_review_steps: () => new Promise((resolve) => (release = resolve)),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('Loading steps…');
  fireEvent.click(screen.getByRole('button', { name: 'Hide details' }));

  await act(async () => release(stepPage([step()])));
  await tick();

  expect(screen.queryByText('src/first-step.rs')).not.toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(1);
});

test('a review that stops running while a poll read is pending still gets its last steps', async () => {
  let release: (value: unknown) => void = () => {};
  let listed = 0;
  let reads = 0;
  const calls = answer({
    list_reviews: () => page([review({ status: (listed += 1) === 1 ? 'running' : 'draft' })]),
    list_findings: () => page([]),
    list_review_steps: () => {
      reads += 1;
      if (reads === 2) {
        return new Promise((resolve) => (release = resolve));
      }
      return stepPage(
        Array.from({ length: reads === 1 ? 1 : 2 }, (_, at) =>
          step({ id: `${at}`, position: at + 1, target: `file-${at}` }),
        ),
      );
    },
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('file-0');
  await tick();
  fireEvent.click(screen.getByRole('button', { name: 'Refresh reviews' }));
  await screen.findByRole('button', { name: 'Post review' });
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(2);

  await act(async () => release(stepPage([step({ id: '0', position: 1, target: 'file-0' })])));

  expect(await screen.findByText('file-1')).toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(3);
});

test('a running review does not read its findings again on every poll tick', async () => {
  const calls = answer({
    list_reviews: () => page([review({ status: 'running' })]),
    list_findings: () => page(three),
    list_review_steps: () => stepPage([step()]),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('Never expired.');
  fireEvent.click(screen.getByRole('button', { name: 'Nit (2)' }));

  await tick();
  await tick();
  await tick();

  expect(callsTo(calls, 'list_review_steps').length).toBeGreaterThan(3);
  expect(callsTo(calls, 'list_findings')).toHaveLength(1);
  expect(screen.getByText('Showing 2 of 3 comments')).toBeInTheDocument();
});

test('a review that stops running while the first steps read is pending still gets its last steps', async () => {
  let release: (value: unknown) => void = () => {};
  let listed = 0;
  let reads = 0;
  const calls = answer({
    list_reviews: () => page([review({ status: (listed += 1) === 1 ? 'running' : 'draft' })]),
    list_findings: () => page([]),
    list_review_steps: () => {
      reads += 1;
      if (reads === 1) {
        return new Promise((resolve) => (release = resolve));
      }
      return stepPage([
        step({ id: '0', position: 1, target: 'file-0' }),
        step({ id: '1', position: 2, target: 'file-1' }),
      ]);
    },
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('Loading steps…');
  fireEvent.click(screen.getByRole('button', { name: 'Refresh reviews' }));
  await screen.findByRole('button', { name: 'Post review' });

  await act(async () => release(stepPage([step({ id: '0', position: 1, target: 'file-0' })])));

  expect(await screen.findByText('file-1')).toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(2);
});

test('a failed first steps read leaves no final refresh to fire later', async () => {
  let release: (reason: unknown) => void = () => {};
  let listed = 0;
  const calls = answer({
    list_reviews: () => page([review({ status: (listed += 1) === 1 ? 'running' : 'draft' })]),
    list_findings: () => page([]),
    list_review_steps: () =>
      callsTo(calls, 'list_review_steps').length === 1
        ? new Promise((_, reject) => (release = reject))
        : stepPage([step()]),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('Loading steps…');
  fireEvent.click(screen.getByRole('button', { name: 'Refresh reviews' }));
  await screen.findByRole('button', { name: 'Post review' });

  await act(async () => release('steps unavailable'));
  expect(await screen.findByText('steps unavailable')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

  expect(await screen.findByText('src/first-step.rs')).toBeInTheDocument();
  expect(callsTo(calls, 'list_review_steps')).toHaveLength(2);
});

const place = (changed: Partial<TrailStep> = {}): TrailStep => ({
  role: 'cause',
  path: 'src/session.rs',
  line: 42,
  side: 'right',
  checked: true,
  ...changed,
});

async function openWith(shown: Finding) {
  answer({ list_reviews: () => page([review()]), list_findings: () => page([shown]) });
  render(<Reviews />);
  await openDetails();
  await screen.findByText(shown.body);
  return screen.getByRole('article');
}

const flowLines = () =>
  within(screen.getByRole('list', { name: 'Flow' }))
    .getAllByRole('listitem')
    .map((item) => item.textContent);

test('the flow lists role, path and line in order and marks an unchecked place', async () => {
  await openWith(
    finding({
      trail: [
        place(),
        place({ role: 'through', path: 'src/store.rs', line: 8, side: 'left' }),
        place({ role: 'breaks', path: 'src/gate.rs', line: 77, side: 'left', checked: false }),
        place({ role: 'fix', path: 'src/expiry.rs', line: 5 }),
      ],
    }),
  );

  expect(flowLines()).toEqual([
    'Cause: src/session.rs:42',
    'Through: src/store.rs:8 (removed line)',
    'Breaks: src/gate.rs (not checked)',
    'Fix: src/expiry.rs:5',
  ]);
});

test('a finding without a flow shows its location and no flow', async () => {
  const card = await openWith(finding({ side: 'left' }));

  expect(card).toHaveTextContent('src/session.rs:42 (removed line)');
  expect(screen.queryByRole('list', { name: 'Flow' })).not.toBeInTheDocument();
  expect(screen.queryByText('Flow')).not.toBeInTheDocument();
});

test.each([
  ['no place is checked', [place({ side: 'left', checked: false })]],
  [
    'only other places are checked',
    [
      place({ side: 'left', checked: false }),
      place({ path: 'src/gate.rs', side: 'left' }),
      place({ line: 41, side: 'left' }),
      place(),
    ],
  ],
])('the header shows no line number when %s at the location', async (_, trail) => {
  await openWith(finding({ side: 'left', trail }));

  const header = screen.getByText('Blocker').closest('p');
  expect(header).toHaveTextContent(/^Blocker src\/session\.rs$/);
});

test('the header keeps the line number when its place is checked', async () => {
  await openWith(finding({ trail: [place()] }));

  expect(screen.getByText('Blocker').closest('p')).toHaveTextContent('src/session.rs:42');
});

test.each([
  ['an unchecked place', [place({ checked: false })], /^Blocker src\/session\.rs$/],
  ['a checked place', [place()], /^Blocker src\/session\.rs:42$/],
  ['no stored place', [], /^Blocker src\/session\.rs:42$/],
])(
  'a rejected candidate with %s shows its header accordingly and no flow',
  async (_, trail, header) => {
    await openWith(finding({ rejectionReason: 'The caller holds the lock.', trail }));

    expect(screen.getByText('Blocker').closest('p')).toHaveTextContent(header);
    expect(screen.queryByRole('list', { name: 'Flow' })).not.toBeInTheDocument();
  },
);

test('a rejected candidate raised by a lesson shows the lesson', async () => {
  await openWith(
    finding({ rejectionReason: 'The caller holds the lock.', lesson: 'Expire every session.' }),
  );

  expect(screen.getByText('Lesson: Expire every session.')).toBeInTheDocument();
});

test('a comment raised by a lesson shows the lesson, also while it is edited, and others do not', async () => {
  answer({
    list_reviews: () => page([review()]),
    list_findings: () =>
      page([
        finding({ id: 'a', body: 'Never expired.', lesson: 'Expire every session.' }),
        finding({ id: 'b', body: 'Rename it.' }),
      ]),
  });
  render(<Reviews />);
  await openDetails();
  await screen.findByText('Never expired.');
  expect(screen.getAllByText(/^Lesson:/)).toHaveLength(1);

  fireEvent.click(screen.getAllByRole('button', { name: 'Edit' })[0]!);

  expect(screen.getByText('Lesson: Expire every session.')).toBeInTheDocument();
});
