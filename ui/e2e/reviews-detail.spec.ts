import { expect, test, type Page } from '@playwright/test';
import { capture, mockIpc, pending, rejects, type IpcResponses } from './support/evidence';
import { hoursAgo, pageOf, stepsOf } from './support/reviews';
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
  summary: 'Two problems in session handling and one naming nit.',
  filesRead: ['src/session.rs', 'src/middleware.rs'],
  filesSkipped: ['Cargo.lock: generated file'],
  relatedSkipped: [],
  checksApplied: ['src/**/*.rs'],
  notes: [],
};

const finding = (id: string, severity: string, line: number, body: string) => ({
  id,
  severity,
  rejectionReason: null,
  path: 'src/session.rs',
  line,
  side: 'right',
  scenario: null,
  body,
  trail: [],
  lesson: null as string | null,
});

const findings = pageOf([
  finding('f1', 'blocker', 42, 'The session is never expired.'),
  finding('f2', 'shouldFix', 57, 'The map is read without a lock.'),
  finding('f3', 'nit', 61, 'Rename the helper to say what it expires.'),
  finding('f4', 'nit', 75, 'Prefer a named constant for the timeout.'),
]);

async function open(browser: Page, responses: IpcResponses, status = 'draft') {
  await browser.setViewportSize({ width: 1000, height: 1150 });
  await mockIpc(browser, {
    ...emptySettings,
    list_reviews: pageOf([{ ...review, status }]),
    list_findings: findings,
    list_review_steps: stepsOf(5),
    ...responses,
  });
  await browser.goto('/');
  await browser.getByRole('button', { name: 'Show details' }).click();
  await browser
    .getByRole('article')
    .evaluate((element) => element.scrollIntoView({ block: 'start' }));
}

test('an open review shows its summary, findings and five steps', async ({ page: browser }) => {
  await open(browser, {});

  await expect(browser.getByText('The session is never expired.')).toBeVisible();
  await expect(browser.getByText('src/session.rs:42')).toBeVisible();
  await expect(browser.locator('.steps li').filter({ hasText: 'grep' })).toBeVisible();
  await expect(browser.locator('.steps li')).toHaveCount(5);
  await capture(browser, 'review-detail-timeline');
});

test('a running review shows the running indicator and its steps so far', async ({
  page: browser,
}) => {
  await open(browser, { list_findings: pageOf([]), list_review_steps: stepsOf(3) }, 'running');

  await expect(browser.getByText(/Review in progress/)).toBeVisible();
  await expect(browser.locator('.steps li')).toHaveCount(3);
  await capture(browser, 'review-detail-running');
});

test('the severity filter hides other findings and the count follows', async ({
  page: browser,
}) => {
  await open(browser, {});
  await expect(browser.getByText('4 comments')).toBeVisible();

  await browser.getByRole('button', { name: 'Nit (2)' }).click();

  await expect(browser.getByText('Showing 2 of 4 comments')).toBeVisible();
  await expect(browser.getByText('The session is never expired.')).toHaveCount(0);
  await expect(browser.getByText('Rename the helper to say what it expires.')).toBeVisible();
  await capture(browser, 'review-findings-filtered');
});

test('findings that are loading show a skeleton while the steps load', async ({
  page: browser,
}) => {
  await open(browser, { list_findings: pending });

  await expect(browser.getByText('Loading comments…')).toBeAttached();
  await expect(browser.locator('.steps li')).toHaveCount(5);
  await capture(browser, 'review-findings-loading');
});

test('a review with no findings says so and still shows the steps', async ({ page: browser }) => {
  await open(browser, { list_findings: pageOf([]) });

  await expect(
    browser.getByText('This review has no comments and no rejected candidates.'),
  ).toBeVisible();
  await expect(browser.locator('.steps li')).toHaveCount(5);
  await capture(browser, 'review-findings-empty');
});

test('findings that fail show the error and Retry while the steps stay', async ({
  page: browser,
}) => {
  await open(browser, { list_findings: rejects('the database is locked') });

  await expect(browser.getByRole('alert')).toHaveText('the database is locked');
  await expect(browser.getByRole('button', { name: 'Try again' })).toBeVisible();
  await expect(browser.locator('.steps li')).toHaveCount(5);
  await capture(browser, 'review-findings-error');
});

