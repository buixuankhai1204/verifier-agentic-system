import { expect, test } from 'vitest';
import { ageOf } from './age';

const now = Date.parse('2026-05-10T12:00:00Z');

test.each([
  ['2026-05-10T11:59:40Z', 'just now'],
  ['2026-05-10T11:55:00Z', '5 minutes ago'],
  ['2026-05-10T09:00:00Z', '3 hours ago'],
  ['2026-05-08T12:00:00Z', '2 days ago'],
  ['2026-05-09T11:00:00Z', 'yesterday'],
  ['not a time', 'at an unknown time'],
])('a review created at %s is %s', (createdAt, expected) => {
  expect(ageOf(createdAt, now)).toBe(expected);
});
