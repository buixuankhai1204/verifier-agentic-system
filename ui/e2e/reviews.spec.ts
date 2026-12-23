import { expect, test, type Page } from '@playwright/test';
import { capture, inTurn, mockIpc, pending, rejects, type IpcResponses } from './support/evidence';
import { filterByStatus, hoursAgo } from './support/reviews';
import { emptySettings } from './support/settings';

const review = {
  id: '01920000-0000-7000-8000-000000000007',
  number: 7,
  title: 'Cache the session',
  headSha: '0123456789abcdef0123456789abcdef01234567',
  createdAt: hoursAgo(3),
  repository: 'acme/web',
  status: 'draft',
  reason: null,
  summary: 'One problem in session handling.',
  filesRead: ['src/session.rs', 'src/middleware.rs'],
  filesSkipped: ['Cargo.lock: generated file'],
  relatedSkipped: ['callers of expire: too many matches'],
  checksApplied: ['src/**/*.rs'],
  notes: [],
};

const comment = {
  id: 'f1',
  severity: 'blocker',
  rejectionReason: null,
  path: 'src/session.rs',
  line: 42,
  side: 'right',
  scenario: 'A stolen cookie works forever.',
  body: 'The session is never expired.',
  trail: [],
  lesson: null,
};

const rejected = {
  ...comment,
  id: 'f2',
  severity: 'question',
  line: 57,
  scenario: null,
  body: 'Is the map read without a lock?',
  rejectionReason: 'The only caller holds the lock.',
};

const page = (items: unknown[]) => ({ items, total: items.length, page: 1, perPage: 20 });

async function open(browser: Page, responses: IpcResponses = {}) {
  await mockIpc(browser, { ...emptySettings, ...responses });
  await browser.goto('/');
  await expect(browser.getByRole('heading', { name: 'Reviews' })).toBeVisible();
}

test('a new install has no review', async ({ page: browser }) => {
  await open(browser);

  await expect(browser.getByText('No review yet.')).toBeVisible();
  await expect(browser.getByText(/Watch a repository in Settings/)).toBeVisible();
  await capture(browser, 'reviews-empty');
});

const queue = [
  review,
  {
    ...review,
    id: 'r8',
    number: 8,
    title: 'Retry the upload',
    status: 'posted',
    createdAt: hoursAgo(30),
    repository: 'acme/api',
  },
  {
    ...review,
    id: 'r9',
    number: 9,
    title: 'Name the timeout',
    status: 'failed',
    reason: 'the AI provider rejected the key',
    createdAt: hoursAgo(1),
  },
  {
    ...review,
    id: 'r10',
    number: 10,
    title: 'Rename the flag',
    status: 'draft',
    createdAt: hoursAgo(52),
    repository: 'acme/api',
  },
];

test('the list shows chips, repository, number, age and a count', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 1000, height: 1000 });
  await mockIpc(browser, emptySettings);
  await filterByStatus(browser, queue);
  await browser.goto('/');

  await expect(browser.getByText('4 reviews')).toBeVisible();
  await expect(browser.getByText('acme/api').first()).toBeVisible();
  await expect(browser.getByText('3 hours ago')).toBeVisible();
  await browser
    .getByRole('heading', { name: 'Reviews' })
    .evaluate((element) => element.scrollIntoView({ block: 'start' }));
  await capture(browser, 'reviews-list');
});

test('choosing a status narrows the list and the count', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 1000, height: 1000 });
  await mockIpc(browser, emptySettings);
  await filterByStatus(browser, queue);
  await browser.goto('/');

  await browser.getByRole('combobox', { name: 'Status' }).selectOption('draft');

  await expect(browser.getByText('2 reviews (draft)')).toBeVisible();
  await expect(browser.getByRole('article')).toHaveCount(2);
  await expect(browser.getByText('#9 Name the timeout')).toHaveCount(0);
  await browser
    .getByRole('heading', { name: 'Reviews' })
    .evaluate((element) => element.scrollIntoView({ block: 'start' }));
  await capture(browser, 'reviews-filtered');
});

