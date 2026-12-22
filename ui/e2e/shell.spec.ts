import { expect, test } from '@playwright/test';
import { capture, inTurn, mockIpc, rejects } from './support/evidence';
import { emptySettings } from './support/settings';

const nav = (page: import('@playwright/test').Page) =>
  page.getByRole('navigation', { name: 'Views' });

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`${scheme} scheme`, () => {
    test.use({ colorScheme: scheme });

    test(`the shell opens on reviews and each view opens from the navigation by keyboard (${scheme})`, async ({
      page,
    }) => {
      await mockIpc(page, emptySettings);
      await page.goto('/');

      await expect(nav(page).getByRole('button', { name: 'Reviews' })).toHaveAttribute(
        'aria-current',
        'page',
      );
      await expect(page.getByRole('heading', { level: 2, name: 'Reviews' })).toBeVisible();
      await capture(page, `shell-${scheme}`);

      await page.keyboard.press('Tab');
      await expect(nav(page).getByRole('button', { name: 'Reviews' })).toBeFocused();
      await page.keyboard.press('Tab');
      await expect(nav(page).getByRole('button', { name: 'Lessons' })).toBeFocused();
      await page.keyboard.press('Enter');
      await expect(nav(page).getByRole('button', { name: 'Lessons' })).toHaveAttribute(
        'aria-current',
        'page',
      );
      await expect(page.getByRole('heading', { level: 2, name: 'Lessons' })).toBeVisible();

      await page.keyboard.press('Shift+Tab');
      await expect(nav(page).getByRole('button', { name: 'Settings' })).toBeFocused();
      await page.keyboard.press('Space');
      await expect(nav(page).getByRole('button', { name: 'Settings' })).toHaveAttribute(
        'aria-current',
        'page',
      );
      await expect(page.getByRole('heading', { level: 2, name: 'AI provider' })).toBeVisible();
    });
  });
}

test('a failed list shows the error with Retry, which asks again and then shows the empty state', async ({
  page,
}) => {
  await mockIpc(page, {
    ...emptySettings,
    list_reviews: inTurn(rejects('the database is locked'), emptySettings.list_reviews),
  });
  await page.goto('/');

  const failure = page.getByRole('alert').filter({ hasText: 'the database is locked' });
  await expect(failure).toBeVisible();
  await capture(page, 'shared-states');

  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(failure).toBeHidden();
  await expect(page.getByText('No review yet.')).toBeVisible();
});
