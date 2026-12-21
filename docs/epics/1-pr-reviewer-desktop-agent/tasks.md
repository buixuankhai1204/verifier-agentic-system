# Tasks: Desktop PR reviewer agent

Epic: [epic.md](epic.md) · Design: [design.md](design.md)

## Plan

| ID | Title | Service | Kind | Depends on | Wave | Size | Reviewers | Issue |
|---|---|---|---|---|---|---|---|---|
| T1 | Scaffold the app and its CI | pr-reviewer | infra | — | 1 | M | security-reviewer | #4 |
| T2 | Model repositories, reviews and findings | pr-reviewer | endpoint | T1 | 2 | M | — | #5 |
| T14 | Open the database and store settings and repositories | pr-reviewer | migration | T2 | 3 | M | migration-reviewer | #18 |
| T15 | Store reviews and findings | pr-reviewer | migration | T14 | 4 | M | concurrency-reviewer | #19 |
| T4 | Read pull requests and post reviews on GitHub | pr-reviewer | endpoint | T1 | 2 | M | security-reviewer | #6 |
| T5 | Read code from a bare git mirror | pr-reviewer | endpoint | T1 | 2 | M | security-reviewer | #7 |
| T6 | Run a tool loop against the AI provider | pr-reviewer | endpoint | T1 | 2 | M | security-reviewer | #8 |
| T3 | Save tokens and watch a repository | pr-reviewer | web | T14, T4, T6 | 3 | M | security-reviewer | #9 |
| T16 | Anchor and clean findings | pr-reviewer | job | T2 | 4 | M | security-reviewer | #28 |
| T17 | Hunt, disprove, write | pr-reviewer | job | T16, T6, T13 | 5 | M | security-reviewer | #29 |
| T7 | Run a claimed review and record it | pr-reviewer | job | T17, T15, T4, T5 | 6 | M | security-reviewer, concurrency-reviewer | #10 |
| T13 | Gather related code and the user's checks | pr-reviewer | job | T4, T5 | 3 | M | security-reviewer | #11 |
| T18 | Post a draft once | pr-reviewer | job | T7 | 7 | M | security-reviewer, concurrency-reviewer | #38 |
| T19 | Read, edit and remove drafts through commands | pr-reviewer | endpoint | T18, T3 | 8 | M | security-reviewer, concurrency-reviewer | #39 |
| T20 | Show reviews in the window | pr-reviewer | web | T19 | 9 | M | security-reviewer | #40 |
| T8 | Edit, remove and post in the window | pr-reviewer | web | T20 | 10 | M | security-reviewer, concurrency-reviewer | #12 |
| T10 | Propose and use lessons | pr-reviewer | job | T7 | 7 | M | security-reviewer, migration-reviewer | #13 |
| T21 | Scan, recover and auto-post in the core | pr-reviewer | job | T18, T19, T10 | 10 | M | security-reviewer, concurrency-reviewer | #44 |
| T9 | Show scanning in the window | pr-reviewer | web | T8, T21 | 11 | S | concurrency-reviewer | #14 |
| T12 | Add the eval set | pr-reviewer | docs | T10 | 8 | M | security-reviewer | #15 |
| T11 | Manage lessons in the window | pr-reviewer | web | T10 | 9 | S | security-reviewer | #16 |

Every task also gets the `verifier` and `code-reviewer`. Paths are from the repository root. Tasks citing diagram steps also get the `diagram-conformance-reviewer`. Environment is none everywhere because no compose service is involved: screenshots are taken by Playwright on the browser-rendered UI with Tauri IPC mocked. The core package is `pr-reviewer-core`.

```mermaid
flowchart LR
    T1 --> T2 & T4 & T5 & T6
    T2 --> T14 --> T15
    T14 & T4 & T6 --> T3
    T4 & T5 --> T13
    T15 & T4 & T5 & T6 & T13 --> T7
    T7 --> T18
    T18 & T3 --> T19 --> T20 --> T8
    T7 --> T10
    T19 & T10 --> T21
    T8 & T21 --> T9
    T10 --> T12
    T10 --> T11
```

