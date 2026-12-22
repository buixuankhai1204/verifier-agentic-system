import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { answer, never, refuse } from './testing';
import { Tokens } from './Tokens';

async function enter(label: string, value: string) {
  const input = await screen.findByLabelText(label);
  fireEvent.change(input, { target: { value } });
  return input;
}

const save = (label: string) =>
  fireEvent.click(screen.getByRole('button', { name: `Save ${label}` }));

test('an accepted token is cleared from the window and marked saved', async () => {
  const calls = answer({ save_token: () => null });
  render(<Tokens />);
  const input = await enter('GitHub token', 'typed');

  save('GitHub token');

  expect(await screen.findByText('GitHub token saved.')).toBeInTheDocument();
  expect(input).toHaveValue('');
  expect(input).toHaveFocus();
  expect(input).toHaveAccessibleDescription(/Saved in the keychain/);
  expect(calls).toContainEqual({
    command: 'save_token',
    args: { kind: 'githubToken', token: 'typed' },
  });
});

test('a rejected token shows the reason and stays unsaved', async () => {
  answer({ save_token: refuse('the AI provider rejected the key') });
  render(<Tokens />);
  const input = await enter('GitHub token', 'wrong');

  save('GitHub token');

  expect(await screen.findByRole('alert')).toHaveTextContent('the AI provider rejected the key');
  expect(input).toHaveAccessibleDescription('Not saved.');
  expect(screen.queryByRole('button', { name: 'Delete GitHub token' })).not.toBeInTheDocument();

  fireEvent.change(input, { target: { value: 'other' } });
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});

test('a token being checked cannot be sent twice', async () => {
  const calls = answer({ save_token: never });
  render(<Tokens />);
  await enter('GitHub token', 'typed');

  save('GitHub token');
  const busy = screen.getByRole('button', { name: 'Checking GitHub token…' });
  fireEvent.click(busy);

  expect(busy).toBeDisabled();
  expect(calls.filter((call) => call.command === 'save_token')).toHaveLength(1);
});

test('a saved token can be deleted', async () => {
  const calls = answer({
    saved_tokens: () => ({ aiKey: false, githubToken: true }),
    delete_token: () => null,
  });
  render(<Tokens />);

  fireEvent.click(await screen.findByRole('button', { name: 'Delete GitHub token' }));

  expect(await screen.findByText('GitHub token deleted.')).toBeInTheDocument();
  expect(screen.getByLabelText('GitHub token')).toHaveAccessibleDescription('Not saved.');
  expect(calls).toContainEqual({ command: 'delete_token', args: { kind: 'githubToken' } });
});

test('a failed delete says why and keeps the token marked saved', async () => {
  answer({
    saved_tokens: () => ({ aiKey: false, githubToken: true }),
    delete_token: refuse('the OS keychain failed: locked'),
  });
  render(<Tokens />);

  fireEvent.click(await screen.findByRole('button', { name: 'Delete GitHub token' }));

  expect(await screen.findByRole('alert')).toHaveTextContent('locked');
  expect(screen.getByRole('button', { name: 'Delete GitHub token' })).toBeEnabled();
});

test('a keychain that cannot be read can be tried again', async () => {
  let reads = 0;
  answer({
    saved_tokens: () =>
      reads++ === 0 ? Promise.reject('locked') : { aiKey: false, githubToken: true },
  });
  render(<Tokens />);
  expect(screen.getByText('Reading the keychain…')).toBeInTheDocument();

  fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));

  await waitFor(() => expect(screen.getByLabelText('GitHub token')).toBeInTheDocument());
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});
