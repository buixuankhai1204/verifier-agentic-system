import { readFileSync } from 'node:fs';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

interface TauriConfig {
  app: { security: { csp: string } };
}

const tauriConfig = JSON.parse(
  readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'),
) as TauriConfig;

export default defineConfig({
  plugins: [react()],
  preview: {
    headers: { 'Content-Security-Policy': tauriConfig.app.security.csp },
  },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.{ts,tsx}'],
    setupFiles: ['src/test-setup.ts'],
  },
});