## T1 — Scaffold the app and its CI

- **Goal:** an app that builds and opens an empty window, with every dependency and module declared so later tasks do not share files.
- **Requirements:** R1–R19 (foundation)
- **Diagram steps:** none
- **Skill:** none
- **Files:** `Cargo.toml`, `Cargo.lock`, `core/` (manifest, `lib.rs`, empty modules for every domain, port, usecase and adapter file later tasks fill), `src-tauri/`, `ui/` (with `playwright.config.ts` and `e2e/support/evidence.ts`), `CLAUDE.md`, `.github/workflows/ci.yml`, `.gitignore`
- **Done when:**
  - [ ] the window opens with a strict content security policy and no remote content
  - [ ] CI runs fmt, clippy, tests for the core on Linux, a shell build on macOS and the UI checks
  - [ ] `CLAUDE.md` states the layers and check commands
  - [ ] `ui/package.json` has `lint`, `format:check`, `typecheck`, `test`, `build` and `e2e`, and `e2e` writes screenshots to `E2E_EVIDENCE_DIR` with mocked IPC
  - [ ] `git status` is clean after a build and a test run
  - [ ] ports live in `core/src/platform/port`, and `domain/scoring.rs` and `platform/port/lesson_store.rs` are declared
  - [ ] `domain/related.rs`, `domain/checks.rs` and `usecase/gather_context.rs` are declared
- **Verify:** `npm --prefix ui ci`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/1-pr-reviewer-desktop-agent/evidence/T1}" npm --prefix ui run e2e`
- **Evidence:** `app-empty-window`
- **Environment:** none
- **Out of scope:** any behaviour, signed installers

## T2 — Model repositories, reviews and findings

- **Goal:** the domain types and state rules for reviews.
- **Requirements:** R9, R15, R19
- **Diagram steps:** none
- **Skill:** none
- **Files:** `core/src/domain/{repository,review,finding,pagination}.rs`
- **Done when:**
  - [ ] review state changes are methods that reject illegal transitions
  - [ ] queued is reached again only from running (restart, retry) or from failed (Review now)
  - [ ] the third transient failure fails the review
  - [ ] findings keep a severity and confirmed or rejected with a reason
  - [ ] a review carries its coverage record, usage, served models and GitHub ids
  - [ ] page size is clamped
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (shown by tests)
- **Environment:** none
- **Out of scope:** storage (T14, T15)

## T14 — Open the database and store settings and repositories

- **Goal:** the SQLite schema, the transaction port and the settings and repository stores.
- **Requirements:** R9
- **Diagram steps:** none
- **Skill:** none
- **Files:** `core/migrations/`, `core/build.rs`, `core/src/platform/port/store.rs`, `core/src/adapter/sqlite/{mod,repositories,settings}.rs`, `core/tests/`
- **Done when:**
  - [ ] a database with an unknown newer migration still opens
  - [ ] settings, repository pattern, auto-post and feedback mark are stored
  - [ ] the schema holds settings, repositories, reviews and findings, including the pull request title and the diff side of a finding
  - [ ] the repository list is paginated
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (shown by tests)
- **Environment:** none
- **Out of scope:** review and finding stores (T15), lesson tables (T10)

## T15 — Store reviews and findings

- **Goal:** the store that keeps one review per head.
- **Requirements:** R9, R15, R19
- **Diagram steps:** D2.2–D2.3
- **Skill:** none
- **Files:** `core/src/platform/port/store.rs`, `core/src/adapter/sqlite/{reviews,findings,mod}.rs`, `core/tests/`
- **Done when:**
  - [ ] a second insert for the same repository, number and head changes nothing
  - [ ] two claimers never get the same queued review
  - [ ] attempts, GitHub ids, served model and coverage are stored and read back
  - [ ] review and finding lists are paginated
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (shown by tests)
- **Environment:** none
- **Out of scope:** lesson tables (T10)

