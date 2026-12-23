# Tasks: Learn from solved problems and past mistakes

Epic: [epic.md](epic.md) · Design: [design.md](design.md)

## Plan

| ID | Title | Service | Kind | Depends on | Wave | Size | Reviewers | Issue |
|---|---|---|---|---|---|---|---|---|
| T1 | Add the learning columns and tables | pr-reviewer | migration | — | 1 | S | — | #121 |
| T2 | Keep removed and edited comments | pr-reviewer | feature | T1 | 2 | M | security-reviewer, concurrency-reviewer | #122 |
| T9 | Read closed pull requests from GitHub | pr-reviewer | adapter | T1 | 2 | S | security-reviewer | #123 |
| T3 | Propose lessons from the user's corrections | pr-reviewer | job | T2, T9 | 3 | M | security-reviewer | #124 |
| T4 | Propose lessons from merged bug fixes | pr-reviewer | job | T3, T9 | 4 | M | security-reviewer | #125 |
| T6 | Store which lesson raised a finding | pr-reviewer | feature | T3 | 4 | M | security-reviewer | #127 |
| T5 | Record what became of posted comments | pr-reviewer | job | T6, T9 | 5 | M | security-reviewer, concurrency-reviewer | #126 |
| T7 | Serve lesson records and repository results | pr-reviewer | feature | T4, T5, T6 | 6 | M | security-reviewer | #128 |
| T8 | Show the track record in the window | pr-reviewer | ui | T7 | 7 | M | — | #129 |

```mermaid
flowchart LR
    T1 --> T2
    T1 --> T9
    T2 --> T3
    T9 --> T3
    T3 --> T4
    T9 --> T4
    T3 --> T6
    T6 --> T5
    T9 --> T5
    T4 --> T7
    T5 --> T7
    T6 --> T7
    T7 --> T8
```

## T1 — Add the learning columns and tables

- **Goal:** The database can hold removed comments, original texts, lesson ids, outcomes, fix attempts and lesson origins.
- **Requirements:** R1, R2, R6, R7
- **Diagram steps:** D1.3
- **Skill:** none
- **Files:** `core/migrations/<timestamp>_add_learning_outcomes.sql`, `core/tests/sqlite.rs`
- **Done when:**
  - [ ] A database at the previous migration opens, migrates and reads its findings and lessons unchanged
  - [ ] The columns and indexes in design.md Data exist, all additive
- **Verify:** `cargo test --locked -p pr-reviewer-core --test sqlite`
- **Evidence:** none (a migration shows no behaviour)
- **Environment:** none
- **Out of scope:** any code that writes the new columns

## T2 — Keep removed and edited comments

- **Goal:** Removing a comment keeps a record of it, and editing one keeps the model's text.
- **Requirements:** R1, R2
- **Diagram steps:** D1.1–D1.10
- **Skill:** testing
- **Files:** `core/src/platform/port/store.rs`, `core/src/adapter/sqlite/findings.rs`, `core/src/adapter/sqlite/mod.rs`, `core/src/usecase/reviews.rs`, `src-tauri/src/commands/reviews.rs`, `core/tests/reviews.rs`
- **Done when:**
  - [ ] Removing copies and deletes in one transaction, and the posted body lacks the comment
  - [ ] Removing or editing a comment on a review that left draft changes nothing
  - [ ] A second edit keeps the first original text
  - [ ] Removing an edited comment keeps the model's first text in the record
  - [ ] Saving unchanged text keeps no original
- **Verify:** `cargo test --locked --workspace`, `cargo clippy --locked --workspace --all-targets -- -D warnings`
- **Evidence:** none (the window looks the same, T8 shows what is learned)
- **Environment:** none
- **Out of scope:** learning from the records

## T9 — Read closed pull requests from GitHub

- **Goal:** The GitHub port can list recently closed pull requests and say whether one is closed or merged and how it is labelled.
- **Requirements:** R4, R7
- **Diagram steps:** D3.1, D4.2
- **Skill:** testing
- **Files:** `core/src/platform/port/code_host.rs`, `core/src/adapter/github/mod.rs`, `core/src/adapter/github/wire.rs`, `core/src/usecase/run_review.rs`, `core/src/usecase/learn/tests.rs`, `core/tests/github.rs`, `core/tests/scan.rs`, `core/tests/post_review.rs`
- **Done when:**
  - [ ] One page of 100 closed pull requests is listed, most recently updated first
  - [ ] A pull request carries its closed state, merge time and labels
