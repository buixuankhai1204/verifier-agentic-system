import { expect, test, type Locator, type Page } from '@playwright/test';
import { capture, inTurn, mockIpc, pending, rejects, type IpcResponses } from './support/evidence';
import { emptySettings } from './support/settings';

const watched = {
  id: '01920000-0000-7000-8000-000000000001',
  owner: 'acme',
  name: 'web',
  branchPattern: 'task/*',
  autoPost: false,
};

async function open(page: Page, responses: IpcResponses = {}) {
  await mockIpc(page, { ...emptySettings, ...responses });
  await page.goto('/');
  await page
    .getByRole('navigation', { name: 'Views' })
    .getByRole('button', { name: 'Settings' })
    .click();
  await expect(page.getByLabel('Model')).toBeVisible();
}

const toTop = (target: Locator) =>
  target.evaluate((element) => element.scrollIntoView({ block: 'start' }));

async function enterToken(page: Page) {
  await page.getByLabel('GitHub token').fill('typed-token');
  await page.getByRole('button', { name: 'Save GitHub token' }).click();
}

test('a new install has no token and no repository', async ({ page }) => {
  await open(page);

  await expect(page.getByText('No repository is watched yet.')).toBeVisible();
  await capture(page, 'settings-empty');
});

test('a rejected token shows why and nothing is saved', async ({ page }) => {
  await open(page, { save_token: rejects('GitHub rejected the token') });

  await enterToken(page);

  await expect(page.getByRole('alert')).toHaveText('GitHub rejected the token');
  await expect(page.getByRole('button', { name: 'Delete GitHub token' })).toHaveCount(0);
  await capture(page, 'settings-token-rejected');
});

test('an accepted token leaves the window and is marked saved', async ({ page }) => {
  await open(page, { save_token: null });

  await enterToken(page);

  await expect(page.getByText('GitHub token saved.')).toBeVisible();
  await expect(page.getByLabel('GitHub token')).toHaveValue('');
  await capture(page, 'settings-token-saved');
});

test('an added repository is listed with the note about the AI provider', async ({ page }) => {
  await open(page, {
    add_repository: watched,
    list_repositories: inTurn(emptySettings.list_repositories, {
      items: [watched],
      total: 1,
      page: 1,
      perPage: 20,
    }),
  });

  await page.getByLabel('Owner').fill('acme');
  await page.getByLabel('Repository', { exact: true }).fill('web');
  await page.getByRole('button', { name: 'Watch repository' }).click();

  await expect(page.getByRole('form', { name: 'acme/web' })).toBeVisible();
  await expect(page.getByText(/Watching acme\/web\./)).toContainText('AI provider');
  await toTop(page.getByRole('heading', { name: 'Watched repositories' }));
  await capture(page, 'settings-repository-added');
});

test('preferences are edited and saved', async ({ page }) => {
  await open(page, {
    save_preferences: {
      provider: 'anthropic',
      model: 'claude-sonnet-5-5',
      tokenBudget: 800000,
      dailyReviewLimit: 5,
    },
  });

  await page.getByLabel('Token budget per review').fill('800000');
  await page.getByLabel('Reviews per repository per day').fill('5');
  await page.getByRole('button', { name: 'Save preferences' }).click();

  await expect(page.getByText('Preferences saved.')).toBeVisible();
  await page.getByText('Preferences saved.').scrollIntoViewIfNeeded();
  await capture(page, 'settings-preferences');
});

test('nothing scrolls sideways at 375 px', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 720 });
  const long = { ...watched, name: 'a'.repeat(100) };
  await open(page, {
    saved_tokens: { aiKey: true, githubToken: true },
    list_repositories: { items: [long], total: 21, page: 1, perPage: 20 },
  });

  await expect(page.getByRole('button', { name: 'Next page' })).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
});

test('the repository list being read shows the placeholder', async ({ page }) => {
  await open(page, { list_repositories: pending });

  await expect(page.getByText('Loading repositories…')).toBeVisible();
  await toTop(page.getByRole('heading', { name: 'Watched repositories' }));
  await capture(page, 'repositories-loading');
});

test('an empty repository list names the next step', async ({ page }) => {
  await open(page);

  await expect(page.getByText('Enter the owner and name above to watch one.')).toBeVisible();
  await toTop(page.getByRole('heading', { name: 'Watched repositories' }));
  await capture(page, 'repositories-empty');
});

test('a repository list that cannot be read shows the reason and Try again', async ({ page }) => {
  await open(page, { list_repositories: rejects('the database failed: busy') });

  const region = page.getByRole('region', { name: 'Watched repositories' });
  await expect(region.getByRole('alert')).toHaveText('the database failed: busy');
  await expect(region.getByRole('button', { name: 'Try again' })).toBeVisible();
  await toTop(page.getByRole('heading', { name: 'Watched repositories' }));
  await capture(page, 'repositories-error');
});

test('settings in light with a watched repository', async ({ page }) => {
  await open(page, {
    saved_tokens: { aiKey: true, githubToken: true },
    list_repositories: { items: [watched], total: 1, page: 1, perPage: 20 },
  });

  const card = page.getByRole('form', { name: 'acme/web' });
  await expect(card).toBeVisible();
  await expect(card.getByText('Asks before posting')).toBeVisible();
  await toTop(page.getByRole('heading', { name: 'Watched repositories' }));
  await capture(page, 'settings-light');
});

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`${scheme} at 900 px`, () => {
    test.use({ colorScheme: scheme, viewport: { width: 900, height: 700 } });

    test(`settings do not scroll sideways and show focus (${scheme})`, async ({ page }) => {
      const long = { ...watched, name: 'a'.repeat(100) };
      await open(page, {
        list_repositories: { items: [long], total: 1, page: 1, perPage: 20 },
      });
      await expect(page.getByRole('form', { name: `acme/${long.name}` })).toBeVisible();

      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(overflow).toBe(0);

      const save = page.getByRole('button', { name: 'Save repository' });
      await save.focus();
      await page.keyboard.press('Shift+Tab');
      await page.keyboard.press('Tab');
      await expect(save).toBeFocused();
      const outline = await save.evaluate((element) => {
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
