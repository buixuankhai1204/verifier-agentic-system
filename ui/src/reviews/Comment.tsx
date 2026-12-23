import { useEffect, useId, useRef, useState, type SyntheticEvent } from 'react';
import { flushSync } from 'react-dom';
import { Chip } from '../ui/Chip';
import { failed, Status, type Outcome } from '../ui/Status';
import { editComment, removeComment, type Finding, type Severity, type TrailStep } from './api';

export const severityNames: Record<Severity, string> = {
  blocker: 'Blocker',
  shouldFix: 'Should fix',
  nit: 'Nit',
  question: 'Question',
};

const roleNames: Record<TrailStep['role'], string> = {
  cause: 'Cause',
  through: 'Through',
  breaks: 'Breaks',
  fix: 'Fix',
};

function lineIsUnchecked({ path, line, side, trail }: Finding) {
  return (
    trail.length > 0 &&
    !trail.some(
      (step) => step.checked && step.path === path && step.line === line && step.side === side,
    )
  );
}

export interface Drafting {
  busy: boolean;
  exclusively: (work: () => Promise<void>) => Promise<void>;
  holdPosting: () => () => void;
  changed: () => void;
  focusComments: () => void;
}

interface CommentProps {
  finding: Finding;
  drafting: Drafting | null;
  saved: (finding: Finding) => void;
  removed: () => void;
}

export function Comment({ finding, drafting, saved, removed }: CommentProps) {
  const [editing, setEditing] = useState(false);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const edit = useRef<HTMLButtonElement>(null);
  const remove = useRef<HTMLButtonElement>(null);
  const titleId = useId();

  function close() {
    flushSync(() => {
      setEditing(false);
      setOutcome(null);
    });
    edit.current?.focus();
  }

  async function change(drafting: Drafting, work: () => Promise<void>) {
    await drafting.exclusively(async () => {
      setOutcome(null);
      try {
        await work();
      } catch (reason) {
        setOutcome(failed(reason));
      }
      drafting.changed();
    });
  }

  return (
    <>
      <Candidate finding={finding} titleId={titleId} body={!editing || !drafting} />
      {drafting && editing ? (
        <Editor
          body={finding.body}
          drafting={drafting}
          cancel={close}
          save={(body) =>
            void change(drafting, async () => {
              saved(await editComment(finding.id, body));
              close();
            })
          }
        />
      ) : null}
      {drafting && !editing ? (
        <div className="actions">
          <button
            ref={edit}
            type="button"
            className="secondary"
            aria-describedby={titleId}
            aria-disabled={drafting.busy}
            onClick={() => {
              if (!drafting.busy) {
                setOutcome(null);
                setEditing(true);
              }
            }}
          >
            Edit
          </button>
          <button
            ref={remove}
            type="button"
            className="secondary"
            aria-describedby={titleId}
            aria-disabled={drafting.busy}
            onClick={() =>
              void change(drafting, async () => {
                await removeComment(finding.id);
                const focused = document.activeElement === remove.current;
                removed();
                if (focused) {
                  drafting.focusComments();
                }
              })
            }
          >
            Remove
          </button>
        </div>
      ) : null}
      <Status outcome={outcome} />
    </>
  );
}

interface EditorProps {
  body: string;
  drafting: Drafting;
  save: (body: string) => void;
  cancel: () => void;
}

function Editor({ body, drafting, save, cancel }: EditorProps) {
  const [text, setText] = useState(body);
  const { busy, holdPosting } = drafting;

  useEffect(() => holdPosting(), [holdPosting]);

  function submit(event: SyntheticEvent) {
    event.preventDefault();
    save(text);
  }

  return (
    <form onSubmit={submit}>
      <label>
        Comment
        <textarea
          autoFocus
          rows={4}
          readOnly={busy}
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
      </label>
      <div className="actions">
        <button type="submit" aria-disabled={busy}>
          Save comment
        </button>
        <button
          type="button"
          className="secondary"
          aria-disabled={busy}
          onClick={() => {
            if (!busy) {
              cancel();
            }
          }}
        >
          Cancel
        </button>
      </div>
    </form>
  );
}

export function Candidate({
  finding,
  titleId,
  body = true,
}: {
  finding: Finding;
  titleId?: string;
  body?: boolean;
}) {
  const unchecked = lineIsUnchecked(finding);
  return (
    <>
      <p id={titleId}>
        <Chip tone={finding.severity === 'blocker' ? 'danger' : 'neutral'}>
          {severityNames[finding.severity]}
        </Chip>
        {finding.path === null ? null : (
          <>
            {' '}
            <code>{unchecked ? finding.path : `${finding.path}:${finding.line}`}</code>
            {!unchecked && finding.side === 'left' ? ' (removed line)' : null}
          </>
        )}
      </p>
      {body ? <p className="text">{finding.body}</p> : null}
      {finding.scenario ? <p className="text muted">Scenario: {finding.scenario}</p> : null}
      {finding.lesson ? <p className="text muted">Lesson: {finding.lesson}</p> : null}
      {finding.rejectionReason === null && finding.trail.length > 0 ? (
        <Flow trail={finding.trail} />
      ) : null}
    </>
  );
}

function Flow({ trail }: { trail: TrailStep[] }) {
  const labelId = useId();

  return (
    <>
      <p id={labelId} className="muted">
        Flow
      </p>
      <ol className="flow" aria-labelledby={labelId}>
        {trail.map((step, position) => (
          <li key={position}>
            {roleNames[step.role]}:{' '}
            <code>{step.checked ? `${step.path}:${step.line}` : step.path}</code>
            {step.checked && step.side === 'left' ? ' (removed line)' : null}
            {step.checked ? null : <span className="muted"> (not checked)</span>}
          </li>
        ))}
      </ol>
    </>
  );
}
