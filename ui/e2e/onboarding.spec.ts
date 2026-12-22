import { expect, test, type Page } from '@playwright/test';
import {
  afterCalls,
  capture,
  mockIpc,
  pending,
  rejects,
  type IpcResponses,
} from './support/evidence';
import { emptySettings, providers } from './support/settings';

const watched = {
  id: '01920000-0000-7000-8000-000000000001',
  owner: 'acme',
  name: 'web',
  branchPattern: 'task/*',
  autoPost: false,
};

const withKey = providers.map((provider) =>
  provider.id === 'anthropic' ? { ...provider, keySaved: true } : provider,
);

const preferences = (provider: string, model: string) => ({
  provider,
  model,
  tokenBudget: 1500000,
  dailyReviewLimit: 20,
});

async function openProviders(page: Page, responses: IpcResponses = {}) {
  await mockIpc(page, { ...emptySettings, ...responses });
  await page.goto('/');
  await page
    .getByRole('navigation', { name: 'Views' })
    .getByRole('button', { name: 'Settings' })
    .click();
  await expect(page.getByLabel('Model')).toBeVisible();
}

const chooseOpenAi = async (page: Page) => {
  await page.getByRole('radio', { name: /OpenAI/ }).check();
  await page.getByLabel('OpenAI key').fill('typed-key');
  await page.getByRole('button', { name: 'Test and save' }).click();
};

test('with nothing saved the checklist shows three open steps', async ({ page }) => {
  await mockIpc(page, emptySettings);
  await page.goto('/');

  const checklist = page.getByRole('region', { name: 'Finish setting up' });
  await expect(checklist.getByText('Open')).toHaveCount(3);
  await capture(page, 'onboarding-empty');
});

test('each step closes when its work is done and the checklist ends the setup', async ({
  page,
}) => {
  await mockIpc(page, {
    ...emptySettings,
    saved_tokens: afterCalls(
      'save_token',
      { aiKey: false, githubToken: false },
      { aiKey: false, githubToken: true },
      { aiKey: true, githubToken: true },
    ),
    list_repositories: afterCalls('add_repository', emptySettings.list_repositories, {
      items: [watched],
      total: 1,
      page: 1,
      perPage: 20,
    }),
    save_token: null,
    save_preferences: preferences('anthropic', 'claude-sonnet-5-5'),
    add_repository: watched,
  });
  await page.goto('/');
  const checklist = page.getByRole('region', { name: /setting up|Setup complete/ });
  await expect(checklist.getByText('Open')).toHaveCount(3);

  await checklist.getByRole('button', { name: 'Add token' }).click();
  await expect(page.getByLabel('GitHub token')).toBeFocused();
  await page.getByLabel('GitHub token').fill('typed-token');
  await page.getByRole('button', { name: 'Save GitHub token' }).click();
  await expect(checklist.getByText('Done')).toHaveCount(1);
  await expect(checklist.getByText('Open')).toHaveCount(2);
  await page.evaluate(() => window.scrollTo(0, 0));
  await capture(page, 'onboarding-partial');

  await page.getByLabel('Owner').fill('acme');
  await page.getByLabel('Repository', { exact: true }).fill('web');
  await page.getByRole('button', { name: 'Watch repository' }).click();
  await expect(checklist.getByText('Open')).toHaveCount(1);

  await page.getByRole('radio', { name: /Anthropic/ }).check();
  await page.getByLabel('Anthropic key').fill('typed-key');
  await page.getByRole('button', { name: 'Test and save' }).click();
  await expect(page.getByRole('heading', { name: 'Setup complete' })).toBeVisible();
  await expect(
    page.getByRole('button', { name: /^(Set up provider|Add token|Add repository)$/ }),
  ).toHaveCount(0);
  await page.evaluate(() => window.scrollTo(0, 0));
  await capture(page, 'onboarding-complete');
});

test('choosing OpenAI pre-fills its default model', async ({ page }) => {
  await openProviders(page);

  await page.getByRole('radio', { name: /OpenAI/ }).check();

  await expect(page.getByLabel('Model')).toHaveValue('gpt-5');
  await capture(page, 'providers-openai-selected');
});

test('an accepted key is saved and the provider becomes active', async ({ page }) => {
  await openProviders(page, {
    save_token: null,
    save_preferences: preferences('openai', 'gpt-5'),
  });

  await chooseOpenAi(page);

  await expect(page.getByText('OpenAI is the active provider.')).toBeVisible();
  await expect(page.getByLabel('OpenAI key')).toHaveValue('');
  await expect(page.getByRole('radio', { name: /OpenAI.*Key saved/ })).toBeVisible();
  await capture(page, 'providers-key-saved');
});

test('a rejected key shows the reason and does not echo the key', async ({ page }) => {
  await openProviders(page, { save_token: rejects('OpenAI rejected the key') });

  await chooseOpenAi(page);

  await expect(page.getByRole('alert')).toHaveText('OpenAI rejected the key');
  await expect(page.getByRole('alert')).not.toContainText('typed-key');
  await capture(page, 'providers-key-rejected');
});

test('an unreachable provider says the key could not be checked', async ({ page }) => {
  await openProviders(page, { save_token: rejects('could not reach OpenAI, nothing was saved') });

  await chooseOpenAi(page);

  await expect(page.getByRole('alert')).toContainText('could not reach OpenAI');
  await capture(page, 'providers-unreachable');
});

test('a keychain that refuses the write says nothing was saved', async ({ page }) => {
  await openProviders(page, {
    save_token: rejects('the OS keychain failed: locked, nothing was saved'),
  });

  await chooseOpenAi(page);

  await expect(page.getByRole('alert')).toContainText('keychain failed');
  await expect(page.getByRole('radio', { name: /OpenAI.*No key/ })).toBeVisible();
  await capture(page, 'providers-store-failed');
});

test('refused preferences show the reason', async ({ page }) => {
  await openProviders(page, {
    ai_providers: withKey,
    save_preferences: rejects('the daily review limit must be at least 1'),
  });

  await page.getByLabel('Reviews per repository per day').fill('1');
  await page.getByRole('button', { name: 'Save preferences' }).click();

  await expect(page.getByRole('alert')).toHaveText('the daily review limit must be at least 1');
  await capture(page, 'preferences-invalid');
});

test('providers show a skeleton while they load', async ({ page }) => {
  await mockIpc(page, { ...emptySettings, ai_providers: pending });
  await page.goto('/');
  await page
    .getByRole('navigation', { name: 'Views' })
    .getByRole('button', { name: 'Settings' })
    .click();

  await expect(page.getByText('Reading providers…')).toBeAttached();
  await capture(page, 'providers-loading');
});

test('providers that cannot be read show an error with Try again', async ({ page }) => {
  await mockIpc(page, { ...emptySettings, ai_providers: rejects('the keychain failed: locked') });
  await page.goto('/');
  await page
    .getByRole('navigation', { name: 'Views' })
    .getByRole('button', { name: 'Settings' })
    .click();

  await expect(page.getByRole('button', { name: 'Try again' }).first()).toBeVisible();
  await expect(page.getByText('the keychain failed: locked')).toBeVisible();
  await capture(page, 'providers-error');
});
