import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { notifySetupChanged } from '../onboarding/setupChanged';
import { PreferencesSection } from './PreferencesForm';
import { answer, never, refuse } from './testing';

const save = () => fireEvent.click(screen.getByRole('button', { name: 'Save preferences' }));

test('budget and daily limit are saved with the chosen provider and model', async () => {
  const calls = answer({ save_preferences: (args) => args });
  render(<PreferencesSection />);
  expect(screen.getByText('Loading preferences…')).toBeInTheDocument();

  fireEvent.change(await screen.findByLabelText('Token budget per review'), {
    target: { value: '10' },
  });
  fireEvent.change(screen.getByLabelText('Reviews per repository per day'), {
    target: { value: '3' },
  });
  save();

  expect(await screen.findByText('Preferences saved.')).toBeInTheDocument();
  expect(calls).toContainEqual({
    command: 'save_preferences',
    args: {
      provider: 'anthropic',
      model: 'claude-sonnet-5-5',
      tokenBudget: 10,
      dailyReviewLimit: 3,
    },
  });

  fireEvent.change(screen.getByLabelText('Token budget per review'), { target: { value: '11' } });
  expect(screen.queryByText('Preferences saved.')).not.toBeInTheDocument();
});

test('a limit below one is not sent', async () => {
  const calls = answer();
  render(<PreferencesSection />);

  fireEvent.change(await screen.findByLabelText('Reviews per repository per day'), {
    target: { value: '0' },
  });
  save();

  expect(calls.map((call) => call.command)).toEqual(['preferences']);
});

test('a refused save says why', async () => {
  answer({ save_preferences: refuse('the daily review limit must be at least 1') });
  render(<PreferencesSection />);
  await screen.findByLabelText('Token budget per review');

  save();

  expect(await screen.findByRole('alert')).toHaveTextContent('at least 1');
});

test('a save in progress cannot be sent twice', async () => {
  const calls = answer({ save_preferences: never });
  render(<PreferencesSection />);
  await screen.findByLabelText('Token budget per review');

  save();
  save();

  await waitFor(() =>
    expect(calls.filter((call) => call.command === 'save_preferences')).toHaveLength(1),
  );
});

test('preferences that cannot be read can be tried again', async () => {
  let reads = 0;
  answer({
    preferences: () =>
      reads++ === 0
        ? Promise.reject('the database failed: busy')
        : { provider: 'openai', model: 'm', tokenBudget: 7, dailyReviewLimit: 1 },
  });
  render(<PreferencesSection />);

  fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));

  expect(await screen.findByLabelText('Token budget per review')).toHaveValue(7);
});

test('a budget saved after the provider changed elsewhere keeps the new provider and the unsaved edit', async () => {
  let provider = 'anthropic';
  const calls = answer({
    preferences: () => ({ provider, model: 'm', tokenBudget: 5, dailyReviewLimit: 2 }),
    save_preferences: (args) => args,
  });
  render(<PreferencesSection />);
  fireEvent.change(await screen.findByLabelText('Token budget per review'), {
    target: { value: '9' },
  });

  provider = 'openai';
  notifySetupChanged();
  save();
  await screen.findByText('Preferences saved.');

  expect(calls).toContainEqual({
    command: 'save_preferences',
    args: { provider: 'openai', model: 'm', tokenBudget: 9, dailyReviewLimit: 2 },
  });
  expect(screen.getByLabelText('Token budget per review')).toHaveValue(9);
});
