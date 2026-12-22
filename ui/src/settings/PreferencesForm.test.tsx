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
      scanIntervalMinutes: 5,
      autoScan: true,
      smartRouting: false,
      modelLow: '',
      modelHigh: '',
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

  expect(calls.map((call) => call.command)).toEqual(['preferences', 'ai_providers']);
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
    args: {
      provider: 'openai',
      model: 'm',
      tokenBudget: 9,
      dailyReviewLimit: 2,
      scanIntervalMinutes: 5,
      autoScan: true,
      smartRouting: false,
      modelLow: '',
      modelHigh: '',
    },
  });
  expect(screen.getByLabelText('Token budget per review')).toHaveValue(9);
});

test('the interval and the switch are saved and the routing fields go back unchanged', async () => {
  const calls = answer({
    preferences: () => ({
      provider: 'anthropic',
      model: 'm',
      tokenBudget: 5,
      dailyReviewLimit: 2,
      scanIntervalMinutes: 5,
      autoScan: true,
      smartRouting: true,
      modelLow: 'small',
      modelHigh: 'large',
    }),
    save_preferences: (args) => args,
  });
  render(<PreferencesSection />);
  fireEvent.change(await screen.findByLabelText('Minutes between scans'), {
    target: { value: '30' },
  });
  fireEvent.click(screen.getByLabelText('Scan for new pull requests automatically'));
  save();
  await screen.findByText('Preferences saved.');

  expect(calls).toContainEqual({
    command: 'save_preferences',
    args: {
      provider: 'anthropic',
      model: 'm',
      tokenBudget: 5,
      dailyReviewLimit: 2,
      scanIntervalMinutes: 30,
      autoScan: false,
      smartRouting: true,
      modelLow: 'small',
      modelHigh: 'large',
    },
  });
});

test('an interval refused by the core shows its reason and keeps the typed value', async () => {
  answer({ save_preferences: refuse('the scan interval must be between 1 and 1440 minutes') });
  render(<PreferencesSection />);
  fireEvent.change(await screen.findByLabelText('Minutes between scans'), {
    target: { value: '30' },
  });

  save();

  expect(await screen.findByRole('alert')).toHaveTextContent('between 1 and 1440');
  expect(screen.getByLabelText('Minutes between scans')).toHaveValue(30);
});

test('an interval outside one to 1440 is not sent', async () => {
  const calls = answer();
  render(<PreferencesSection />);
  fireEvent.change(await screen.findByLabelText('Minutes between scans'), {
    target: { value: '1441' },
  });
  save();

  expect(calls.map((call) => call.command)).toEqual(['preferences', 'ai_providers']);
});

const routingOn = {
  preferences: () => ({
    provider: 'openai',
    model: 'gpt-5',
    tokenBudget: 1500000,
    dailyReviewLimit: 20,
    scanIntervalMinutes: 30,
    autoScan: false,
    smartRouting: false,
    modelLow: '',
    modelHigh: '',
  }),
};

test('routing with both models is saved together with the scan fields unchanged', async () => {
  const calls = answer({ ...routingOn, save_preferences: (args) => args });
  render(<PreferencesSection />);

  fireEvent.click(await screen.findByLabelText('Route by pull request size'));
  fireEvent.change(screen.getByLabelText('Small pull requests use'), {
    target: { value: ' gpt-5-mini ' },
  });
  fireEvent.change(screen.getByLabelText('Large pull requests use'), {
    target: { value: 'gpt-5' },
  });
  save();

  expect(await screen.findByText('Preferences saved.')).toBeInTheDocument();
  expect(calls.find((call) => call.command === 'save_preferences')?.args).toMatchObject({
    scanIntervalMinutes: 30,
    autoScan: false,
    smartRouting: true,
    modelLow: 'gpt-5-mini',
    modelHigh: 'gpt-5',
  });
});

test('the models offer the active provider suggestions only', async () => {
  answer(routingOn);
  const { container } = render(<PreferencesSection />);
  await screen.findByLabelText('Small pull requests use');

  const options = [...container.querySelectorAll('datalist option')].map((option) =>
    option.getAttribute('value'),
  );
  expect(options).toEqual(['gpt-5', 'gpt-5-mini']);
});

test('routing on with a blank model says why and sends nothing', async () => {
  const calls = answer(routingOn);
  render(<PreferencesSection />);

  fireEvent.click(await screen.findByLabelText('Route by pull request size'));
  fireEvent.change(screen.getByLabelText('Large pull requests use'), {
    target: { value: 'gpt-5' },
  });
  save();

  const low = screen.getByLabelText('Small pull requests use');
  expect(low).toHaveAttribute('aria-invalid', 'true');
  expect(low).toHaveFocus();
  expect(screen.getByText('Name a model, or switch routing off.')).toBeInTheDocument();
  expect(calls.some((call) => call.command === 'save_preferences')).toBe(false);
});

test('routing off saves blank models', async () => {
  const calls = answer({ ...routingOn, save_preferences: (args) => args });
  render(<PreferencesSection />);
  await screen.findByLabelText('Token budget per review');

  save();

  expect(await screen.findByText('Preferences saved.')).toBeInTheDocument();
  expect(calls.find((call) => call.command === 'save_preferences')?.args).toMatchObject({
    smartRouting: false,
    modelLow: '',
    modelHigh: '',
  });
});

test('a model the core refuses shows its reason and keeps the form', async () => {
  answer({ save_preferences: refuse('the model name must be at most 100 characters') });
  render(<PreferencesSection />);

  fireEvent.click(await screen.findByLabelText('Route by pull request size'));
  fireEvent.change(screen.getByLabelText('Small pull requests use'), {
    target: { value: 'a' },
  });
  fireEvent.change(screen.getByLabelText('Large pull requests use'), {
    target: { value: 'b' },
  });
  save();

  expect(await screen.findByRole('alert')).toHaveTextContent('at most 100 characters');
  expect(screen.getByLabelText('Small pull requests use')).toHaveValue('a');
});

test('suggestions that cannot be read leave the form usable', async () => {
  answer({ ai_providers: refuse('offline') });
  render(<PreferencesSection />);

  expect(await screen.findByLabelText('Small pull requests use')).toBeInTheDocument();
});
