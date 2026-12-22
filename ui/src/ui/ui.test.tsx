import { fireEvent, render, screen } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Button } from './Button';
import { EmptyState } from './EmptyState';
import { ErrorRetry } from './ErrorRetry';
import { Field } from './Field';
import { Skeleton } from './Skeleton';
import { Toast } from './Toast';

test('the skeleton announces what is loading and hides its bars from assistive technology', () => {
  const { container } = render(<Skeleton label="Loading reviews…" lines={2} />);

  expect(screen.getByRole('status')).toHaveTextContent('Loading reviews…');
  expect(container.querySelectorAll('[aria-hidden="true"]')).toHaveLength(2);
});

test('the empty state explains and offers the next action', () => {
  const next = vi.fn();
  render(<EmptyState message="No review yet." action={<Button onClick={next}>Scan now</Button>} />);

  expect(screen.getByText('No review yet.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Scan now' }));
  expect(next).toHaveBeenCalledOnce();
});

test('the error shows its reason as an alert and Retry calls back each time', () => {
  const retry = vi.fn();
  render(<ErrorRetry reason="network down" retry={retry} />);

  expect(screen.getByRole('alert')).toHaveTextContent('network down');
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
  expect(retry).toHaveBeenCalledTimes(2);
});

test('a field is reachable by its label and linked to its hint', () => {
  render(<Field label="Model" hint="Pick a model" />);

  expect(screen.getByLabelText('Model')).toHaveAccessibleDescription('Pick a model');
});

test('a toast is announced and can be dismissed; a failure is an alert', () => {
  const dismiss = vi.fn();
  const { rerender } = render(<Toast text="Saved" dismiss={dismiss} />);
  expect(screen.getByRole('status')).toHaveTextContent('Saved');

  fireEvent.click(screen.getByRole('button', { name: 'Dismiss notification' }));
  expect(dismiss).toHaveBeenCalledOnce();

  rerender(<Toast text="Failed" tone="danger" dismiss={dismiss} />);
  expect(screen.getByRole('alert')).toHaveTextContent('Failed');
});
