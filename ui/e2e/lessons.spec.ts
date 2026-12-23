import { expect, test, type Page } from '@playwright/test';
import { capture, inTurn, mockIpc, pending, rejects, type IpcResponses } from './support/evidence';
import { commentResults, lesson, lessonPage, watchedRepository } from './support/lessons';
import { emptySettings } from './support/settings';

async function open(page: Page, responses: IpcResponses) {
  await mockIpc(page, {
    ...emptySettings,
    list_repositories: watchedRepository,
    comment_results: commentResults(),
    ...responses,
  });
  await page.goto('/');
  await page
    .getByRole('navigation', { name: 'Views' })
    .getByRole('button', { name: 'Lessons' })
    .click();
  await page.getByRole('button', { name: 'Show lessons' }).click();
}

async function shot(page: Page, name: string) {
  await page
    .getByRole('heading', { name: 'Lessons', exact: true })
    .evaluate((element) => element.scrollIntoView({ block: 'start' }));
  await capture(page, name);
}

test('a repository with nothing learned says so', async ({ page }) => {
  await open(page, { list_lessons: lessonPage() });

  await expect(page.getByText('No proposed lesson.')).toBeVisible();
  await shot(page, 'lessons-empty');
});

test('a proposed lesson shows its evidence and is accepted', async ({ page }) => {
  await open(page, {
    list_lessons: inTurn(
      lessonPage(lesson('proposed')),
      lessonPage(),
      lessonPage(lesson('accepted')),
    ),
    accept_lesson: lesson('accepted'),
  });
  await expect(page.getByText('We return early here')).toBeVisible();
  await shot(page, 'lessons-proposed');

  await page.getByRole('button', { name: 'Accept', exact: true }).click();
  await expect(page.getByText('Lesson accepted.')).toBeVisible();
  await page.getByRole('button', { name: 'Accepted' }).click();

  await expect(page.getByRole('button', { name: 'Retire', exact: true })).toBeVisible();
  await shot(page, 'lessons-accepted');
});

test('a lesson is edited', async ({ page }) => {
  await open(page, { list_lessons: lessonPage(lesson('proposed')) });

  await page.getByRole('button', { name: 'Edit' }).click();

  await expect(page.getByRole('form', { name: 'Edit lesson' })).toBeVisible();
  await shot(page, 'lessons-edit');
});

test('a retired lesson is listed apart', async ({ page }) => {
  await open(page, { list_lessons: inTurn(lessonPage(), lessonPage(lesson('retired'))) });
  await expect(page.getByText('No proposed lesson.')).toBeVisible();

  await page.getByRole('button', { name: 'Retired' }).click();

  await expect(page.getByRole('button', { name: 'Accept', exact: true })).toBeVisible();
  await shot(page, 'lessons-retired');
});

test('delete asks first', async ({ page }) => {
  await open(page, { list_lessons: lessonPage(lesson('proposed')) });

  await page.getByRole('button', { name: 'Delete' }).click();

  await expect(page.getByRole('button', { name: 'Keep lesson' })).toBeFocused();
  await shot(page, 'lessons-delete-confirm');
});

test('a failed action says why', async ({ page }) => {
  await open(page, {
    list_lessons: lessonPage(lesson('proposed')),
    accept_lesson: rejects('there is no such lesson'),
  });

  await page.getByRole('button', { name: 'Accept', exact: true }).click();

  await expect(page.getByRole('alert')).toHaveText('there is no such lesson');
  await shot(page, 'lessons-action-failed');
});

test('lessons do not scroll sideways at 375 px', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 720 });
  await open(page, {
    list_lessons: lessonPage({ ...lesson('proposed'), text: 'a'.repeat(400) }),
  });
  await expect(page.getByRole('button', { name: 'Accept', exact: true })).toBeVisible();

  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );

  expect(overflow).toBe(0);
});

test('lessons being read show the placeholder', async ({ page }) => {
  await open(page, { list_lessons: pending });

  await expect(page.getByText('Loading lessons…')).toBeVisible();
  await shot(page, 'lessons-loading');
});

test('lessons that cannot be read show the reason and Try again', async ({ page }) => {
  await open(page, { list_lessons: inTurn(rejects('the database is locked'), lessonPage()) });

  await expect(page.getByRole('alert')).toHaveText('the database is locked');
  await shot(page, 'lessons-error');

  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByText('No proposed lesson.')).toBeVisible();
});

