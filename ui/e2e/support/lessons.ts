import { emptySettings } from './settings';

export const watchedRepository = {
  ...emptySettings.list_repositories,
  total: 1,
  items: [
    {
      id: '01920000-0000-7000-8000-000000000001',
      owner: 'acme',
      name: 'web',
      branchPattern: 'task/*',
      autoPost: false,
    },
  ],
};

export const lesson = (status: 'proposed' | 'accepted' | 'retired') => ({
  id: '01920000-0000-7000-8000-000000000002',
  repositoryId: watchedRepository.items[0]!.id,
  status,
  text: 'Return early when a list is empty instead of nesting the loop.',
  path: 'core/**',
  evidence: [
    {
      source: 'reviewComment',
      reference: 'pull request 12, comment 3',
      author: 'maintainer',
      excerpt: 'We return early here, please keep the happy path flat.',
    },
  ],
  createdAt: '2026-12-01T09:00:00Z',
  origin: 'feedback',
  record: { raised: 0, changed: 0, unchanged: 0, removed: 0 },
  notHelping: false,
});

export const commentResults = (changed = 0, unchanged = 0, removed = 0) => ({
  changed,
  unchanged,
  removed,
});

export const lessonPage = (...items: unknown[]) => ({
  items,
  total: items.length,
  page: 1,
  perPage: 20,
});
