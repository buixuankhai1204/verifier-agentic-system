export const emptySettings = {
  saved_tokens: { aiKey: false, githubToken: false },
  preferences: { model: 'claude-sonnet-5-5', tokenBudget: 1500000, dailyReviewLimit: 20 },
  list_repositories: { items: [], total: 0, page: 1, perPage: 20 },
  scan_status: {
    scanning: false,
    lastFinishedAt: null,
    repositories: { items: [], total: 0, page: 1, perPage: 20 },
  },
  list_reviews: { items: [], total: 0, page: 1, perPage: 20 },
};
