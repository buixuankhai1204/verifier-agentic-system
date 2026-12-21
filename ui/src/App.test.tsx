import { render, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { App } from './App';
import { answer } from './settings/testing';

test('the window shows the reviews and settings sections in its main region', async () => {
  answer();

  render(<App />);

  expect(await screen.findByText('No repository is watched yet.')).toBeInTheDocument();
  const main = screen.getByRole('main');
  for (const name of ['Reviews', 'Tokens', 'Watched repositories', 'Review preferences']) {
    expect(main).toContainElement(screen.getByRole('heading', { level: 2, name }));
  }
});
