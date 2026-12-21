import { fireEvent, render, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { PreferencesSection } from './PreferencesForm';
import { answer, never, refuse } from './testing';

const save = () => fireEvent.click(screen.getByRole('button', { name: 'Save preferences' }));

test('model, budget and daily limit are saved as entered', async () => {
  const calls = answer({ save_preferences: (args) => args });
  render(<PreferencesSection />);
  expect(screen.getByText('Loading preferences…')).toBeInTheDocument();

  fireEvent.change(await screen.findByLabelText('Model'), { target: { value: 'm-2' } });
  fireEvent.change(screen.getByLabelText('Token budget per review'), { target: { value: '10' } });
  fireEvent.change(screen.getByLabelText('Reviews per repository per day'), {
    target: { value: '3' },
  });
  save();

  expect(await screen.findByText('Preferences saved.')).toBeInTheDocument();
  expect(calls).toContainEqual({
    command: 'save_preferences',
    args: { model: 'm-2', tokenBudget: 10, dailyReviewLimit: 3 },
  });

  fireEvent.change(screen.getByLabelText('Model'), { target: { value: 'm-3' } });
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
  answer({ save_preferences: refuse('the model must be a model name without spaces') });
  render(<PreferencesSection />);
  await screen.findByLabelText('Model');

  save();

  expect(await screen.findByRole('alert')).toHaveTextContent('without spaces');
});

test('a save in progress cannot be sent twice', async () => {
  const calls = answer({ save_preferences: never });
  render(<PreferencesSection />);
  await screen.findByLabelText('Model');

  save();
  save();

  expect(calls.filter((call) => call.command === 'save_preferences')).toHaveLength(1);
});

test('preferences that cannot be read can be tried again', async () => {
  let reads = 0;
  answer({
    preferences: () =>
      reads++ === 0
        ? Promise.reject('the database failed: busy')
        : { model: 'm', tokenBudget: 1, dailyReviewLimit: 1 },
  });
  render(<PreferencesSection />);

  fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));

  expect(await screen.findByLabelText('Model')).toHaveValue('m');
});
