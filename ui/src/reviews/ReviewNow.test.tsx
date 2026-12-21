import { fireEvent, render, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { answer, never, refuse } from '../settings/testing';
import type { ReviewStatus } from './api';
import { Reviews } from './Reviews';
import { page, review } from './testing';

const failedReview = review({ status: 'failed', reason: 'the AI provider rejected the key' });

const button = () => screen.findByRole('button', { name: 'Review now' });

test.each<ReviewStatus>(['queued', 'running', 'draft', 'posting', 'posted', 'stale'])(
  'a %s review is not offered Review now',
  async (status) => {
    answer({ list_reviews: () => page([review({ status })]) });

    render(<Reviews />);

    await screen.findByRole('article');
    expect(screen.queryByRole('button', { name: 'Review now' })).not.toBeInTheDocument();
  },
);

test('Review now queues a failed review again and keeps focus on it', async () => {
  let queued = false;
  const again = review({ status: 'queued' });
  const calls = answer({
    list_reviews: () => page([queued ? again : failedReview]),
    review_now: () => {
      queued = true;
      return again;
    },
  });
  render(<Reviews />);

  const offered = await button();
  offered.focus();
  fireEvent.click(offered);

  expect(await screen.findByText('Queued for review.')).toBeInTheDocument();
  expect(screen.getByRole('article')).toHaveTextContent('Waiting to be reviewed');
  expect(screen.queryByRole('button', { name: 'Review now' })).not.toBeInTheDocument();
  expect(screen.getByRole('heading', { level: 3 })).toHaveFocus();
  expect(calls.filter((call) => call.command === 'review_now').map((call) => call.args)).toEqual([
    { reviewId: 'r1' },
  ]);
  expect(calls.filter((call) => call.command === 'list_reviews')).toHaveLength(2);
});

test('pressing Review now twice asks once', async () => {
  const calls = answer({ list_reviews: () => page([failedReview]), review_now: never });
  render(<Reviews />);

  const offered = await button();
  fireEvent.click(offered);
  fireEvent.click(offered);

  expect(offered).toHaveTextContent('Queueing…');
  expect(offered).toHaveAttribute('aria-disabled', 'true');
  expect(calls.filter((call) => call.command === 'review_now')).toHaveLength(1);
});

test('a refused Review now says why, reloads the list and can be pressed again', async () => {
  const calls = answer({
    list_reviews: () => page([failedReview]),
    review_now: refuse('the database is locked'),
  });
  render(<Reviews />);

  fireEvent.click(await button());

  expect(await screen.findByRole('alert')).toHaveTextContent('Not queued: the database is locked');
  expect(await button()).toHaveAttribute('aria-disabled', 'false');
  expect(calls.filter((call) => call.command === 'list_reviews')).toHaveLength(2);
});
