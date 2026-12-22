import type { ReactNode } from 'react';

export function Chip({
  tone = 'neutral',
  children,
}: {
  tone?: 'neutral' | 'success' | 'danger';
  children: ReactNode;
}) {
  return <span className={`ui-chip ui-chip-${tone}`}>{children}</span>;
}