test('a slow list shows a skeleton', async ({ page: browser }) => {
  await mockIpc(browser, { ...emptySettings, list_reviews: pending });
  await browser.goto('/');

  await expect(browser.getByText('Loading reviews…')).toBeAttached();
  await capture(browser, 'reviews-loading');
});

test('a routed review shows its level and model', async ({ page: browser }) => {
  await open(browser, {
    list_reviews: page([{ ...review, complexity: 'high', routedModel: 'claude-opus-5' }]),
  });

  const routing = browser.getByLabel('Routing');
  await expect(routing).toContainText('Large pull request');
  await expect(routing).toContainText('Routed to claude-opus-5');
  await capture(browser, 'review-routed');
});

test('a review made before routing shows no badges', async ({ page: browser }) => {
  await open(browser, { list_reviews: page([review]) });

  await expect(browser.getByRole('article')).toBeVisible();
  await expect(browser.getByLabel('Routing')).toHaveCount(0);
  await capture(browser, 'review-unrouted');
});

test('a refused list shows the reason and Try again', async ({ page: browser }) => {
  await open(browser, {
    list_reviews: inTurn(rejects('the database is locked'), page([review])),
  });

  await expect(
    browser.getByRole('alert').filter({ hasText: 'the database is locked' }),
  ).toBeVisible();
  await capture(browser, 'reviews-error');
  await browser.getByRole('button', { name: 'Try again' }).click();

  await expect(browser.getByRole('article')).toHaveCount(1);
});

test('a failed review says why', async ({ page: browser }) => {
  await open(browser, {
    list_reviews: page([
      { ...review, status: 'failed', reason: 'the AI provider rejected the key' },
    ]),
  });

  await expect(browser.getByText('the AI provider rejected the key')).toBeVisible();
  await capture(browser, 'review-failed');
});

test('a stale review says why', async ({ page: browser }) => {
  await open(browser, { list_reviews: page([{ ...review, status: 'stale' }]) });

  await expect(browser.getByText(/got a new commit after this review of 0123456/)).toBeVisible();
  await capture(browser, 'review-stale');
});

test('a review shows its comments, coverage and rejected candidates', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 1000, height: 960 });
  await open(browser, {
    list_reviews: page([review]),
    list_findings: page([comment, rejected]),
  });

  await browser.getByRole('button', { name: 'Show details' }).click();

  await expect(
    browser.getByText('Rejected because: The only caller holds the lock.'),
  ).toBeVisible();
  await expect(browser.getByText('src/**/*.rs')).toBeVisible();
  await browser
    .getByRole('heading', { name: 'Reviews' })
    .evaluate((element) => element.scrollIntoView({ block: 'start' }));
  await capture(browser, 'review-coverage');
});

test('long review text does not scroll sideways at 375 px', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 375, height: 720 });
  const long = 'a'.repeat(200);
  await open(browser, {
    list_reviews: page([{ ...review, title: long, filesRead: [long] }]),
    list_findings: page([{ ...comment, path: long, body: long, lesson: long }]),
  });

  await browser.getByRole('button', { name: 'Show details' }).click();
  await expect(browser.getByRole('heading', { name: 'Files read' })).toBeVisible();

  const overflow = await browser.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
});

test('a draft can be edited before it is posted', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 1000, height: 840 });
  const second = { ...comment, id: 'f3', severity: 'nit', line: 7, scenario: null };
  await open(browser, {
    list_reviews: page([review]),
    list_findings: page([comment, { ...second, body: 'Name the timeout.' }]),
  });

  await browser.getByRole('button', { name: 'Show details' }).click();
  await browser.getByRole('button', { name: 'Edit' }).first().click();
  await browser.getByRole('textbox', { name: 'Comment' }).fill('Expire the session after an hour.');

  await expect(browser.getByRole('button', { name: 'Post review' })).toHaveAttribute(
    'aria-disabled',
    'true',
  );
  await capture(browser, 'review-draft');
});

test('a posted draft says it is on GitHub', async ({ page: browser }) => {
  const posted = { ...review, status: 'posted' };
  await open(browser, {
    list_reviews: inTurn(page([review]), page([posted])),
    post_review: posted,
  });

  await browser.getByRole('button', { name: 'Post review' }).click();

  await expect(browser.getByText('Posted to GitHub.')).toBeVisible();
  await expect(browser.getByRole('button', { name: 'Post review' })).toHaveCount(0);
  await capture(browser, 'review-posted');
});

