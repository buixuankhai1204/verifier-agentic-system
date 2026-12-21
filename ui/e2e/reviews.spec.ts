import { expect, test, type Page } from '@playwright/test';
import { capture, mockIpc, type IpcResponses } from './support/evidence';
import { emptySettings } from './support/settings';

const review = {
  id: '01920000-0000-7000-8000-000000000007',
  number: 7,
  title: 'Cache the session',
  headSha: '0123456789abcdef0123456789abcdef01234567',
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
  await capture(browser, 'reviews-empty');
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
    list_findings: page([{ ...comment, path: long, body: long }]),
  });

  await browser.getByRole('button', { name: 'Show details' }).click();
  await expect(browser.getByRole('heading', { name: 'Files read' })).toBeVisible();

  const overflow = await browser.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
});
