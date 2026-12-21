export type Outcome = { failed: boolean; text: string } | null;

export const done = (text: string): Outcome => ({ failed: false, text });

export const failed = (reason: unknown): Outcome => ({ failed: true, text: String(reason) });

export function Status({ outcome }: { outcome: Outcome }) {
  return (
    <>
      <p role="status" className="note success">
        {outcome && !outcome.failed ? outcome.text : null}
      </p>
      {outcome?.failed ? (
        <p role="alert" className="note danger">
          {outcome.text}
        </p>
      ) : null}
    </>
  );
}

export function LoadFailed({ reason, retry }: { reason: string; retry: () => void }) {
  return (
    <div>
      <p role="alert" className="note danger">
        {reason}
      </p>
      <button type="button" onClick={retry}>
        Try again
      </button>
    </div>
  );
}
