# Tasks: Polished agentic UI and multi-provider AI

Epic: [epic.md](epic.md) · Design: [design.md](design.md)

## Plan

| ID | Title | Service | Kind | Depends on | Wave | Size | Reviewers | Issue |
|---|---|---|---|---|---|---|---|---|
| T1 | Add provider kinds, per-provider keys and the settings column | pr-reviewer | migration | — | 1 | M | migration-reviewer, security-reviewer | #54 |
| T2 | Add the OpenAI adapter | pr-reviewer | adapter | — | 1 | M | security-reviewer | #55 |
| T3 | Add the Gemini adapter | pr-reviewer | adapter | T2 | 2 | M | security-reviewer | #56 |
| T4 | Build the design system and app shell | pr-reviewer | ui | — | 1 | M | — | #57 |
| T5 | Choose and save providers, keys and preferences | pr-reviewer | feature | T1, T2, T3, T7 | 3 | L | security-reviewer | #58 |
| T6 | Run reviews, lessons and scans on the pinned provider | pr-reviewer | job | T5 | 4 | M | security-reviewer, concurrency-reviewer | #59 |
| T7 | Store review steps | pr-reviewer | migration | T1 | 2 | S | migration-reviewer | #60 |
| T8 | Record the agent's steps and list them | pr-reviewer | job | T6, T7 | 5 | M | security-reviewer, concurrency-reviewer | #61 |
| T9 | Set up providers and onboard in the window | pr-reviewer | ui | T4, T5 | 4 | M | security-reviewer | #62 |
| T10 | Rebuild the reviews list with status filter | pr-reviewer | ui | T8, T9 | 6 | M | — | #63 |
| T11 | Show a review with findings, filter and timeline | pr-reviewer | ui | T6, T8, T10 | 7 | M | security-reviewer | #64 |
| T12 | Bring lessons and settings into the shell | pr-reviewer | ui | T9, T11 | 8 | S | — | #65 |

Every task also gets the `verifier` and `code-reviewer`. Tasks citing diagram steps also get the `diagram-conformance-reviewer`. Environment is none everywhere because no service is involved: screenshots come from Playwright on the browser-rendered UI with Tauri IPC mocked. The core package is `pr-reviewer-core`. Tasks that share files are chained so that no two tasks of one wave edit the same file; `ui/e2e/support/*` mocks are owned by the task that is running in each wave.

```mermaid
flowchart LR
    T2 --> T3
    T1 --> T7
    T1 & T2 & T3 & T7 --> T5
    T5 --> T6
    T6 & T7 --> T8
    T4 & T5 --> T9
    T8 & T9 --> T10
    T6 & T8 & T10 --> T11
    T9 & T11 --> T12
```

## T1 — Add provider kinds, per-provider keys and the settings column

- **Goal:** the domain knows the three providers, keys are stored per provider, settings carry the provider, and old installs resolve to Anthropic.
- **Requirements:** R1, R4, R6
- **Diagram steps:** D3.1–D3.6
- **Skill:** testing
- **Files:** `core/src/domain/{mod,provider,repository}.rs`, `core/src/platform/port/secret_store.rs`, `core/src/adapter/keychain/mod.rs`, `core/src/adapter/sqlite/{mod,settings}.rs`, `core/migrations/<ts>_add_settings_provider.sql`, every `SecretKind::AiKey` and `Settings { … }` site (`core/src/usecase/{settings,run_review,learn,scan}.rs` and their tests, `core/tests/{sqlite,scan,keychain}.rs`, `core/examples/eval.rs`, `src-tauri/src/commands/settings.rs`, `src-tauri/tests/{settings_commands,scan_commands}.rs`)
- **Done when:**
  - [ ] `ProviderKind` has Anthropic, OpenAi and Gemini with display name, keychain entry, default model and suggested models
  - [ ] `SecretKind::AiKey` carries the provider; every existing site passes Anthropic and the whole workspace builds and passes
  - [ ] the Anthropic entry name is unchanged; the others use `openai-api-key` and `gemini-api-key`
  - [ ] `Settings` has `provider`, read and written with the other preferences
  - [ ] an integration test opens a database created with the earlier migrations only, plus the old keychain entry, and gets Anthropic with the key found
  - [ ] an unknown provider string in the column returns a clean store error, not a panic
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (a migration and domain types show no behaviour at run time)
- **Environment:** none
- **Out of scope:** choosing the provider in use cases (T5, T6), new commands

