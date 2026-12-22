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

export const emptySettings = {
  ai_providers: providers,
  saved_tokens: { aiKey: false, githubToken: false },
  preferences: {
    provider: 'anthropic',
    model: 'claude-sonnet-5-5',
    tokenBudget: 1500000,
    dailyReviewLimit: 20,
    scanIntervalMinutes: 5,
    autoScan: true,
    smartRouting: false,
    modelLow: '',
    modelHigh: '',
  },
  list_repositories: { items: [], total: 0, page: 1, perPage: 20 },
  scan_status: {
    scanning: false,
    lastFinishedAt: null,
    repositories: { items: [], total: 0, page: 1, perPage: 20 },
  },
  list_reviews: { items: [], total: 0, page: 1, perPage: 20 },
};
