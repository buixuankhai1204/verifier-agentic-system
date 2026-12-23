# Design: Learn from solved problems and past mistakes

Epic: [epic.md](epic.md) · Tasks: [tasks.md](tasks.md)

## Overview

The existing learning loop (epic 1, D5) gains two more sources, merged bug fixes and the user's own corrections, and the app starts recording what became of each comment it wrote. Lessons keep their life cycle: proposed, accepted by the user, used in prompts. A finding remembers the lesson that raised it, so each lesson has a track record. Everything stays in `core` with its rules in `domain`, and the window reads it through Tauri commands.

## Sequence diagrams

### D1 — Keep a removed or edited comment

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core
    participant ADB as app DB

    U->>UI: remove a comment from a draft
    UI->>APP: remove comment
    alt review is a draft
        APP->>ADB: txn: copy the finding and its original_body to dismissed_findings, delete the finding, rewrite the summary
        APP-->>UI: removed
    else review left draft
        APP-->>UI: reason, nothing changed
    end
    U->>UI: edit a comment on a draft
    UI->>APP: edit comment
    alt review is a draft
        APP->>ADB: txn: when the text changes and original_body is empty keep the old body, save the new body and summary
        APP-->>UI: saved comment
    else review left draft
        APP-->>UI: reason, nothing changed
    end
```

### D2 — Learn from the user's corrections

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant ADB as app DB
    participant PP as AI provider

    APP->>ADB: txn: read removed comments, comments of posted reviews that differ from original_body, learned keys
    APP->>PP: propose lessons from the unread corrections and feedback
    alt pass succeeds
        APP->>ADB: txn: record keys, insert lessons(proposed, origin correction)
    else pass fails
        APP->>APP: record nothing, try on the next scan
    end
```

The corrections are read in the same pass as the feedback material of epic 1 D5. They skip the write-access filter, since they are the user's own acts, and the prompt says that a removed comment was rejected by the user and an edited one was reworded. Each carries both texts where there are two, and its evidence uses the source `review_comment`. A fix lesson uses the source `commit`.

The document pass, the feedback pass, the closed list read and each fix are isolated: one failing does not stop the next, and their errors are joined and returned after all have run, so the scan shows them. The feedback mark moves only when the document pass succeeded in this run or earlier: after a failed document pass the feedback pass records its keys and leaves the mark empty, so the documents are read again.

### D3 — Learn from a solved bug

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant GH as GitHub
    participant ADB as app DB
    participant PP as AI provider

    APP->>GH: list the 100 most recently updated closed pull requests
    APP->>APP: keep merged within 90 days that fix a bug
    APP->>ADB: txn: read learned keys, fix attempts and known lessons
    loop at most three unread fixes, never tried first, then least recently tried, then newest merge
        APP->>GH: read changed files, commits and comments
        APP->>GH: check write access of the author and commenters
        APP->>APP: drop text from people without write access, keep the diff
        APP->>APP: clip patches and text to the material cap
        APP->>PP: what went wrong and how a reviewer spots it
        alt pass succeeds
            APP->>ADB: txn: record key fix and number, insert at most one lesson(proposed, origin fix)
        else provider or GitHub unavailable, rate limited or refusing the token
            APP->>ADB: txn: set attempted_at for this fix, no attempt added
            APP->>APP: keep the error for the scan, stop reading fixes this scan
        else failure caused by this fix
            APP->>ADB: txn: add one attempt for this fix, dropped after three
            APP->>APP: keep the error for the scan, go on
        end
    end
```

### D4 — Record what became of posted comments

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant ADB as app DB
    participant GH as GitHub

    APP->>ADB: txn: read 20 unsettled posted reviews, never checked first, then least recently checked
    loop each review
        APP->>GH: read the pull request
        alt merged
            APP->>GH: read review comments
            APP->>ADB: txn: read findings, match comments of this review id by path and body, set outcome changed or unchanged where empty, mark the review settled
        else closed unmerged
            APP->>ADB: txn: mark the review settled
        else open
            APP->>ADB: txn: set outcome_checked_at
        end
        opt a GitHub read or a database step for this review fails
            APP->>ADB: txn: set outcome_checked_at where the database allows
            APP->>APP: keep the error for the scan, go on
        end
    end
```

### D5 — Review with lessons and name the one used

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant ADB as app DB
    participant PP as AI provider

    APP->>ADB: txn: read accepted lessons and their records
    APP->>APP: choose within the cap, not helping ones last
    APP->>PP: hunt with numbered lessons
    PP-->>APP: candidates, each naming a lesson number or none
    APP->>PP: disprove, merge repeats and write
    PP-->>APP: confirmed findings
    APP->>APP: map a known number to its lesson, ignore others
    APP->>ADB: txn: save findings with lesson ids
```

### D6 — Show the track record

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core
    participant ADB as app DB

    U->>UI: open Lessons
    UI->>APP: list lessons
    APP->>ADB: txn: read lessons and their records
    alt read succeeds
        APP-->>UI: lessons with origin, counts and not helping mark
    else database error
        APP-->>UI: reason, retry offered
    end
    UI->>APP: comment results
    APP->>ADB: txn: read the last 50 settled comments
    alt read succeeds
        APP-->>UI: repository results
    else database error
        APP-->>UI: reason, retry offered
    end
    U->>UI: open a review
    UI->>APP: list findings
    APP->>ADB: txn: read findings and their lessons
    APP-->>UI: findings, each with its lesson text when it still exists
```