## T2 — Add the OpenAI adapter

- **Goal:** `OpenAiProvider` implements `AiProvider` over Chat Completions.
- **Requirements:** R7, R8, R16
- **Diagram steps:** D2.6–D2.7
- **Skill:** testing
- **Files:** `core/src/adapter/openai/{mod,wire,failure}.rs`, `core/src/adapter/mod.rs`, `core/tests/openai.rs`, `CLAUDE.md` (adapter list)
- **Done when:**
  - [ ] a scripted tool loop against a stub server returns replies with tool calls, tool results round trip, and the structured output parses
  - [ ] 401 or 403, 429 with retry-after, 5xx, network failure, `content_filter` and `length` map to the same `AiError` and `StopReason` as Anthropic
  - [ ] the key goes only in the authorization header to the fixed OpenAI host and redirects are refused
  - [ ] a stub that echoes the key in its error body yields an error whose text does not contain it
  - [ ] `check_key` lists models and returns accepted or the rejection reason
  - [ ] `CLAUDE.md` lists `openai` among the adapters
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (shown by integration tests against a stub server)
- **Environment:** none
- **Out of scope:** registration and commands (T5), custom base URLs

## T3 — Add the Gemini adapter

- **Goal:** `GeminiProvider` implements `AiProvider` over `generateContent`, including the final structured-output call.
- **Requirements:** R7, R8, R16
- **Diagram steps:** D2.6–D2.7, D2.11–D2.12
- **Skill:** testing
- **Files:** `core/src/adapter/gemini/{mod,wire,failure}.rs`, `core/src/adapter/mod.rs`, `core/tests/gemini.rs`, `CLAUDE.md` (adapter list)
- **Done when:**
  - [ ] a scripted tool loop against a stub server returns function calls, `functionResponse` parts round trip, and a final call yields the structured output
  - [ ] `PERMISSION_DENIED`, `RESOURCE_EXHAUSTED`, 5xx, network failure, a safety block and `MAX_TOKENS` map to the same `AiError` and `StopReason` as Anthropic, including when they arrive on the final call
  - [ ] the key goes only in the `x-goog-api-key` header to the fixed Google host and redirects are refused
  - [ ] a stub that echoes the key in its error body yields an error whose text does not contain it
  - [ ] `check_key` lists models and returns accepted or the rejection reason
  - [ ] `CLAUDE.md` lists `gemini` among the adapters
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (shown by integration tests against a stub server)
- **Environment:** none
- **Out of scope:** registration and commands (T5)

## T4 — Build the design system and app shell

- **Goal:** tokens, primitives and a shell with navigation so views stop stacking on one page.
- **Requirements:** R11, R13, R18
- **Diagram steps:** D4.5–D4.6, D5.1
- **Skill:** none
- **Files:** `ui/src/tokens.css`, `ui/src/ui/*` (button, field, chip, card, skeleton, empty state, error with retry, toast; `Status.tsx` and `useLoaded.ts` move here), the importers `ui/src/lessons/{LessonList,LessonRow,LessonsScreen}.tsx`, `ui/src/reviews/{ReviewCard,Comment,Scanning,Reviews}.tsx` and `ui/src/settings/{Tokens,PreferencesForm,Repositories}.tsx`, `ui/src/shell/*`, `ui/src/App.tsx`, `ui/src/App.test.tsx`, `ui/e2e/{app,settings,lessons,reviews}.spec.ts`, `ui/e2e/support/*`, `ui/e2e/shell.spec.ts`
- **Done when:**
  - [ ] Reviews is the default view; Lessons and Settings open from the navigation by click and keyboard, with the current view marked
  - [ ] the primitives have visible focus, labelled controls and contrast that holds in light and dark
  - [ ] skeleton, empty state and error with Retry are shared components with tests; `Status` and `useLoaded` are reused, not duplicated
  - [ ] each existing unit and e2e test passes, updated to open its view through the navigation; screen contents are unchanged
