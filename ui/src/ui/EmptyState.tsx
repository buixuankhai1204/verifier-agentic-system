import type { ReactNode } from 'react';

export function EmptyState({ message, action }: { message: string; action?: ReactNode }) {
  return (
    <div className="ui-empty">
      <p className="muted">{message}</p>
      {action}
    </div>
  );
}