- **Verify:** `cargo test --locked --workspace`, `cargo clippy --locked --workspace --all-targets -- -D warnings`
- **Evidence:** none (nothing calls the new method yet)
- **Environment:** none
- **Out of scope:** using the list

## T3 — Propose lessons from the user's corrections

- **Goal:** Removed and edited comments become proposed lessons on the next scan.
- **Requirements:** R3, R6
- **Diagram steps:** D2.1–D2.4
- **Skill:** testing
- **Files:** `core/src/domain/lesson.rs`, `core/src/platform/port/lesson_store.rs`, `core/src/adapter/sqlite/lessons.rs`, `core/src/usecase/learn.rs`, `core/src/usecase/learn/tests.rs`, `core/src/usecase/prompts/learn.rs`, `core/src/usecase/run_review.rs`, `core/tests/lessons.rs`
- **Done when:**
  - [ ] A removed comment on an unposted draft is read once, also with no posted review
  - [ ] An edit is read only after its review is posted
  - [ ] Lessons carry their origin and only existing evidence source names
  - [ ] A failed pass records no key
  - [ ] An edit changed back to the model's text is not read
  - [ ] Corrections skip the writer filter and use the source `review_comment`
  - [ ] A failing document or feedback pass does not stop the next, and the errors are returned together
  - [ ] After a failed document pass and a successful feedback pass the next scan reads the documents again
- **Verify:** `cargo test --locked -p pr-reviewer-core`
- **Evidence:** none (proposed lessons appear on the screen T8 captures)
- **Environment:** none
- **Out of scope:** bug fixes, showing the origin

## T4 — Propose lessons from merged bug fixes

- **Goal:** Each merged bug fix is read once and may yield one lesson.
- **Requirements:** R4, R5, R6
- **Diagram steps:** D3.1–D3.13
- **Skill:** testing
- **Files:** `core/src/domain/bug_fix.rs`, `core/src/domain/mod.rs`, `core/src/platform/port/lesson_store.rs`, `core/src/adapter/sqlite/lessons.rs`, `core/src/usecase/learn.rs`, `core/src/usecase/learn/tests.rs`, `core/src/usecase/prompts/learn.rs`
- **Done when:**
  - [ ] Only merged pull requests from the last 90 days that match the title or label rule are read, at most three per scan
  - [ ] An outsider author's title, description and commit messages are not in the prompt
  - [ ] A failure on one fix leaves its key unrecorded, the others and the feedback pass still run
  - [ ] The fix pass does not move the feedback mark
  - [ ] A second scan asks nothing about a learned fix
  - [ ] A reply with several lessons stores one
  - [ ] A writer's fix keeps the diff and a writer's comment and drops an outsider's comment
  - [ ] A fix that always fails does not stop the next being read and is dropped after three attempts
  - [ ] Patches and bodies are clipped so one large file does not empty the material
  - [ ] A failed fix appears in the scan failures
  - [ ] An unavailable provider or a rejected key over more than three scans drops no fix
  - [ ] An invalid request over more than three scans drops no fix, and a fix that only stopped the loop goes behind untried ones
- **Verify:** `cargo test --locked -p pr-reviewer-core`
- **Evidence:** none (proposed lessons appear on the screen T8 captures)
- **Environment:** none
- **Out of scope:** reading linked issues, showing the origin

## T5 — Record what became of posted comments

- **Goal:** After a merge each posted line comment is marked changed or unchanged.
- **Requirements:** R7
- **Diagram steps:** D4.1–D4.8
- **Skill:** testing
- **Files:** `core/src/usecase/record_outcomes.rs`, `core/src/usecase/mod.rs`, `core/src/usecase/scan.rs`, `core/src/usecase/post_review.rs`, `core/src/platform/port/store.rs`, `core/src/adapter/sqlite/mod.rs`, `core/src/adapter/sqlite/findings.rs`, `core/src/adapter/sqlite/reviews.rs`, `src-tauri/src/commands/scanner.rs`, `core/tests/scan.rs`
- **Done when:**
  - [ ] The body used to match is built by the same function that builds the posted body
  - [ ] An outcome is written only where empty, with its time
  - [ ] Open and closed unmerged pull requests record no outcome
  - [ ] A read failure is reported with the scan's failures and does not stop learning or queueing
  - [ ] Merged and closed unmerged reviews are not read again
  - [ ] With more than 20 open reviews a later merged one is still recorded
- **Verify:** `cargo test --locked --workspace`, `cargo clippy --locked --workspace --all-targets -- -D warnings`
- **Evidence:** none (the counts appear on the screen T8 captures)
- **Environment:** none
- **Out of scope:** comments in the review summary