test('a post that failed says why and can be tried again', async ({ page: browser }) => {
  const refused = { ...review, reason: 'GitHub refused the review: line 42 is not in the diff' };
  await open(browser, {
    list_reviews: inTurn(page([review]), page([refused])),
    post_review: refused,
  });

  await browser.getByRole('button', { name: 'Post review' }).click();

  await expect(browser.getByRole('alert')).toContainText('line 42 is not in the diff');
  await expect(browser.getByRole('button', { name: 'Post review' })).toBeVisible();
  await capture(browser, 'review-post-failed');
});

test('a comment can be edited at 375 px without scrolling sideways', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 375, height: 720 });
  await open(browser, {
    list_reviews: page([review]),
    list_findings: page([{ ...comment, body: 'a'.repeat(200) }]),
  });

  await browser.getByRole('button', { name: 'Show details' }).click();
  await browser.getByRole('button', { name: 'Edit' }).click();
  await expect(browser.getByRole('textbox', { name: 'Comment' })).toBeFocused();

  const overflow = await browser.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
});

const watched = (name: string, id: string) => ({
  id,
  owner: 'acme',
  name,
  branchPattern: 'task/*',
  autoPost: false,
});

const scanned = (repositoryId: string, changed: object = {}) => ({
  repositoryId,
  dailyLimitReached: false,
  error: null,
  ...changed,
});

const scanning = (items: unknown[], changed: object = {}) => ({
  list_repositories: page([watched('api', 'a'), watched('web', 'w')]),
  scan_status: {
    scanning: false,
    lastFinishedAt: '2026-12-22T08:30:00+00:00',
    repositories: page(items),
    ...changed,
  },
});

test('a running scan is shown', async ({ page: browser }) => {
  await open(browser, scanning([scanned('a'), scanned('w')], { scanning: true }));

  await expect(browser.getByText('Scanning for pull requests…')).toBeVisible();
  await capture(browser, 'scan-running');
});

test('a repository at its daily limit says so', async ({ page: browser }) => {
  await open(browser, scanning([scanned('a', { dailyLimitReached: true }), scanned('w')]));

  await expect(browser.getByRole('listitem', { name: 'acme/api' })).toContainText(
    'Daily review limit reached',
  );
  await capture(browser, 'scan-daily-limit');
});

test('a repository error is shown under that repository at 375 px', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 375, height: 720 });
  const error = `GitHub could not be reached: ${'a'.repeat(120)}`;
  await open(browser, scanning([scanned('a'), scanned('w', { error })]));

  await expect(browser.getByRole('listitem', { name: 'acme/web' })).toContainText(
    'GitHub could not be reached',
  );
  const overflow = await browser.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
  await capture(browser, 'scan-repository-error');
});

test('a failed review can be queued again', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 1000, height: 840 });
  const broken = { ...review, status: 'failed', reason: 'the AI provider rejected the key' };
  const other = { ...broken, id: 'r8', number: 8, title: 'Retry the upload' };
  const draft = { ...review, id: 'r9', number: 9, title: 'Name the timeout' };
  const queued = { ...review, status: 'queued' };
  await open(browser, {
    ...scanning([scanned('a'), scanned('w')]),
    list_reviews: inTurn(page([broken, other, draft]), page([queued, other, draft])),
    review_now: queued,
  });

  await browser.getByRole('button', { name: 'Review now' }).first().click();

  await expect(browser.getByText('Queued for review.')).toBeVisible();
  await expect(browser.getByRole('button', { name: 'Review now' })).toHaveCount(1);
  await capture(browser, 'scan-review-now');
});

test('a failed outcome read is shown in the scan status', async ({ page: browser }) => {
  const error = 'what became of the comments on #12 could not be read: GitHub could not be reached';
  await open(browser, scanning([scanned('a'), scanned('w', { error })]));

  await expect(browser.getByRole('listitem', { name: 'acme/web' })).toContainText(
    'what became of the comments on #12 could not be read',
  );
  await capture(browser, 'scan-outcome-failed');
});
