import { Button } from './Button';

export function ErrorRetry({ reason, retry }: { reason: string; retry: () => void }) {
  return (
    <div className="ui-error">
      <p role="alert" className="note danger">
        {reason}
      </p>
      <Button onClick={retry}>Try again</Button>
    </div>
  );
}
