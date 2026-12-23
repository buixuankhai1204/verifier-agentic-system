import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
  type SyntheticEvent,
} from 'react';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Chip } from '../ui/Chip';
import { Field } from '../ui/Field';
import { failed, Status, type Outcome } from '../ui/Status';
import {
  acceptLesson,
  deleteLesson,
  editLesson,
  retireLesson,
  type Evidence,
  type Lesson,
  type LessonOrigin,
  type LessonRecord,
} from './api';

const sources: Record<Evidence['source'], string> = {
  file: 'File',
  reviewComment: 'Review comment',
  issueComment: 'Comment',
  review: 'Review',
  reaction: 'Reaction',
  commit: 'Commit',
};

const origins: Record<LessonOrigin, string> = {
  document: 'From project documents',
  feedback: 'From reviewer feedback',
  correction: 'From your corrections',
  fix: 'From a solved bug',
};

function trackRecord({ raised, changed, unchanged, removed }: LessonRecord) {
  if (raised === 0) {
    return 'Has not raised a comment yet.';
  }
  const comments = raised === 1 ? 'comment' : 'comments';
  return `Raised ${raised} ${comments}: ${changed} changed, ${unchanged} merged unchanged, ${removed} removed.`;
}

type Mode = 'view' | 'edit' | 'delete';

export function LessonRow({
  lesson,
  started,
  changed,
  running,
  hold,
}: {
  lesson: Lesson;
  started: () => void;
  changed: (message: string, left: boolean) => void;
  running: (change: 1 | -1) => void;
  hold: Dispatch<SetStateAction<number>>;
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
      <Card>
        <div className="chips">
          <Chip tone={lesson.status === 'accepted' ? 'success' : 'neutral'}>
            {lesson.status.charAt(0).toUpperCase() + lesson.status.slice(1)}
          </Chip>
          {lesson.origin ? <Chip>{origins[lesson.origin]}</Chip> : null}
          {lesson.notHelping ? <Chip tone="danger">Not helping</Chip> : null}
        </div>
        <p ref={text} tabIndex={-1} className="lesson-text">
          {lesson.text}
        </p>
        <p className="muted">
          {lesson.path ? `Applies to ${lesson.path}` : 'Applies to every file'}
        </p>
        <p className="muted">{trackRecord(lesson.record)}</p>
        {lesson.notHelping ? (
          <p>More of its comments were removed or merged unchanged than changed.</p>
        ) : null}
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
              <Button
                disabled={busy}
                onClick={() =>
                  void act(
                    () => acceptLesson(lesson.id),
                    () => changed('Lesson accepted.', true),
                  )
                }
              >
                Accept
              </Button>
            )}
            <Button
              variant="secondary"
              disabled={busy}
              autoFocus={returnTo === 'edit'}
              onClick={() => open('edit')}
            >
              Edit
            </Button>
            {lesson.status === 'retired' ? null : (
              <Button
                variant="secondary"
                disabled={busy}
                onClick={() =>
                  void act(
                    () => retireLesson(lesson.id),
                    () => changed('Lesson retired.', true),
                  )
                }
              >
                Retire
              </Button>
            )}
            <Button
              variant="secondary"
              disabled={busy}
              autoFocus={returnTo === 'delete'}
              onClick={() => open('delete')}
            >
              Delete
            </Button>
          </div>
        ) : null}
        {mode === 'edit' ? (
          <EditLesson
            lesson={lesson}
            busy={busy}
            hold={hold}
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
              <Button
                disabled={busy}
                onClick={() =>
                  void act(
                    () => deleteLesson(lesson.id),
                    () => changed('Lesson deleted.', true),
                  )
                }
              >
                Delete lesson
              </Button>
              <Button variant="secondary" disabled={busy} autoFocus onClick={close}>
                Keep lesson
              </Button>
            </div>
          </div>
        ) : null}
        <Status outcome={outcome} />
      </Card>
    </li>
  );
}

function EditLesson({
  lesson,
  busy,
  save,
  cancel,
  hold,
}: {
  lesson: Lesson;
  busy: boolean;
  hold: Dispatch<SetStateAction<number>>;
  save: (text: string, path: string) => void;
  cancel: () => void;
}) {
  const [text, setText] = useState(lesson.text);
  const [path, setPath] = useState(lesson.path ?? '');

  useEffect(() => {
    hold((open) => open + 1);
    return () => hold((open) => open - 1);
  }, [hold]);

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
      <Field
        label="Only for paths (optional, for example core/**)"
        readOnly={busy}
        autoCapitalize="off"
        spellCheck={false}
        value={path}
        onChange={(event) => setPath(event.target.value)}
      />
      <div className="actions">
        <Button type="submit" disabled={busy}>
          Save lesson
        </Button>
        <Button variant="secondary" disabled={busy} onClick={cancel}>
          Cancel
        </Button>
      </div>
    </form>
  );
}
