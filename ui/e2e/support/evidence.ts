import { mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import type { Page } from '@playwright/test';

export type IpcResponses = Record<string, unknown>;

export const rejects = (reason: string) => ({ rejects: reason });

export const inTurn = (...answers: unknown[]) => ({ inTurn: answers });

export async function mockIpc(page: Page, responses: IpcResponses = {}) {
  await page.addInitScript((mocked) => {
    const answer = (command: string): Promise<unknown> => {
      if (!(command in mocked)) {
        return Promise.reject(new Error(`no mocked response for ${command}`));
      }
      let response = mocked[command] as { inTurn?: unknown[]; rejects?: string } | null;
      if (response?.inTurn) {
        const [next, ...later] = response.inTurn;
        if (later.length > 0) response.inTurn = later;
        response = next as typeof response;
      }
      return response?.rejects ? Promise.reject(response.rejects) : Promise.resolve(response);
    };
    Object.assign(window, { __TAURI_INTERNALS__: { invoke: answer } });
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
