import type { Finding, ListedReview, ReviewStep } from './api';

export const review = (changed: Partial<ListedReview> = {}): ListedReview => ({
  id: 'r1',
  number: 7,
  title: 'Cache the session',
  headSha: '0123456789abcdef0123456789abcdef01234567',
  createdAt: '2026-05-01T10:00:00+00:00',
  repository: 'acme/web',
  status: 'draft',
  reason: null,
  summary: 'One problem in session handling.',
  filesRead: ['src/session.rs'],
  filesSkipped: ['Cargo.lock: generated'],
  relatedSkipped: ['callers of expire: too many'],
  checksApplied: ['src/**/*.rs'],
  notes: ['a fallback model answered part of this review'],
  ...changed,
});

export const finding = (changed: Partial<Finding> = {}): Finding => ({
  id: 'a',
  severity: 'blocker',
  rejectionReason: null,
  path: 'src/session.rs',
  line: 42,
  side: 'right',
  scenario: 'A stolen cookie works forever.',
  body: 'The session is never expired.',
  trail: [],
  lesson: null,
  ...changed,
});

export const page = <T>(items: T[], total = items.length) => ({
  items,
  total,
  page: 1,
  perPage: 20,
});

export const step = (changed: Partial<ReviewStep> = {}): ReviewStep => ({
  id: 's1',
  position: 1,
  tool: 'read_file',
  target: 'src/first-step.rs',
  outcome: 'ok',
  ...changed,
});

export const stepPage = (items: ReviewStep[], total = items.length, truncated = false, at = 1) => ({
  ...page(items, total),
  page: at,
  truncated,
});