test.describe('dark scheme', () => {
  test.use({ colorScheme: 'dark' });

  test('a lesson list holds in dark', async ({ page }) => {
    await open(page, { list_lessons: lessonPage(lesson('proposed')) });

    await expect(page.getByText('We return early here')).toBeVisible();
    await shot(page, 'lessons-list-dark');
  });
});

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`${scheme} at 900 px`, () => {
    test.use({ colorScheme: scheme, viewport: { width: 900, height: 700 } });

    test(`lessons do not scroll sideways and show focus (${scheme})`, async ({ page }) => {
      await open(page, {
        list_lessons: lessonPage({ ...lesson('proposed'), text: 'x'.repeat(200) }),
      });
      await expect(page.getByText('We return early here')).toBeVisible();

      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(overflow).toBe(0);

      const accept = page.getByRole('button', { name: 'Accept', exact: true });
      await accept.focus();
      await page.keyboard.press('Shift+Tab');
      await page.keyboard.press('Tab');
      await expect(accept).toBeFocused();
      const outline = await accept.evaluate((element) => {
        const style = getComputedStyle(element);
        return { width: style.outlineWidth, style: style.outlineStyle, color: style.outlineColor };
      });
      expect(outline.style).not.toBe('none');
      expect(outline.width).toBe('3px');
      expect(outline.color).toBe(
        await page.evaluate(() => {
          const probe = document.createElement('span');
          probe.style.color = 'var(--color-focus)';
          document.body.append(probe);
          const color = getComputedStyle(probe).color;
          probe.remove();
          return color;
        }),
      );
    });
  });
}

const tracked = (changed: object) => ({ ...lesson('accepted'), ...changed });

async function openAccepted(page: Page, responses: IpcResponses) {
  await open(page, responses);
  await page.getByRole('button', { name: 'Accepted' }).click();
  await expect(page.getByRole('heading', { name: /^Accepted lessons of/ })).toBeVisible();
}

test('a lesson shows where it came from', async ({ page }) => {
  await openAccepted(page, { list_lessons: lessonPage(tracked({ origin: 'fix' })) });

  await expect(page.getByText('From a solved bug')).toBeVisible();
  await shot(page, 'lessons-origin');
});

test('a lesson shows how its comments did', async ({ page }) => {
  await openAccepted(page, {
    list_lessons: lessonPage(
      tracked({
        origin: 'correction',
        record: { raised: 7, changed: 4, unchanged: 2, removed: 1 },
      }),
    ),
  });

  await expect(page.getByText('Raised 7 comments: 4 changed')).toBeVisible();
  await shot(page, 'lessons-record');
});

test('a lesson that is not helping is marked at 375 px', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  await openAccepted(page, {
    list_lessons: lessonPage(
      tracked({
        record: { raised: 6, changed: 1, unchanged: 3, removed: 2 },
        notHelping: true,
      }),
    ),
  });

  await expect(page.getByText('Not helping')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Retire', exact: true })).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
  await shot(page, 'lessons-not-helping');
});

test('the results of a repository are shown', async ({ page }) => {
  await openAccepted(page, {
    list_lessons: lessonPage(tracked({})),
    comment_results: commentResults(12, 5, 3),
  });

  await expect(page.getByText('Last 20 comments with a result')).toBeVisible();
  await shot(page, 'lessons-results');
});

test('a repository without results says so', async ({ page }) => {
  await openAccepted(page, { list_lessons: lessonPage(tracked({})) });

  await expect(page.getByText('No comment has a result yet.')).toBeVisible();
  await shot(page, 'lessons-results-empty');
});

test('lessons that cannot be read say why', async ({ page }) => {
  await open(page, {
    list_lessons: rejects('the database is locked'),
    comment_results: commentResults(2, 1, 0),
  });

  await expect(page.getByRole('alert')).toHaveText('the database is locked');
  await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
  await shot(page, 'lessons-error');
});

test('results that cannot be read say why', async ({ page }) => {
  await openAccepted(page, {
    list_lessons: lessonPage(tracked({})),
    comment_results: rejects('the database is locked'),
  });

  await expect(page.getByRole('alert')).toHaveText('the database is locked');
  await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
  await shot(page, 'lessons-results-failed');
});