## T6 — Store which lesson raised a finding

- **Goal:** A finding remembers the lesson that led to it.
- **Requirements:** R8
- **Diagram steps:** D5.3–D5.8
- **Skill:** testing
- **Files:** `core/src/domain/finding.rs`, `core/src/domain/anchoring.rs`, `core/src/domain/lesson.rs`, `core/src/usecase/run_review.rs`, `core/src/usecase/review_passes.rs`, `core/src/usecase/prompts/review.rs`, `core/src/usecase/post_review.rs`, `core/src/adapter/sqlite/findings.rs`, `core/tests/sqlite.rs`, `core/tests/post_review.rs`, `core/tests/reviews.rs`
- **Done when:**
  - [ ] Lessons are numbered in the system prompt and candidates may name one
  - [ ] The id survives disproving and the merge pass, keeping the first one named
  - [ ] A number that was not sent stores no lesson
- **Verify:** `cargo test --locked -p pr-reviewer-core`
- **Evidence:** none (the lesson appears on the comment T8 captures)
- **Environment:** none
- **Out of scope:** counting, ordering

## T7 — Serve lesson records and repository results

- **Goal:** The window can ask how each lesson and each repository is doing, and weak lessons lose priority.
- **Requirements:** R8, R9, R10, R11
- **Diagram steps:** D5.1–D5.2, D6.1–D6.13
- **Skill:** testing
- **Files:** `core/src/domain/lesson.rs`, `core/src/platform/port/lesson_store.rs`, `core/src/adapter/sqlite/lessons.rs`, `core/src/usecase/lessons.rs`, `core/src/usecase/reviews.rs`, `core/src/usecase/run_review.rs`, `core/src/usecase/learn/tests.rs`, `src-tauri/src/commands/knowledge.rs`, `src-tauri/src/commands/reviews.rs`, `src-tauri/src/commands/response.rs`, `src-tauri/src/commands/mod.rs`, `src-tauri/src/lib.rs`, `core/tests/lessons.rs`, `core/tests/reviews.rs`, `src-tauri/tests/review_commands.rs`, `src-tauri/tests/lesson_commands.rs`
- **Done when:**
  - [ ] Counts come from findings and removed records
  - [ ] The not-helping rule holds at its boundary and only changes the order
  - [ ] Results cover the last 50 settled comments of one repository
  - [ ] A finding whose lesson was deleted is served without one
  - [ ] Rejected candidates and unposted draft comments are not counted as raised
- **Verify:** `cargo test --locked --workspace`, `cargo clippy --locked --workspace --all-targets -- -D warnings`
- **Evidence:** none (T8 captures the screens that read these commands)
- **Environment:** none
- **Out of scope:** the screens

## T8 — Show the track record in the window

- **Goal:** The user sees where a lesson came from, how it has done, and whether reviews lead to changes.
- **Requirements:** R8, R9, R10, R11
- **Diagram steps:** D6.1–D6.13
- **Skill:** testing
- **Files:** `ui/src/lessons/api.ts`, `ui/src/lessons/LessonRow.tsx`, `ui/src/lessons/LessonsScreen.tsx`, `ui/src/lessons/lessons.css`, `ui/src/lessons/Lessons.test.tsx`, `ui/src/reviews/api.ts`, `ui/src/reviews/Comment.tsx`, `ui/e2e/lessons.spec.ts`, `ui/e2e/reviews-detail.spec.ts`, `ui/e2e/reviews.spec.ts`
- **Done when:**
  - [ ] Each lesson shows its origin and counts, a not-helping one is marked and offers Retire
  - [ ] The results show filled, empty and failed states
  - [ ] A comment raised by a lesson shows the lesson's text
  - [ ] A failed outcome read shows in the scan status
- **Verify:** `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npm --prefix ui run e2e`
- **Evidence:** `lessons-origin`, `lessons-record`, `lessons-not-helping`, `lessons-results`, `lessons-results-empty`, `lessons-error`, `lessons-results-failed`, `review-comment-lesson`, `scan-outcome-failed`
- **Environment:** none
- **Out of scope:** charts over time

## Change log

Changes after approval. Splitting a task or adding a fix task is recorded here. A change to a
requirement or a diagram needs a new approval through `/epic` and `/epic-run`.

- D1 gained the refusal branch for editing a comment on a review that left draft (D1.10), found by the diagram review of T2. No requirement or code changes.
- D4 now draws the matching inside its transaction and the handling of a failure on one review (D4.7, D4.8). D6 now draws the two calls behind the Lessons screen (D6.1 to D6.13). No requirement or code changes.