- **Verify:** `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/51-multi-provider-agentic-ui/evidence/T4}" npm --prefix ui run e2e`
- **Evidence:** `shell-light`, `shell-dark`, `shared-states`
- **Environment:** none
- **Out of scope:** redesigning the screens themselves (T9–T12)

## T5 — Choose and save providers, keys and preferences

- **Goal:** the core lists providers and saves keys and preferences per provider, behind additive commands.
- **Requirements:** R1, R2, R3, R4, R16
- **Diagram steps:** D1.1–D1.15
- **Skill:** testing
- **Files:** `core/src/platform/port/{mod,ai_providers}.rs`, `core/src/usecase/settings.rs`, `src-tauri/src/commands/{settings,mod,response}.rs`, `src-tauri/src/lib.rs`, `src-tauri/tests/settings_commands.rs`, `ui/src/settings/api.ts` (additive types only)
- **Done when:**
  - [ ] the `AiProviders` registry returns the adapter for a kind and is built from the three adapters in the composition root
  - [ ] `SaveToken` checks the key with the chosen provider and stores it under that provider's entry only after acceptance; rejected, unreachable and keychain-failure cases store nothing and the text excludes the key
  - [ ] `SavePreferences` takes provider and model and rejects invalid input; `ReadSavedTokens` and `DeleteToken` work per provider; an `ai_providers` use case lists the three with key-saved flags
  - [ ] commands `ai_providers`, `save_token`, `delete_token`, `saved_tokens`, `preferences` and `save_preferences` follow the design; a missing provider means Anthropic, so the current UI keeps working unchanged
  - [ ] no response contains a token
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`
- **Evidence:** none (Tauri commands have no HTTP route; T9 shows their effect)
- **Environment:** none
- **Out of scope:** pinning the provider in runs (T6), screens

## T6 — Run reviews, lessons and scans on the pinned provider

- **Goal:** each run uses the provider chosen in settings and names it in failures.
- **Requirements:** R4, R5, R16, R17
- **Diagram steps:** D2.1–D2.4, D2.7, D2.12
- **Skill:** testing
- **Files:** `core/src/usecase/{run_review,learn,scan,review_passes}.rs`, `core/src/usecase/learn/tests.rs`, `src-tauri/src/{lib,commands/scanner}.rs`, `src-tauri/tests/scan_commands.rs`, `core/tests/scan.rs`, `core/examples/eval.rs`
- **Done when:**
  - [ ] a run reads provider and model once when it loads the review and uses that provider for every call of the run, lessons included
  - [ ] with no readable key for the active provider the review fails with a reason naming the provider and no provider is called
  - [ ] a terminal provider failure reason contains the provider's display name
  - [ ] `Scan::hidden` redacts the active provider's key, and an error from a failing provider call never contains that provider's key, in the stored reason, logs or command responses
  - [ ] changing the provider while a run is in progress does not change the provider of that run
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (shown by use case tests with mocked ports; T11 shows the failed review)
- **Environment:** none
- **Out of scope:** recording steps (T8)

## T7 — Store review steps

- **Goal:** a table and store methods for the steps of a review.
- **Requirements:** R9, R10
- **Diagram steps:** D2.2, D2.9–D2.10
- **Skill:** testing
- **Files:** `core/migrations/<ts>_create_review_steps.sql`, `core/src/domain/{mod,review_step}.rs`, `core/src/platform/port/{mod,step_log}.rs`, `core/src/adapter/sqlite/{mod,steps}.rs`, `core/tests/sqlite.rs`
- **Done when:**
  - [ ] a step has an id, review id, position, tool, target and outcome
  - [ ] every `StepLog` method takes the caller's transaction; inserting assigns the position as count plus one, and two concurrent inserts for one review get distinct positions
  - [ ] the 501st step for a review is not stored
  - [ ] a page of steps comes back in position order with a clamped page size and a `truncated` flag
  - [ ] deleting a review's steps can run inside a caller's transaction
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (storage shows no behaviour at run time)
- **Environment:** none
- **Out of scope:** recording from the loop and the command (T8)

## T8 — Record the agent's steps and list them

- **Goal:** each tool call in a review leaves a step, and the window can read them.
- **Requirements:** R9, R10
- **Diagram steps:** D2.2, D2.8–D2.10, D5.10–D5.11
- **Skill:** testing
- **Files:** `core/src/usecase/{review_passes,run_review,reviews}.rs` and their tests, `src-tauri/src/commands/{reviews,mod,response}.rs`, `src-tauri/tests/review_commands.rs`, `ui/src/reviews/api.ts` (additive)
- **Done when:**
  - [ ] the tool wrapper used by the passes writes one step per tool call after it ran, with the tool, a length-capped target and ok or error; each in its own short transaction begun through the transactor, positions staying continuous across lens and chunk passes
  - [ ] no step holds tool output or model text
  - [ ] the run-start transaction deletes the review's earlier steps, so a retry and a restart leave no stale or colliding steps
  - [ ] a failing step insert or the 500 cap is logged and does not fail the review
  - [ ] `list_review_steps` is paginated, returns `truncated`, and rejects an unknown review id with a clean error
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`
- **Evidence:** none (Tauri commands have no HTTP route; T11 shows the timeline)
- **Environment:** none
- **Out of scope:** screens