## Changes by service

### pr-reviewer

| Layer | Change |
|---|---|
| domain | bug-fix rule over title and labels, lesson origin, lesson record and the not-helping rule, `choose_lessons` ordering, comment outcome, finding lesson id |
| platform/port | `Store`: dismiss finding (replaces delete), outcome reads and writes. `LessonStore`: corrections, fix attempts, records, results. `CodeHost`: list closed pull requests, `merged_at` and labels on a pull request |
| usecase | `learn` gains corrections and solved bugs, new `record_outcomes` called by the scan, `run_review` and `review_passes` carry the lesson number, lesson and finding lists carry records and lesson text |
| adapter | `sqlite`, `github` |
| src-tauri | command `comment_results`, mapper fields for origin, record and lesson text |
| ui | Lessons screen: origin chip, record, not-helping mark, results. Review comment: its lesson |
| migrations | `dismissed_findings`, `fix_attempts`, `reviews.outcome_checked_at`, `reviews.outcome_settled_at`, `findings.original_body`, `findings.lesson_id`, `findings.outcome`, `findings.outcome_at`, `lessons.origin`, all additive |

## API

Not applicable: no HTTP route is added. The window talks to the core through Tauri commands.

## Events

Not applicable: no events.

## Data

One migration. `dismissed_findings(id, repository_id, review_id, severity, path, line, body, original_body, lesson_id, dismissed_at)` with indexes on `(repository_id, dismissed_at)` and `(lesson_id)`. `fix_attempts(repository_id, number, attempts, attempted_at)` with a unique key on the first two. Nullable columns `reviews.outcome_checked_at` and `reviews.outcome_settled_at`. Nullable columns `findings.original_body`, `findings.lesson_id`, `findings.outcome`, `findings.outcome_at` and `lessons.origin`, with an index on `findings(lesson_id)`. No foreign key on `lesson_id`, so deleting a lesson keeps working in this and older versions. Learned material stays keyed in `learned_feedback` (`dismissed:<id>`, `edited:<id>`, `fix:<number>`). No backfill of old rows.

## Failure handling

| Failure | Detected by | Response | Diagram |
|---|---|---|---|
| Comment removed or edited after the review left draft | review status | refused, nothing changed | D1.5, D1.10 |
| Learning pass on corrections fails | error | keys unrecorded, retried | D2.4 |
| Fix pass or its GitHub read fails | error class | reported, others continue, an attempt counted only when the fix material caused it (unreadable or cut-off output, refusal, token budget, unexpected stop, turn limit, not found or unprocessable), dropped after three. Any other failure, an invalid request included, only sets attempted_at and stops the fix loop for the scan | D3.10–D3.13 |
| Outcome read or database step fails for a review | error class | no outcome, review goes behind the others, shown with the scan failures | D4.7–D4.8 |
| Model names a lesson that was not sent | range check | finding saved without a lesson | D5.7 |
| Records cannot be read for the window | database error | reason and retry | D6.5, D6.9 |

## Security

A fix diff and an outsider's comment can try to plant a lesson. Text from people without write access is dropped, the material is JSON data under a prompt that forbids following it, the model has no tools in a learning pass, and nothing reaches a review prompt until the user accepts it. The lesson number the model returns is checked against the lessons sent. Tokens are not touched. Removed comment text and fix material are never logged.

## Observability

Log lines count lessons proposed by origin, fixes read, outcomes recorded and failed passes, without content.

## Rollout

One desktop release. The migration is additive. A rolled-back app opens the database, deletes removed comments as before and ignores the new columns, so those removals are not learned.

## Decisions

| Decision | Why | Alternatives considered |
|---|---|---|
| Lessons still need acceptance | a public repository lets strangers write what the model reads | auto-accept from trusted sources |
| Removed comments move to their own table | an older app would post a soft-deleted finding | a `dismissed_at` column on `findings` |
| Outcome from GitHub's outdated mark | deterministic, no tokens, no new git reads | a model pass over the later diff, a git diff of the line |
| Recognise fixes by title and label | cheap and predictable | ask the model to classify every merged pull request |
| One lesson per fix | keeps the review queue of proposals short | any number per fix |

## Traceability

| Requirement | Diagram steps | Tasks |
|---|---|---|
| R1 | D1.1–D1.5 | T1, T2 |
| R2 | D1.6–D1.10 | T1, T2 |
| R3 | D2.1–D2.3 | T3 |
| R4 | D3.1–D3.9 | T9, T4 |
| R5 | D3.4–D3.6 | T4 |
| R6 | D2.4, D3.10–D3.13 | T1, T3, T4 |
| R7 | D4.1–D4.8 | T1, T9, T5 |
| R8 | D5.3–D5.8, D6.10–D6.13 | T6, T7, T8 |
| R9 | D6.1–D6.5 | T7, T8 |
| R10 | D5.1–D5.2, D6.4 | T7, T8 |
| R11 | D6.6–D6.9 | T7, T8 |