## T4 — Read pull requests and post reviews on GitHub

- **Goal:** a `CodeHost` adapter for listing, diffs, discussion, permissions, reactions and review creation.
- **Requirements:** R6, R7, R12
- **Diagram steps:** D2.1, D2.4, D4.6, D5.4
- **Skill:** none
- **Files:** `core/src/platform/port/code_host.rs`, `core/src/adapter/github/`
- **Done when:**
  - [ ] every list follows all pages
  - [ ] a review is always sent with `COMMENT` for the given commit
  - [ ] a token check reports accepted or rejected
  - [ ] 401, 403, 404, 422 and rate limits map to distinct errors, and no error text holds the token
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (adapter, tested against a stub server)
- **Environment:** none
- **Out of scope:** deciding what to post

## T5 — Read code from a bare git mirror

- **Goal:** a `CodeReader` that serves read, search and list at a given commit.
- **Requirements:** R3
- **Diagram steps:** D2.5, D2.9–D2.11
- **Skill:** none
- **Files:** `core/src/platform/port/code_reader.rs`, `core/src/adapter/gitmirror/`
- **Done when:**
  - [ ] hooks in the fetched repository never run and submodules are not fetched
  - [ ] `..`, absolute paths, symlinks and option-like arguments cannot read outside the commit
  - [ ] results are capped with a note that they were cut
  - [ ] the token is not left in the mirror's config or in process arguments
  - [ ] the base commit is fetched and readable as well as the head
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (adapter, tested on fixture repositories)
- **Environment:** none
- **Out of scope:** running builds or tests of the reviewed code

## T6 — Run a tool loop against the AI provider

- **Goal:** an `AiProvider` port, its `anthropic` crate adapter and the manual tool loop with a budget.
- **Requirements:** R4, R11
- **Diagram steps:** D2.9–D2.10, D2.12–D2.13, D3.4–D3.5
- **Skill:** none
- **Files:** `core/src/platform/port/ai_provider.rs`, `core/src/adapter/anthropic/`, `core/src/domain/budget.rs`, `core/src/usecase/agent_loop.rs`
- **Done when:**
  - [ ] every tool call gets a result, parallel calls in one message
  - [ ] a refusal or cut-off reply runs no tool
  - [ ] the loop stops at the turn limit and the token budget, counting cache tokens
  - [ ] history is append-only and the system prefix is cached
  - [ ] 429, 5xx and network errors are retried a capped number of times, a rejected key or bad request is not
  - [ ] the model that served a reply and the files the tools read are reported, including a fallback
  - [ ] a key check reports accepted or rejected
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (tested with the crate's mock transport)
- **Environment:** none
- **Out of scope:** the review prompts (T7)

## T3 — Save tokens and watch a repository

- **Goal:** the settings screen, the keychain adapter and adding a repository.
- **Requirements:** R1, R2
- **Diagram steps:** D1.1–D1.10
- **Skill:** none
- **Files:** `core/src/platform/port/secret_store.rs`, `core/src/adapter/keychain/`, `core/src/usecase/settings.rs`, `src-tauri/src/commands/settings.rs`, `src-tauri/src/lib.rs`, `ui/src/App.tsx`, `ui/src/settings/`, `ui/e2e/`
- **Done when:**
  - [ ] a rejected token stores nothing
  - [ ] no command returns a stored token
  - [ ] adding a repository says that code is sent to the AI provider
  - [ ] model, budget, daily limit, branch pattern and auto-post are editable, and tokens can be deleted
- **Verify:** `npm --prefix ui ci`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/1-pr-reviewer-desktop-agent/evidence/T3}" npm --prefix ui run e2e`
- **Evidence:** `settings-empty`, `settings-token-rejected`, `settings-token-saved`, `settings-repository-added`, `settings-preferences`
- **Environment:** none
- **Out of scope:** scanning

## T16 — Anchor and clean findings

