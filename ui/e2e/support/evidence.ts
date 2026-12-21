import { mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import type { Page } from '@playwright/test';

export type IpcResponses = Record<string, unknown>;

export async function mockIpc(page: Page, responses: IpcResponses = {}) {
  await page.addInitScript((mocked) => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        invoke: (command: string) =>
          command in mocked
            ? Promise.resolve(mocked[command])
            : Promise.reject(new Error(`no mocked response for ${command}`)),
      },
    });
  }, responses);
}

export async function capture(page: Page, name: string) {
  const directory = resolve(process.env.E2E_EVIDENCE_DIR ?? 'test-results/evidence');
  mkdirSync(directory, { recursive: true });
  await page.screenshot({
    path: join(directory, `${name}.jpg`),
    type: 'jpeg',
    quality: 80,
    animations: 'disabled',
  });
}