## T9 — Set up providers and onboard in the window

- **Goal:** a first-run checklist and a provider screen where the user picks a provider, model and key.
- **Requirements:** R2, R3, R4, R12
- **Diagram steps:** D1.1–D1.15, D4.1–D4.4
- **Skill:** none
- **Files:** `ui/src/onboarding/*`, `ui/src/settings/api.ts`, `ui/src/settings/{Providers,Tokens,PreferencesForm,SettingsScreen}.tsx`, `ui/src/settings/*.test.tsx`, `ui/src/App.tsx`, `ui/e2e/support/settings.ts`, `ui/e2e/{onboarding,settings}.spec.ts`
- **Done when:**
  - [ ] with nothing saved the checklist shows provider and key, GitHub token and repository as open steps; each closes when done and links to its field
  - [ ] the provider screen lists the three providers with key state, a model field pre-filled with the default, and a Test and save action
  - [ ] a rejected or unreachable key shows the reason and no key is echoed; switching provider pre-fills that provider's default model
  - [ ] a failing providers read shows an error with Retry
  - [ ] the token and preference tests and `settings.spec.ts` are updated to the new screens
- **Verify:** `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/51-multi-provider-agentic-ui/evidence/T9}" npm --prefix ui run e2e`
- **Evidence:** `onboarding-empty`, `onboarding-partial`, `onboarding-complete`, `providers-openai-selected`, `providers-key-saved`, `providers-key-rejected`, `providers-unreachable`, `providers-store-failed`, `preferences-invalid`, `providers-loading`, `providers-error`
- **Environment:** none
- **Out of scope:** reviews and lessons screens

## T10 — Rebuild the reviews list with status filter

