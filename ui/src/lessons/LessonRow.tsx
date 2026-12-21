import { useRef, useState, type SyntheticEvent } from 'react';
import { failed, Status, type Outcome } from '../settings/Status';
import {
  acceptLesson,
  deleteLesson,
  editLesson,
  retireLesson,
  type Evidence,
  type Lesson,
} from './api';

const sources: Record<Evidence['source'], string> = {
  file: 'File',
  reviewComment: 'Review comment',
  issueComment: 'Comment',
  review: 'Review',
  reaction: 'Reaction',
  commit: 'Commit',
};

type Mode = 'view' | 'edit' | 'delete';

export function LessonRow({
  lesson,
  started,
  changed,
  running,
}: {
  lesson: Lesson;
  started: () => void;
  changed: (message: string, left: boolean) => void;
  running: (change: 1 | -1) => void;
}) {
  const [mode, setMode] = useState<Mode>('view');
  const [returnTo, setReturnTo] = useState<Mode>('view');
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const text = useRef<HTMLParagraphElement>(null);

  function open(next: Mode) {
    setMode(next);
    setOutcome(null);
    started();
  }

  function close() {
    setReturnTo(mode);
    setMode('view');
    setOutcome(null);
  }

  async function act(action: () => Promise<unknown>, succeeded: () => void) {
    setBusy(true);
    setOutcome(null);
    started();
    running(1);
    try {
      await action();
      succeeded();
    } catch (reason) {
      setOutcome(failed(reason));
      text.current?.focus();
    }
    setBusy(false);
    running(-1);
  }

  return (
    <li aria-label={lesson.text}>
      <p ref={text} tabIndex={-1} className="lesson-text">
        {lesson.text}
      </p>
      <p className="muted">{lesson.path ? `Applies to ${lesson.path}` : 'Applies to every file'}</p>
      <ul className="evidence" aria-label="Evidence">
        {lesson.evidence.map((evidence, index) => (
          <li key={index}>
            <p className="muted">
              {sources[evidence.source]}
              {evidence.author ? ` by ${evidence.author}` : null}, {evidence.reference}
            </p>
            <blockquote>{evidence.excerpt}</blockquote>
          </li>
        ))}
      </ul>
      {mode === 'view' ? (
        <div className="actions">
          {lesson.status === 'accepted' ? null : (
            <button
              type="button"
              disabled={busy}
              onClick={() =>
                void act(
                  () => acceptLesson(lesson.id),
                  () => changed('Lesson accepted.', true),
                )
              }
            >
              Accept
            </button>
          )}
          <button
            type="button"
            className="secondary"
            disabled={busy}
            autoFocus={returnTo === 'edit'}
            onClick={() => open('edit')}
          >
            Edit
          </button>
          {lesson.status === 'retired' ? null : (
            <button
              type="button"
              className="secondary"
              disabled={busy}
              onClick={() =>
                void act(
                  () => retireLesson(lesson.id),
                  () => changed('Lesson retired.', true),
                )
              }
            >
              Retire
            </button>
          )}
          <button
            type="button"
            className="secondary"
            disabled={busy}
            autoFocus={returnTo === 'delete'}
            onClick={() => open('delete')}
          >
            Delete
          </button>
        </div>
      ) : null}
      {mode === 'edit' ? (
        <EditLesson
          lesson={lesson}
          busy={busy}
          cancel={close}
          save={(edited, path) =>
            void act(
              () => editLesson(lesson.id, edited, path),
              () => {
                close();
                changed('Lesson saved.', false);
              },
            )
          }
        />
      ) : null}
      {mode === 'delete' ? (
        <div role="group" aria-label="Confirm deletion" className="confirm">
          <p>Delete this lesson? This cannot be undone.</p>
          <div className="actions">
            <button
              type="button"
              disabled={busy}
              onClick={() =>
                void act(
                  () => deleteLesson(lesson.id),
                  () => changed('Lesson deleted.', true),
                )
              }
            >
              Delete lesson
            </button>
            <button type="button" className="secondary" disabled={busy} autoFocus onClick={close}>
              Keep lesson
            </button>
          </div>
        </div>
      ) : null}
      <Status outcome={outcome} />
    </li>
  );
}

function EditLesson({
  lesson,
  busy,
  save,
  cancel,
}: {
  lesson: Lesson;
  busy: boolean;
  save: (text: string, path: string) => void;
  cancel: () => void;
}) {
  const [text, setText] = useState(lesson.text);
  const [path, setPath] = useState(lesson.path ?? '');

  function submit(event: SyntheticEvent) {
    event.preventDefault();
    save(text, path);
  }

  return (
    <form aria-label="Edit lesson" onSubmit={submit}>
      <label>
        Lesson
        <textarea
          required
          rows={4}
          autoFocus
          readOnly={busy}
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
      </label>
      <label>
        Only for paths (optional, for example core/**)
        <input
          readOnly={busy}
          autoCapitalize="off"
          spellCheck={false}
          value={path}
          onChange={(event) => setPath(event.target.value)}
        />
      </label>
      <div className="actions">
        <button type="submit" disabled={busy}>
          Save lesson
        </button>
        <button type="button" className="secondary" disabled={busy} onClick={cancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}