- **Goal:** pure domain rules that filter, place and clean candidates.
- **Requirements:** R5, R6
- **Diagram steps:** none (prepares D2.19)
- **Skill:** none
- **Files:** `core/src/domain/anchoring.rs`, `core/src/domain/mod.rs`
- **Done when:**
  - [ ] a candidate without file, line and triggering scenario is dropped
  - [ ] a point already raised in the discussion is skipped (exact check)
  - [ ] findings outside changed lines go to the summary, and `@` mentions and remote images are stripped
  - [ ] a diff too large for one pass is split by file and anything left out is recorded
  - [ ] each finding carries one severity and at most three nits survive
  - [ ] a missing-change finding anchors to the changed line that makes the change necessary
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (pure rules or a scripted provider, shown in the window by T8)
- **Environment:** none
- **Out of scope:** lessons (T10), posting (T8)

## T17 — Hunt, disprove, write

- **Goal:** the passes that turn a diff into checked findings, without a database.
- **Requirements:** R4, R5, R6, R16, R17
- **Diagram steps:** D2.9–D2.18
- **Skill:** none
- **Files:** `core/src/usecase/prompts/`, `core/src/usecase/review_passes.rs`, `core/src/usecase/mod.rs`
- **Done when:**
  - [ ] each of the five lenses gets its own pass
  - [ ] a separate pass asks what should have changed and did not, and its candidates are disproved too
  - [ ] a candidate refuted by the disprove pass is dropped
  - [ ] every hunting pass receives the related code and matching checks
  - [ ] one token budget covers all passes
  - [ ] each comment states impact, trigger, fix and one severity, and unclear intent is a question
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (pure rules or a scripted provider, shown in the window by T8)
- **Environment:** none
- **Out of scope:** lessons (T10), posting (T8)

## T7 — Run a claimed review and record it

- **Goal:** the use case that runs a claimed review, handles failures and stores the result.
- **Requirements:** R11, R18, R19
- **Diagram steps:** D2.4–D2.7, D2.19, D3.2–D3.8
- **Skill:** none
- **Files:** `core/src/usecase/run_review.rs`, `core/src/usecase/mod.rs`
- **Done when:**
  - [ ] no transaction is open during a network call
  - [ ] a refusal, bad token, missing commit, invalid output, budget or time limit marks the review failed with reason and usage and posts nothing
  - [ ] a transient failure queues it again, and the third one fails it
  - [ ] rejected candidates and their reasons, files read and skipped, and checks applied are saved
  - [ ] a head that moved since queueing fails the review with a reason, and a shortened file list is recorded
  - [ ] the GitHub and git mirror calls retry with a capped backoff
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (pure rules or a scripted provider, shown in the window by T8)
- **Environment:** none
- **Out of scope:** lessons (T10), posting (T8)

## T13 — Gather related code and the user's checks

- **Goal:** give every review the unchanged code and the user's own rules that the diff does not show.
- **Requirements:** R16, R18
- **Diagram steps:** D2.5–D2.7
- **Skill:** none
- **Files:** `core/src/domain/related.rs`, `core/src/domain/checks.rs`, `core/src/usecase/gather_context.rs`, `README.md`
- **Done when:**
  - [ ] users of changed definitions, sibling and test files and other uses of changed literals are gathered at the head commit
  - [ ] names and literals come from removed and added lines, so a caller of a renamed or removed name is gathered
  - [ ] the size is capped and what was cut is listed
  - [ ] rules match by path pattern, come only from the base commit, and a missing or malformed file is noted and does not fail the review
  - [ ] the README shows the checks file format with an example
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (shown in the window by T8)
- **Environment:** none
- **Out of scope:** parsing each language, editing checks in the app

## T18 — Post a draft once

