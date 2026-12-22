import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach } from 'vitest';

type Handler = (args: Record<string, unknown>) => unknown;

export interface Call {
  command: string;
  args: Record<string, unknown>;
}

export const repository = (name: string) => ({
  id: name,
  owner: 'acme',
  name,
  branchPattern: 'task/*',
  autoPost: false,
});

export const providers = [
  {
    id: 'anthropic',
    name: 'Anthropic',
    defaultModel: 'claude-sonnet-5-5',
    suggestedModels: ['claude-sonnet-5-5'],
    keySaved: false,
  },
  {
    id: 'openai',
    name: 'OpenAI',
    defaultModel: 'gpt-5',
    suggestedModels: ['gpt-5', 'gpt-5-mini'],
    keySaved: false,
  },
  {
    id: 'gemini',
    name: 'Gemini',
    defaultModel: 'gemini-2.5-pro',
    suggestedModels: ['gemini-2.5-pro'],
    keySaved: false,
  },
];

export const defaults: Record<string, Handler> = {
  saved_tokens: () => ({ aiKey: false, githubToken: false }),
  ai_providers: () => providers,
  preferences: () => ({
    provider: 'anthropic',
    model: 'claude-sonnet-5-5',
    tokenBudget: 1500000,
    dailyReviewLimit: 20,
    scanIntervalMinutes: 5,
    autoScan: true,
    smartRouting: false,
    modelLow: '',
    modelHigh: '',
  }),
  list_repositories: () => ({ items: [], total: 0, page: 1, perPage: 20 }),
  scan_status: () => ({
    scanning: false,
    lastFinishedAt: null,
    repositories: { items: [], total: 0, page: 1, perPage: 20 },
  }),
  list_reviews: () => ({ items: [], total: 0, page: 1, perPage: 20 }),
  list_review_steps: () => ({ items: [], total: 0, page: 1, perPage: 20, truncated: false }),
};

export function answer(handlers: Record<string, Handler> = {}) {
  const calls: Call[] = [];
  mockIPC((command, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    calls.push({ command, args });
    const handler = { ...defaults, ...handlers }[command];
    return handler ? handler(args) : Promise.reject(`no answer for ${command}`);
  });
  return calls;
}

export const refuse = (reason: string) => () => Promise.reject(reason);

export const never = () => new Promise(() => {});

afterEach(clearMocks);
