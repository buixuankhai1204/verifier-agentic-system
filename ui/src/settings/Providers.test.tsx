import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { Providers } from './Providers';
import { answer, never, providers, refuse } from './testing';

const withKey = (id: string) =>
  providers.map((provider) => ({ ...provider, keySaved: provider.id === id }));

const testAndSave = () => fireEvent.click(screen.getByRole('button', { name: 'Test and save' }));

async function pick(name: string) {
  fireEvent.click(await screen.findByRole('radio', { name: new RegExp(name) }));
}

function enterKey(name: string, value: string) {
  fireEvent.change(screen.getByLabelText(`${name} key`), { target: { value } });
}

test('the three providers are listed with key state and the saved model', async () => {
  answer({ ai_providers: () => withKey('anthropic') });
  render(<Providers />);
  expect(screen.getByText('Reading providers…')).toBeInTheDocument();

  expect(await screen.findByRole('radio', { name: /Anthropic.*Key saved/ })).toBeChecked();
  expect(screen.getByRole('radio', { name: /OpenAI.*No key/ })).not.toBeChecked();
  expect(screen.getByRole('radio', { name: /Gemini.*No key/ })).not.toBeChecked();
  expect(screen.getByLabelText('Model')).toHaveValue('claude-sonnet-5-5');
});

test('switching provider pre-fills that provider default model and clears the typed key', async () => {
  answer();
  render(<Providers />);
  await pick('Anthropic');
  fireEvent.change(screen.getByLabelText('Model'), { target: { value: 'custom' } });
  enterKey('Anthropic', 'typed');

  await pick('OpenAI');

  expect(screen.getByLabelText('Model')).toHaveValue('gpt-5');
  expect(screen.getByLabelText('OpenAI key')).toHaveValue('');
  expect(screen.getByLabelText('OpenAI key')).toHaveAccessibleDescription('Not saved.');
});

test('the key is checked and stored for the chosen provider before the preferences are saved', async () => {
  const calls = answer({ save_token: () => null, save_preferences: (args) => args });
  render(<Providers />);
  await pick('OpenAI');
  enterKey('OpenAI', 'typed');

  testAndSave();

  expect(await screen.findByText('OpenAI is the active provider.')).toBeInTheDocument();
  expect(calls.map((call) => call.command).slice(-3)).toEqual([
    'save_token',
    'preferences',
    'save_preferences',
  ]);
  expect(calls).toContainEqual({
    command: 'save_token',
    args: { kind: 'aiKey', token: 'typed', provider: 'openai' },
  });
  expect(calls).toContainEqual({
    command: 'save_preferences',
    args: {
      provider: 'openai',
      model: 'gpt-5',
      tokenBudget: 1500000,
      dailyReviewLimit: 20,
      scanIntervalMinutes: 5,
      autoScan: true,
      smartRouting: false,
      modelLow: '',
      modelHigh: '',
    },
  });
  expect(screen.getByLabelText('OpenAI key')).toHaveValue('');
  expect(screen.getByRole('radio', { name: /OpenAI.*Key saved/ })).toBeInTheDocument();
});

test.each([
  ['rejected', 'the AI provider rejected the key'],
  ['unreachable', 'could not reach the AI provider'],
  ['store failed', 'the OS keychain failed: locked'],
])('a %s key shows the reason and saves no preferences', async (_case, reason) => {
  const calls = answer({ save_token: refuse(reason) });
  render(<Providers />);
  await pick('OpenAI');
  enterKey('OpenAI', 'typed-secret');

  testAndSave();

  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent(reason);
  expect(alert).not.toHaveTextContent('typed-secret');
  expect(calls.some((call) => call.command === 'save_preferences')).toBe(false);
  expect(screen.getByRole('radio', { name: /OpenAI.*No key/ })).toBeInTheDocument();
});

test('a saved key can be kept while only the model changes', async () => {
  const calls = answer({
    ai_providers: () => withKey('anthropic'),
    save_preferences: (args) => args,
  });
  render(<Providers />);
  fireEvent.change(await screen.findByLabelText('Model'), { target: { value: 'claude-x' } });

  testAndSave();

  await screen.findByText('Anthropic is the active provider.');
  expect(calls.some((call) => call.command === 'save_token')).toBe(false);
});

test('a provider without a saved key needs one', async () => {
  const calls = answer();
  render(<Providers />);
  await screen.findByLabelText('Anthropic key');

  testAndSave();

  expect(calls.map((call) => call.command)).not.toContain('save_preferences');
});

test('a key being checked cannot be sent twice', async () => {
  const calls = answer({ save_token: never });
  render(<Providers />);
  await pick('OpenAI');
  enterKey('OpenAI', 'typed');

  testAndSave();
  fireEvent.click(screen.getByRole('button', { name: 'Checking…' }));

  expect(calls.filter((call) => call.command === 'save_token')).toHaveLength(1);
});

test('refused preferences after an accepted key say why and keep the key marked saved', async () => {
  answer({ save_token: () => null, save_preferences: refuse('the model must not contain spaces') });
  render(<Providers />);
  await pick('OpenAI');
  enterKey('OpenAI', 'typed');

  testAndSave();

  expect(await screen.findByRole('alert')).toHaveTextContent('must not contain spaces');
  expect(screen.getByRole('radio', { name: /OpenAI.*Key saved/ })).toBeInTheDocument();
});

test('a saved key is deleted for that provider only', async () => {
  const calls = answer({ ai_providers: () => withKey('anthropic'), delete_token: () => null });
  render(<Providers />);

  fireEvent.click(await screen.findByRole('button', { name: 'Delete Anthropic key' }));

  expect(await screen.findByText('Anthropic key deleted.')).toBeInTheDocument();
  expect(calls).toContainEqual({
    command: 'delete_token',
    args: { kind: 'aiKey', provider: 'anthropic' },
  });
  expect(screen.getByRole('radio', { name: /Anthropic.*No key/ })).toBeInTheDocument();
});

test('providers that cannot be read can be tried again', async () => {
  let reads = 0;
  answer({
    ai_providers: () => (reads++ === 0 ? Promise.reject('the keychain failed: locked') : providers),
  });
  render(<Providers />);

  expect(await screen.findByRole('alert')).toHaveTextContent('locked');
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

  await waitFor(() => expect(screen.getByLabelText('Model')).toBeInTheDocument());
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});
