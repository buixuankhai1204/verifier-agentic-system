import { expect, test } from '@playwright/test';
import { capture, mockIpc } from './support/evidence';

test('the empty window renders under the shell policy without remote requests', async ({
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
  await mockIpc(page);

  const response = await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Jarvis' })).toBeVisible();

  expect(response?.headers()['content-security-policy']).toContain("default-src 'none'");
  expect(remote).toEqual([]);
  expect(violations).toEqual([]);
  await capture(page, 'app-empty-window');
});