test('a truncated timeline says the agent took more steps than were kept', async ({
  page: browser,
}) => {
  await open(browser, { list_review_steps: stepsOf(5, true) });

  await expect(browser.getByText(/Later steps were not recorded/)).toBeVisible();
  await capture(browser, 'review-steps-truncated');
});

test('steps that are loading show a skeleton while the findings show', async ({
  page: browser,
}) => {
  await open(browser, { list_review_steps: pending });

  await expect(browser.getByText('Loading steps…')).toBeAttached();
  await expect(browser.getByText('The session is never expired.')).toBeVisible();
  await capture(browser, 'review-steps-loading');
});

test('a review with no steps says so while the findings show', async ({ page: browser }) => {
  await open(browser, { list_review_steps: pageOf([], { truncated: false }) });

  await expect(browser.getByText('No steps recorded for this review.')).toBeVisible();
  await expect(browser.getByText('The session is never expired.')).toBeVisible();
  await capture(browser, 'review-steps-empty');
});

test('steps that fail show the error and Retry while the findings stay', async ({
  page: browser,
}) => {
  await open(browser, { list_review_steps: rejects('the steps could not be read') });

  await expect(browser.getByText('the steps could not be read')).toBeVisible();
  await expect(browser.getByText('The session is never expired.')).toBeVisible();
  await capture(browser, 'review-steps-error');
});

test('a failed review shows its reason with the provider name', async ({ page: browser }) => {
  await browser.setViewportSize({ width: 1000, height: 700 });
  await mockIpc(browser, {
    ...emptySettings,
    list_reviews: pageOf([
      {
        ...review,
        status: 'failed',
        summary: '',
        reason: 'OpenAI has no saved key. Add one in Settings.',
      },
    ]),
  });
  await browser.goto('/');

  await expect(browser.getByText('OpenAI has no saved key. Add one in Settings.')).toBeVisible();
  await expect(browser.getByRole('button', { name: 'Review now' })).toBeVisible();
  await browser
    .getByRole('article')
    .evaluate((element) => element.scrollIntoView({ block: 'start' }));
  await capture(browser, 'review-failed-provider');
});

const place = (role: string, path: string, line: number, checked = true) => ({
  role,
  path,
  line,
  side: 'right',
  checked,
});

const traced = (trail: unknown[], body = 'The session is never expired.') =>
  pageOf([{ ...finding('f1', 'blocker', 42, body), trail }]);

async function showsWithinNarrowWindow(browser: Page) {
  await browser.setViewportSize({ width: 375, height: 800 });
  expect(await browser.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
    375,
  );
  await browser.setViewportSize({ width: 1000, height: 1150 });
}

test('a finding shows its flow in order', async ({ page: browser }) => {
  await open(browser, {
    list_findings: traced([
      place('cause', 'src/session.rs', 42),
      place('through', 'src/store/sessions.rs', 118),
      place('breaks', 'src/middleware.rs', 27),
      place('fix', 'src/session/expiry/background_sweeper_configuration.rs', 9),
    ]),
  });

  await expect(browser.getByRole('list', { name: 'Flow' }).getByRole('listitem')).toHaveCount(4);
  await showsWithinNarrowWindow(browser);
  await capture(browser, 'finding-flow');
});

test('an unchecked place is marked and shows no line number', async ({ page: browser }) => {
  await open(browser, {
    list_findings: traced([
      place('cause', 'src/session.rs', 42, false),
      place('fix', 'src/middleware.rs', 27, false),
    ]),
  });

  await expect(browser.getByText('(not checked)')).toHaveCount(2);
  await expect(browser.getByText(/:42|:27/)).toHaveCount(0);
  await capture(browser, 'finding-flow-unchecked');
});

test('a finding without a flow looks as before', async ({ page: browser }) => {
  await open(browser, { list_findings: traced([]) });

  await expect(browser.getByText('src/session.rs:42')).toBeVisible();
  await expect(browser.getByRole('list', { name: 'Flow' })).toHaveCount(0);
  await capture(browser, 'finding-without-flow');
});

test('a comment raised by a lesson shows the lesson', async ({ page: browser }) => {
  await open(browser, {
    list_findings: pageOf([
      {
        ...finding('f1', 'blocker', 42, 'The session is never expired.'),
        lesson: 'Every session the app creates must have an expiry.',
      },
    ]),
  });

  await expect(
    browser.getByText('Lesson: Every session the app creates must have an expiry.'),
  ).toBeVisible();
  await capture(browser, 'review-comment-lesson');
});
