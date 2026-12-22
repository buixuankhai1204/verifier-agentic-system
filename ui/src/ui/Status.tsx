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