- **Goal:** the post use case.
- **Requirements:** R7, R9, R10
- **Diagram steps:** D4.1–D4.8
- **Skill:** none
- **Files:** `core/src/domain/{anchoring,finding}.rs`, `core/src/usecase/{post_review,run_review,mod}.rs`, `core/tests/`
- **Done when:**
  - [ ] two quick clicks, or a retry after a lost response, leave one review on GitHub
  - [ ] a moved head marks the draft stale
  - [ ] every posted body ends with the AI line
  - [ ] the GitHub review id is stored after a normal or recovered post, and every comment in that review counts as the app's own
  - [ ] a stranger's copy of the marker does not suppress posting
  - [ ] a rejected candidate is never in the posted body or line comments
  - [ ] a closing fence indented 1–3 spaces is recognised and a finding path is in a code span
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (shown by tests)
- **Environment:** none
- **Out of scope:** commands and screens

## T19 — Read, edit and remove drafts through commands

- **Goal:** list, edit, remove and post over IPC.
- **Requirements:** R8, R19
- **Diagram steps:** D4.1
- **Skill:** none
- **Files:** `core/src/platform/port/store.rs`, `core/src/adapter/sqlite/`, `core/src/usecase/{reviews,mod}.rs`, `src-tauri/src/`, `src-tauri/tests/`
- **Done when:**
  - [ ] reviews and findings are listed with pagination
  - [ ] a comment can be edited or removed, is cleaned, and is refused once the review is not a draft
  - [ ] posting is a command and nothing posts without it when auto-post is off
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`
- **Evidence:** none (shown by tests)
- **Environment:** none
- **Out of scope:** screens

## T20 — Show reviews in the window

- **Goal:** the read-only reviews screen.
- **Requirements:** R19
- **Diagram steps:** D4.1
- **Skill:** none
- **Files:** `ui/src/reviews/`, `ui/src/App.tsx`, `ui/src/settings/testing.ts`, `ui/e2e/`
- **Done when:**
  - [ ] each review shows severity on comments, files read and skipped, checks applied and rejected candidates with reasons
  - [ ] failed and stale reviews say why
- **Verify:** `npm --prefix ui ci`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/1-pr-reviewer-desktop-agent/evidence/T20}" npm --prefix ui run e2e`
- **Evidence:** `reviews-empty`, `review-failed`, `review-stale`, `review-coverage`
- **Environment:** none
- **Out of scope:** editing and posting (T8)

## T8 — Edit, remove and post in the window

- **Goal:** edit, remove and post drafts from the reviews screen.
- **Requirements:** R6, R8, R10
- **Diagram steps:** D4.1
- **Skill:** none
- **Files:** `ui/src/reviews/`, `ui/e2e/`
- **Done when:**
  - [ ] comments can be edited or removed before posting
  - [ ] posting from the window shows posted, stale or failed
- **Verify:** `npm --prefix ui ci`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/1-pr-reviewer-desktop-agent/evidence/T8}" npm --prefix ui run e2e`
- **Evidence:** `review-draft`, `review-posted`, `review-post-failed`
- **Environment:** none
- **Out of scope:** the timer (T9)

## T10 — Propose and use lessons

- **Goal:** turn feedback into proposed lessons and put accepted ones into later reviews.
- **Requirements:** R12, R13
- **Diagram steps:** D5.1–D5.10, D2.8
- **Skill:** none
- **Files:** `core/migrations/`, `core/src/domain/lesson.rs`, `core/src/platform/port/lesson_store.rs`, `core/src/adapter/sqlite/lessons.rs`, `core/src/usecase/learn.rs`, `core/src/usecase/lessons.rs`, `core/src/usecase/run_review.rs`, `core/src/platform/port/store.rs`, `core/src/adapter/sqlite/`, `core/src/usecase/review_passes.rs`, `core/src/usecase/prompts/`
- **Done when:**
  - [ ] feedback from accounts without write access and the app's own comments teach nothing
  - [ ] each lesson links its evidence, and the same feedback read twice proposes nothing new
  - [ ] the first run proposes lessons from the repository's `CLAUDE.md` and `README.md`
  - [ ] the user's own reply teaches a lesson, and a failed pass leaves the feedback mark
  - [ ] only accepted lessons enter the prompt, chosen by path and capped in size
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (shown in the window by T11)
- **Environment:** none
- **Out of scope:** the screen (T11)

