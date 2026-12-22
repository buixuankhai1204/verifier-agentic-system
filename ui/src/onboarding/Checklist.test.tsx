import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { answer, repository } from '../settings/testing';
import { Checklist } from './Checklist';
import { notifySetupChanged } from './setupChanged';

const steps = () => within(screen.getByRole('list')).getAllByRole('listitem');

test('with nothing saved the three steps are open and each links to its field', async () => {
  answer();
  const open = vi.fn();
  render(<Checklist open={open} />);

  await screen.findByRole('heading', { name: 'Finish setting up' });
  expect(steps().map((step) => step.textContent)).toEqual([
    expect.stringContaining('Open'),
    expect.stringContaining('Open'),
    expect.stringContaining('Open'),
  ]);
  const links = screen.getAllByRole('button', {
    name: /^(Set up provider|Add token|Add repository)$/,
  });
  expect(links).toHaveLength(3);
  fireEvent.click(links[1] as HTMLElement);
  expect(open).toHaveBeenCalledWith('github-token');
});

test('a step closes when its work is done and the checklist ends when all are', async () => {
  let tokens = { aiKey: false, githubToken: false };
  let repositories = { items: [] as unknown[], total: 0, page: 1, perPage: 20 };
  answer({ saved_tokens: () => tokens, list_repositories: () => repositories });
  render(<Checklist open={vi.fn()} />);
  await screen.findByRole('heading', { name: 'Finish setting up' });

  tokens = { aiKey: true, githubToken: false };
  act(() => notifySetupChanged());
  await screen.findAllByText('Done');
  expect(
    screen.getAllByRole('button', { name: /^(Set up provider|Add token|Add repository)$/ }),
  ).toHaveLength(2);

  tokens = { aiKey: true, githubToken: true };
  repositories = { items: [repository('web')], total: 1, page: 1, perPage: 20 };
  act(() => notifySetupChanged());
  expect(await screen.findByRole('heading', { name: 'Setup complete' })).toBeInTheDocument();
  expect(
    screen.queryByRole('button', { name: /^(Set up provider|Add token|Add repository)$/ }),
  ).not.toBeInTheDocument();
});

test('the key step follows the active provider, not Anthropic', async () => {
  answer({
    saved_tokens: () => ({
      aiKey: true,
      aiKeys: { anthropic: true, openai: false, gemini: false },
      githubToken: true,
    }),
    preferences: () => ({
      provider: 'openai',
      model: 'gpt-5',
      tokenBudget: 1,
      dailyReviewLimit: 1,
    }),
    list_repositories: () => ({ items: [repository('web')], total: 1, page: 1, perPage: 20 }),
  });
  render(<Checklist open={vi.fn()} />);

  expect(await screen.findByRole('heading', { name: 'Finish setting up' })).toBeInTheDocument();
  expect(
    screen.getAllByRole('button', { name: /^(Set up provider|Add token|Add repository)$/ }),
  ).toHaveLength(1);
});

test('a setup that is already complete shows nothing', async () => {
  answer({
    saved_tokens: () => ({ aiKey: true, githubToken: true }),
    list_repositories: () => ({ items: [repository('web')], total: 1, page: 1, perPage: 20 }),
  });
  render(<Checklist open={vi.fn()} />);

  await vi.waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument());
  expect(screen.queryByRole('heading')).not.toBeInTheDocument();
});

test('a setup that cannot be read can be tried again', async () => {
  let reads = 0;
  answer({
    saved_tokens: () =>
      reads++ === 0 ? Promise.reject('locked') : { aiKey: false, githubToken: false },
  });
  render(<Checklist open={vi.fn()} />);
  expect(screen.getByRole('status')).toBeInTheDocument();

  fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));

  expect(await screen.findByRole('heading', { name: 'Finish setting up' })).toBeInTheDocument();
});
