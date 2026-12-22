import { expect, test, type Page } from '@playwright/test';
import { capture, inTurn, mockIpc, rejects, type IpcResponses } from './support/evidence';
import { lesson, lessonPage, watchedRepository } from './support/lessons';
import { emptySettings } from './support/settings';

async function open(page: Page, responses: IpcResponses) {
  await mockIpc(page, {
    ...emptySettings,
    list_repositories: watchedRepository,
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