- **Goal:** a reviews list that reads like an agent's work queue.
- **Requirements:** R13, R14
- **Diagram steps:** D5.1–D5.6
- **Skill:** none
- **Files:** `ui/src/reviews/{Reviews,ReviewCard,Scanning}.tsx`, `ui/src/reviews/{api.ts,reviews.css}`, `ui/src/reviews/*.test.tsx`, `core/src/usecase/reviews.rs`, `src-tauri/src/commands/reviews.rs`, `src-tauri/tests/review_commands.rs`, `ui/e2e/support/reviews.ts`, `ui/e2e/reviews.spec.ts`
- **Done when:**
  - [ ] `list_reviews` takes an optional status and returns the repository name and created time with each review; a status filter returns that status across pages
  - [ ] the list shows status chips, repository, pull request number and age, a status filter and a count
  - [ ] loading, empty with the next action, and error with Retry states exist for the list
  - [ ] existing edit, remove and post behaviour is unchanged
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/51-multi-provider-agentic-ui/evidence/T10}" npm --prefix ui run e2e`
- **Evidence:** `reviews-list`, `reviews-filtered`, `reviews-loading`, `reviews-empty`, `reviews-error`
- **Environment:** none
- **Out of scope:** the open review (T11)

## T11 — Show a review with findings, filter and timeline

- **Goal:** the open review shows findings with a severity filter and the agent's steps.
- **Requirements:** R5, R10, R13, R15, R17, R19
- **Diagram steps:** D5.7–D5.15
- **Skill:** none
- **Files:** `ui/src/reviews/{ReviewDetail,Findings,Timeline,Comment}.tsx`, `ui/src/reviews/reviews.css`, `ui/src/reviews/*.test.tsx`, `ui/e2e/support/reviews.ts`, `ui/e2e/reviews-detail.spec.ts`
- **Done when:**
  - [ ] the detail shows the summary, findings with a severity chip and path and line, a severity filter with a count, and the step timeline
  - [ ] the timeline loads more steps on request, says when it was truncated, polls while the review runs and shows a running indicator
  - [ ] findings and steps each have loading, empty and error with Retry states, independent of each other
  - [ ] a failed review shows its reason, including the provider's name
  - [ ] step text is rendered as text, never as markup
- **Verify:** `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/51-multi-provider-agentic-ui/evidence/T11}" npm --prefix ui run e2e`
- **Evidence:** `review-detail-timeline`, `review-detail-running`, `review-findings-filtered`, `review-findings-loading`, `review-findings-empty`, `review-findings-error`, `review-steps-truncated`, `review-steps-loading`, `review-steps-empty`, `review-steps-error`, `review-failed-provider`
- **Environment:** none
- **Out of scope:** posting changes

## T12 — Bring lessons and settings into the shell

- **Goal:** the remaining screens use the primitives and the shared states.
- **Requirements:** R11, R13, R18
- **Diagram steps:** D4.5–D4.6
- **Skill:** none
- **Files:** `ui/src/lessons/*`, `ui/src/settings/Repositories.tsx`, `ui/src/settings/settings.css`, `ui/e2e/support/lessons.ts`, `ui/e2e/{lessons,settings}.spec.ts`
- **Done when:**
  - [ ] lessons and repositories use the shared card, chip, button, skeleton, empty and error components
  - [ ] each list shows loading, empty with next action, and error with Retry
  - [ ] screens hold in light and dark with visible focus and no horizontal scroll at 900 px wide
  - [ ] existing behaviour and tests keep passing
- **Verify:** `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npx --prefix ui playwright install chromium`, `E2E_EVIDENCE_DIR="${E2E_EVIDENCE_DIR:-$PWD/docs/epics/51-multi-provider-agentic-ui/evidence/T12}" npm --prefix ui run e2e`
- **Evidence:** `lessons-loading`, `lessons-empty`, `lessons-error`, `lessons-list-dark`, `repositories-loading`, `repositories-empty`, `repositories-error`, `settings-light`
- **Environment:** none
- **Out of scope:** new features

## Change log

Changes after approval. Splitting a task or adding a fix task is recorded here; a change to a
requirement or a diagram needs a new approval through `/epic` and `/epic-run`.
