import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { App } from './App';
import { answer } from './settings/testing';

test('reviews is the default view and the navigation marks it as current', async () => {
  answer();

  render(<App />);

  const nav = screen.getByRole('navigation', { name: 'Views' });
  expect(within(nav).getByRole('button', { name: 'Reviews' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  expect(within(nav).getByRole('button', { name: 'Settings' })).not.toHaveAttribute('aria-current');
  expect(await screen.findByRole('heading', { level: 2, name: 'Reviews' })).toBeInTheDocument();
  expect(screen.queryByRole('heading', { level: 2, name: 'GitHub' })).not.toBeInTheDocument();
  expect(screen.queryByRole('heading', { level: 2, name: 'Lessons' })).not.toBeInTheDocument();
});

test('settings and lessons open from the navigation and mark the current view', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });

  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));
  expect(await screen.findByText('No repository is watched yet.')).toBeInTheDocument();
  for (const name of ['AI provider', 'GitHub', 'Watched repositories', 'Review preferences']) {
    expect(screen.getByRole('main')).toContainElement(
      screen.getByRole('heading', { level: 2, name }),
    );
  }
  expect(within(nav).getByRole('button', { name: 'Settings' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  expect(screen.queryByRole('heading', { level: 2, name: 'Reviews' })).not.toBeInTheDocument();

  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));
  expect(await screen.findByRole('heading', { level: 2, name: 'Lessons' })).toBeInTheDocument();
  expect(within(nav).getByRole('button', { name: 'Lessons' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  expect(within(nav).getByRole('button', { name: 'Settings' })).not.toHaveAttribute('aria-current');
});

test('a draft typed in settings survives a visit to lessons and back', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });

  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));
  fireEvent.change(await screen.findByLabelText('GitHub token'), {
    target: { value: 'draft-token' },
  });
  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));
  expect(screen.getByLabelText('GitHub token')).not.toBeVisible();
  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));

  expect(screen.getByLabelText('GitHub token')).toHaveValue('draft-token');
});

test('a checklist link opens settings and focuses the field', async () => {
  answer();
  render(<App />);

  fireEvent.click(await screen.findByRole('button', { name: 'Add repository' }));

  expect(screen.getByLabelText('Owner')).toHaveFocus();
  expect(
    within(screen.getByRole('navigation', { name: 'Views' })).getByRole('button', {
      name: 'Settings',
    }),
  ).toHaveAttribute('aria-current', 'page');
});

test('a checklist link focuses the field when settings is already open', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });
  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));

  fireEvent.click(await screen.findByRole('button', { name: 'Add repository' }));

  expect(screen.getByLabelText('Owner')).toHaveFocus();
});

test('a later navigation click does not move focus back to a checklist field', async () => {
  answer();
  render(<App />);
  const nav = screen.getByRole('navigation', { name: 'Views' });
  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Add repository' }));

  fireEvent.click(within(nav).getByRole('button', { name: 'Lessons' }));

  expect(screen.getByLabelText('Owner')).not.toHaveFocus();
  expect(screen.getByRole('main')).toHaveFocus();
});
