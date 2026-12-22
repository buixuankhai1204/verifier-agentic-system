import { useCallback, useEffect, useRef, useState } from 'react';
import { EmptyState } from '../ui/EmptyState';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded } from '../ui/useLoaded';
import { allFindings, type Finding, type ReviewStatus, type Severity } from './api';
import { Candidate, Comment, severityNames, type Drafting } from './Comment';

export type DraftingContext = Omit<Drafting, 'focusComments'> | null;

interface FindingsProps {
  reviewId: string;
  status: ReviewStatus;
  drafting: DraftingContext;
  focusToggle: () => void;
}

const severities = Object.keys(severityNames) as Severity[];

export function FindingsSection({ reviewId, status, drafting, focusToggle }: FindingsProps) {
  const load = useCallback(() => allFindings(reviewId), [reviewId]);
  const { loaded, reload, retry } = useLoaded(load);
  const seen = useRef(status);

  useEffect(() => {
    if (seen.current !== status) {
      seen.current = status;
      reload();
    }
  }, [status, reload]);

  if (loaded.status === 'loading') {
    return <Skeleton label="Loading comments…" />;
  }
  if (loaded.status === 'failed') {
    return (
      <ErrorRetry
        reason={loaded.reason}
        retry={() => {
          retry();
          focusToggle();
        }}
      />
    );
  }
  return <Findings found={loaded.value} drafting={drafting} />;
}

function Findings({ found, drafting }: { found: Finding[]; drafting: DraftingContext }) {
  const [edits, setEdits] = useState<{ from: Finding[]; to: Finding[] } | null>(null);
  const [severity, setSeverity] = useState<Severity | null>(null);
  const findings = edits?.from === found ? edits.to : found;
  const comments = findings.filter((one) => one.rejectionReason === null);
  const rejected = findings.filter((one) => one.rejectionReason !== null);
  const shown = (all: Finding[]) =>
    all.filter((one) => severity === null || one.severity === severity);

  const apply = (change: (findings: Finding[]) => Finding[]) =>
    setEdits((last) => ({ from: found, to: change(last?.from === found ? last.to : found) }));

  if (found.length === 0) {
    return <EmptyState message="This review has no comments and no rejected candidates." />;
  }

  return (
    <>
      <SeverityFilter comments={comments} selected={severity} select={setSeverity} />
      <Comments
        findings={shown(comments)}
        total={comments.length}
        filtered={severity !== null}
        drafting={drafting}
        saved={(saved) => apply((all) => all.map((one) => (one.id === saved.id ? saved : one)))}
        removed={(id) => apply((all) => all.filter((one) => one.id !== id))}
      />
      <Rejected findings={shown(rejected)} />
    </>
  );
}

interface SeverityFilterProps {
  comments: Finding[];
  selected: Severity | null;
  select: (severity: Severity | null) => void;
}

function SeverityFilter({ comments, selected, select }: SeverityFilterProps) {
  const countOf = (severity: Severity) =>
    comments.filter((one) => one.severity === severity).length;
  const choices: [Severity | null, string, number][] = [
    [null, 'All', comments.length],
    ...severities.map((severity): [Severity, string, number] => [
      severity,
      severityNames[severity],
      countOf(severity),
    ]),
  ];

  return (
    <div role="group" aria-label="Filter comments by severity" className="actions severity-filter">
      {choices.map(([severity, name, count]) => (
        <button
          key={name}
          type="button"
          className="secondary"
          aria-pressed={selected === severity}
          onClick={() => select(severity)}
        >
          {name} ({count})
        </button>
      ))}
    </div>
  );
}

interface CommentsProps {
  findings: Finding[];
  total: number;
  filtered: boolean;
  drafting: DraftingContext;
  saved: (finding: Finding) => void;
  removed: (id: string) => void;
}

function Comments({ findings, total, filtered, drafting, saved, removed }: CommentsProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  const focusComments = () => heading.current?.focus();
  const noun = total === 1 ? 'comment' : 'comments';

  return (
    <>
      <p role="status" className="muted">
        {filtered ? `Showing ${findings.length} of ${total} ${noun}` : `${total} ${noun}`}
      </p>
      <h4 ref={heading} tabIndex={-1}>
        Comments
      </h4>
      {findings.length === 0 ? <p className="muted">None.</p> : null}
      <ul>
        {findings.map((finding) => (
          <li key={finding.id}>
            <Comment
              finding={finding}
              drafting={drafting && { ...drafting, focusComments }}
              saved={saved}
              removed={() => removed(finding.id)}
            />
          </li>
        ))}
      </ul>
    </>
  );
}

function Rejected({ findings }: { findings: Finding[] }) {
  return (
    <>
      <h4>Rejected candidates</h4>
      {findings.length === 0 ? <p className="muted">None.</p> : null}
      <ul>
        {findings.map((finding) => (
          <li key={finding.id}>
            <Candidate finding={finding} />
            <p className="text">Rejected because: {finding.rejectionReason}</p>
          </li>
        ))}
      </ul>
    </>
  );
}
