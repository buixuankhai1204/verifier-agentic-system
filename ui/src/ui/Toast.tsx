import { Button } from './Button';

export function Toast({
  text,
  tone = 'success',
  dismiss,
}: {
  text: string;
  tone?: 'success' | 'danger';
  dismiss: () => void;
}) {
  return (
    <div className={`ui-toast ui-toast-${tone}`} role={tone === 'danger' ? 'alert' : 'status'}>
      <span>{text}</span>
      <Button variant="secondary" onClick={dismiss} aria-label="Dismiss notification">
        Dismiss
      </Button>
    </div>
  );
}
