import { expect, test } from '@playwright/test';
import { capture, mockIpc } from './support/evidence';
import { emptySettings } from './support/settings';

test('the window renders under the shell policy without remote requests', async ({
  page,
  baseURL,
}) => {
  const remote: string[] = [];
  const violations: string[] = [];
  page.on('request', (request) => {
    if (!request.url().startsWith(`${baseURL}/`)) remote.push(request.url());
  });
  page.on('console', (message) => {
    if (message.type() === 'error') violations.push(message.text());
  });
  page.on('pageerror', (error) => violations.push(error.message));
  await mockIpc(page, emptySettings);

  const response = await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Jarvis' })).toBeVisible();
  await expect(page.getByText('No repository is watched yet.')).toBeVisible();

  expect(response?.headers()['content-security-policy']).toContain("default-src 'none'");
  expect(remote).toEqual([]);
  expect(violations).toEqual([]);
  await capture(page, 'app-empty-window');
});