## T21 — Scan, recover and auto-post in the core

- **Goal:** poll watched repositories, queue and run reviews, collect feedback and recover after a restart.
- **Requirements:** R2, R8, R9, R11, R12, R15
- **Diagram steps:** D2.1–D2.3, D3.1, D3.6, D3.9–D3.10, D5.1, D5.4
- **Skill:** none
- **Files:** `core/src/usecase/{scan,mod}.rs`, `core/src/platform/port/store.rs`, `core/src/adapter/sqlite/`, `core/tests/`, `src-tauri/src/`, `src-tauri/tests/`
- **Done when:**
  - [ ] overlapping ticks and a restart never review one head twice
  - [ ] `running` returns to `queued` and `posting` to `draft` at start
  - [ ] one repository failing does not stop the others
  - [ ] a matching branch queues, another does not, and a fork from someone without write access does not
  - [ ] each scan runs the learn pass, and a new repository gets the first one
  - [ ] auto-post on posts a fresh draft, a failed or restarted post stays a draft
  - [ ] a second app instance does not start
  - [ ] the daily limit stops queueing and a command reports it
  - [ ] a command queues a failed head again with its attempts reset and refuses anything else
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`
- **Evidence:** none (shown by tests)
- **Environment:** none
- **Out of scope:** screens (T9)

## T9 — Show scanning in the window

- **Goal:** show scan state, the daily limit and repository errors, and offer Review now.
- **Requirements:** R2, R11, R15
- **Diagram steps:** D3.9–D3.10
- **Skill:** none
- **Files:** `ui/src/reviews/`, `ui/e2e/`
- **Done when:**
  - [ ] the daily limit stops queueing and the window says so
  - [ ] "Review now" queues a failed head again with its attempts reset and is offered for nothing else
  - [ ] a repository error is shown for that repository only
- **Verify:** `npm --prefix ui ci`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/1-pr-reviewer-desktop-agent/evidence/T9}" npm --prefix ui run e2e`
- **Evidence:** `scan-running`, `scan-daily-limit`, `scan-repository-error`, `scan-review-now`
- **Environment:** none
- **Out of scope:** a background daemon

## T12 — Add the eval set

- **Goal:** measure whether a change to prompts or lessons finds more and invents less.
- **Requirements:** R14
- **Diagram steps:** D2.9–D2.18
- **Skill:** none
- **Files:** `eval/cases/`, `eval/recorded/`, `core/src/domain/scoring.rs`, `core/examples/eval.rs`, `eval/README.md`
- **Done when:**
  - [ ] eight cases each plant one edge-case bug across the five lenses, and two are clean
  - [ ] the command reports found, missed, false alarms and tokens per case
  - [ ] the README says the real run spends the user's tokens, and CI scores recorded results only
  - [ ] at least two cases plant a bug visible only in an unchanged file, and one a missing change
  - [ ] the report shows each comment's severity and whether it has a trigger and a fix
- **Verify:** `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --manifest-path Cargo.toml -p pr-reviewer-core --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml -p pr-reviewer-core`
- **Evidence:** none (a developer command, the paid run is manual)
- **Environment:** none
- **Out of scope:** automatic prompt tuning

## T11 — Manage lessons in the window

- **Goal:** accept, edit, retire and delete lessons.
- **Requirements:** R13
- **Diagram steps:** D5.9–D5.10
- **Skill:** none
- **Files:** `src-tauri/src/commands/knowledge.rs`, `src-tauri/src/lib.rs`, `ui/src/App.tsx`, `ui/src/lessons/`, `ui/e2e/`
- **Done when:**
  - [ ] proposed lessons show their evidence and are used only after accept
  - [ ] lists are paginated and lesson text renders as text
  - [ ] edit, retire and delete work, delete asks first, and a failed action says why
- **Verify:** `npm --prefix ui ci`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `cargo fmt --manifest-path Cargo.toml --all --check`, `cargo clippy --locked --manifest-path Cargo.toml --workspace --all-targets -- -D warnings`, `cargo test --locked --manifest-path Cargo.toml --workspace`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/1-pr-reviewer-desktop-agent/evidence/T11}" npm --prefix ui run e2e`
- **Evidence:** `lessons-empty`, `lessons-proposed`, `lessons-accepted`, `lessons-edit`, `lessons-retired`, `lessons-delete-confirm`, `lessons-action-failed`
- **Environment:** none
- **Out of scope:** sharing lessons between machines

## Change log

Changes after approval. Splitting a task or adding a fix task is recorded here; a change to a
requirement or a diagram needs a new approval through `/epic` and `/epic-run`.

- 2026-12-21: T2 split into T2, T14 and T15 because it did not fit one PR. No requirement or diagram changed. T14 also stores the pull request title and the diff side of a finding.
- 2026-12-21: T6 no longer cites D2.11, D3.2 or D3.3: they are GitHub and git calls outside its files, and T7 already cites all three. No requirement or diagram changed.
- 2026-12-21: T8, T9 and T10 also list the store port and SQLite adapter, because the store has no finding edit or removal and no lookup of reviews by status. No requirement or diagram changed.
- 2026-12-21: T7 split into T16, T17 and T7 (assumption A9) because it did not fit one PR. No requirement or diagram changed. T7 also records a moved head and a shortened file list, and retries the GitHub and git calls of D3.5.
- 2026-12-21: T3 merged with two diagram findings on D1 open, by the user's decision: delete token, save preferences, update repository and two failure branches are built but not drawn. No requirement or diagram changed.
- 2026-12-21: T16 merged with one known bypass open, by the user's decision: clean_text does not recognise a closing fence indented 1-3 spaces, so a mention or remote image after it stays live. It must be fixed before T8 posts. No requirement or diagram changed.
- 2026-12-21: T10 also lists the review passes and prompts, because lessons enter there. T8 must put a finding's path in a code span when posting. No requirement or diagram changed.
- 2026-12-22: T7 merges with one diagram finding open, by the user's decision: the head-moved failure is built and required by T7 but not drawn in D3.7. No requirement or diagram changed.
- 2026-12-22: T2-fix added at the user's request: the default review model becomes `claude-sonnet-5-5`, replacing the Opus default in assumption A1. No requirement or diagram changed.
- 2026-12-22: T10 merged with one diagram finding open, by the user's decision: the learned_feedback table, the mark move at D5.3 and the GitHub head read and fetch at D5.1 are built but not drawn. No requirement or diagram changed.
- 2026-12-22: T8 split into T18, T19, T20 and T8 (assumption A9) because it did not fit one PR. No requirement or diagram changed. T18 takes the fence fix and the path code span from the entries above.
- 2026-12-22: by the user's decision, T18 looks for an already posted review (D4.5) before the moved-head check (D4.4), so a recovered post is recorded even after a new commit. T18 merges with that diagram order finding open. No requirement or diagram changed.
- 2026-12-22: T18 merged with diagram findings open, by the user's decision: besides the D4.4/D4.5 order, the failed-read return to draft, the token account read and the early return or refusal at D4.2 are built but not drawn. No requirement or diagram changed.
- 2026-12-22: T19 merged with one diagram finding open, by the user's decision: editing and removing draft comments before D4.1 is built but not drawn. No requirement or diagram changed.
- 2026-12-22: at the user's request, work runs in parallel: T9 split into T21 (core and commands) and T9 (window), and T11 no longer waits for T9. T11 may run beside T20 and T21 although they share App.tsx or lib.rs; the later one merges the epic branch in. No requirement or diagram changed.
- 2026-12-22: T11 merged with two diagram findings open, by the user's decision: the lesson list read before D5.9 and the refused change at D5.10 are built but not drawn. No requirement or diagram changed.
- 2026-12-22: T21 merged with two diagram findings open, by the user's decision: Review now resets the recorded token usage (D3.10) and an unreadable repository is reported and skipped (D2.1). No requirement or diagram changed.
