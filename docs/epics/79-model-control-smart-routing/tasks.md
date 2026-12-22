# Tasks: Scan control, interval and complexity-based model choice

Epic: [epic.md](epic.md) · Design: [design.md](design.md)

## Plan

| ID | Title | Service | Kind | Depends on | Wave | Size | Reviewers | Issue |
|---|---|---|---|---|---|---|---|---|
| T1 | Add scan, routing and review columns | pr-reviewer | migration | — | 1 | M | — | #81 |
| T2 | Rate pull request complexity | pr-reviewer | feature | — | 1 | S | — | #82 |
| T3 | Save and read scan and routing preferences | pr-reviewer | feature | T1 | 2 | M | security-reviewer | #83 |
| T4 | Run the scheduled scan on the saved interval | pr-reviewer | job | T3 | 3 | M | concurrency-reviewer | #84 |
| T5 | Scan now from the core and the command | pr-reviewer | job | T4 | 4 | M | security-reviewer, concurrency-reviewer | #85 |
| T6 | Choose the review model by complexity | pr-reviewer | job | T1, T2, T3 | 3 | M | security-reviewer, concurrency-reviewer | #86 |
| T7 | Show scan control in settings | pr-reviewer | ui | T5 | 5 | M | — | #87 |
| T8 | Show routing in settings and on reviews | pr-reviewer | ui | T6, T7 | 6 | M | — | #88 |

Kinds: `migration`, `feature`, `adapter`, `job`, `ui`, `infra`, `docs`.
Every task also gets the `verifier` and `code-reviewer`, and the `diagram-conformance-reviewer`
when it cites diagram steps.

```mermaid
flowchart LR
    T1 --> T3
    T1 --> T6
    T2 --> T6
    T3 --> T4
    T3 --> T6
    T4 --> T5
    T5 --> T7
    T6 --> T8
    T7 --> T8
```

## T1 — Add scan, routing and review columns

- **Goal:** the domain, the store and the schema carry the scan interval, the switches, the two extra models and a review's level, model and provider, and an older database reads with unchanged behaviour.
- **Requirements:** R15
- **Diagram steps:** D5.1–D5.4
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/domain/{repository,review}.rs`, `core/src/adapter/sqlite/{settings,reviews}.rs`, `core/migrations/<ts>_add_scan_routing_columns.sql`, every `Settings { … }` and `Review` construction site and its tests (`core/src/usecase/*`, `core/tests/*`, `src-tauri/tests/*`, `core/examples/eval.rs`)
- **Done when:**
  - [ ] `Settings` has `scan_interval_minutes`, `auto_scan`, `smart_routing`, `model_low`, `model_high`, written and read with the other preferences
  - [ ] `Review` has optional `complexity`, `routed_model` and `routed_provider`, written by `update_review` and read back
  - [ ] a database created by the earlier migrations only opens and gives five minutes, automatic scan on, routing off, blank models, and an old review without level, model or provider
  - [ ] an unknown complexity string in the column returns a clean store error, not a panic
  - [ ] the whole workspace builds and passes
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (a migration and domain fields show no behaviour at run time)
- **Environment:** none
- **Out of scope:** validating or saving the new preferences (T3), using the fields (T4–T6)

## T2 — Rate pull request complexity

- **Goal:** a pure function rates changed files low, medium or high with the constants in the design.
- **Requirements:** R8, R9
- **Diagram steps:** D4.5
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/domain/{mod,complexity}.rs`
- **Done when:**
  - [ ] a table test covers each level, each threshold edge, a file without a patch, and a risky path raising one level but never above high
  - [ ] the same input gives the same level on repeated calls and regardless of file order
  - [ ] the domain file imports no framework
- **Verify:** `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked -p pr-reviewer-core complexity`
- **Evidence:** none (a pure rule with no run-time surface until T6)
- **Environment:** none
- **Out of scope:** reading files from GitHub, choosing a model, storing the level

## T3 — Save and read scan and routing preferences

- **Goal:** the user can save and read the interval, both switches and the three models, with validation, through the existing `preferences` and `save_preferences` commands, without breaking the current window.
- **Requirements:** R1, R2, R12
- **Diagram steps:** D1.1–D1.6
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/domain/repository.rs`, `core/src/usecase/settings.rs`, `src-tauri/src/commands/{settings,response,scanner}.rs`, `src-tauri/src/lib.rs`, `src-tauri/tests/settings_commands.rs`
- **Done when:**
  - [ ] an interval of 0 or 1441, or a blank low or high model while routing is on, is rejected and the stored settings are unchanged; blank models with routing off save
  - [ ] a valid save round trips every field through `save_preferences` and `preferences`
  - [ ] the new `save_preferences` arguments are optional and default to the saved values, so the current window still saves
  - [ ] responses are built by the one mapper
  - [ ] a shared wake handle is created in `lib.rs`, held by the settings and scan flows, and notified after a valid save; nothing waits on it until T4
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** `save_preferences ok`, `save_preferences rejected interval`, `save_preferences rejected blank model`, `preferences ok`
- **Environment:** none
- **Out of scope:** the scanner reading the values (T4), the window (T7, T8)

## T4 — Run the scheduled scan on the saved interval

- **Goal:** the scanner loop asks a `Schedule` usecase what to do each cycle, waits on a timer or a wake, never overlaps another scan, and the queue worker drains whatever the scan switch says.
- **Requirements:** R1, R3, R5
- **Diagram steps:** D1.7–D1.8, D2.1–D2.15, D7.1–D7.4
- **Skill:** testing
- **Tier:** hard
- **Files:** `core/src/usecase/{mod,schedule,scan}.rs`, `src-tauri/src/commands/scanner.rs`, `core/tests/scan.rs`, `src-tauri/tests/scan_commands.rs`
- **Done when:**
  - [ ] `Schedule` returns wait five minutes, wait until woken, wait until a time, or scan now, from settings, the last scan start and the clock, and unit tests drive it with a fake clock
  - [ ] a saved change moves the next scan time without a restart
  - [ ] with automatic scan off no scheduled scan starts and the queue worker still drains queued reviews
  - [ ] `ScanState` claims the scanning flag in one step, and a scan that finds it set returns already scanning without reading the host
  - [ ] a timer tick that meets a running scan waits to be woken by its end and does not loop busily
  - [ ] the claim is a drop guard, so a scan that panics or is cancelled clears the flag
  - [ ] the scheduled scan runs lessons per repository, as before
  - [ ] unreadable settings log and fall back to five minutes
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (a timer loop with no response of its own, proven by fake-clock tests and shown afterwards by the last scan time in `scan_status`)
- **Environment:** none
- **Out of scope:** the manual command (T5), the window (T7)

## T5 — Scan now from the core and the command

- **Goal:** the user can start one scan for all repositories or one, refused when one is running, when the repository is unknown, when every target is at its daily limit or when the token is unreadable.
- **Requirements:** R4, R5, R6, R7, R16
- **Diagram steps:** D3.1–D3.20
- **Skill:** testing
- **Tier:** hard
- **Files:** `core/src/usecase/scan.rs`, `src-tauri/src/commands/scanner.rs`, `src-tauri/src/lib.rs`, `core/tests/scan.rs`, `src-tauri/tests/scan_commands.rs`
- **Done when:**
  - [ ] `scan_now` with no id queues the same reviews, and runs the same lessons, as a scheduled scan for the same state; with an id, only that repository's
  - [ ] two concurrent requests give one started and one already-scanning refusal
  - [ ] a missing token returns a reason naming the token, queues nothing and clears the flag
  - [ ] when every target is at its daily limit the command refuses and queues nothing; with one target under its limit a multi-repository scan queues for that one only
  - [ ] an unknown repository id returns a clean reason and clears the flag
  - [ ] the command returns started before the scan finishes and wakes the queue worker and the loop when it ends
  - [ ] the command's response type lives in `scanner.rs`, so this task does not touch `response.rs`
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** `scan_now started`, `scan_now refused already scanning`, `scan_now failed token`, `scan_now refused daily limit`, `scan_now failed unknown repository`
- **Environment:** none
- **Out of scope:** the button and its states (T7)

## T6 — Choose the review model by complexity

- **Goal:** a review is rated after its files are read, runs on the model of its level when routing is on, and a retry reuses that choice while the provider is unchanged.
- **Requirements:** R8, R10, R11
- **Diagram steps:** D4.1–D4.10
- **Skill:** testing
- **Tier:** hard
- **Files:** `core/src/usecase/run_review.rs`, `core/src/domain/review.rs`, `src-tauri/src/commands/{reviews,response}.rs`, `src-tauri/tests/review_commands.rs`
- **Done when:**
  - [ ] with routing on a stub provider receives the low, medium or high model for three scripted diffs
  - [ ] with routing off, or a blank model for the level, it receives the standard model, and with routing off the review stores no level
  - [ ] level, model and provider are stored in one transaction and no network call runs inside it
  - [ ] a retry after a transient failure reuses the stored level and model even if the files now rate differently, and after a provider change it rates again with the new provider's models
  - [ ] a failed store of the level queues a retry
  - [ ] `list_reviews` carries `complexity` and `routed_model`
  - [ ] file paths and patches are used only for the rating and never change the prompt
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** `list_reviews ok routed`, `list_reviews ok unrouted`, `list_reviews ok routed after retry`, `list_reviews ok blank model fallback`; the failed-store retry has no response of its own and is proven by a unit test
- **Environment:** none
- **Out of scope:** the window (T8), lesson runs, which keep the standard model

## T7 — Show scan control in settings

- **Goal:** the settings screen edits the interval and the automatic-scan switch and offers scan now for all or one repository.
- **Requirements:** R14
- **Diagram steps:** D6.1–D6.12, D6.17–D6.18, D1.3, D3.4, D3.9, D3.12
- **Skill:** testing
- **Tier:** medium
- **Files:** `ui/src/settings/*`, `ui/e2e/*`
- **Done when:**
  - [ ] an interval field, a switch, and a scan now control with idle, running, refused and failed states
  - [ ] a rejected save shows its reason and keeps the form, and a failed command shows the shared error state with a retry
  - [ ] saves send the routing fields unchanged
  - [ ] loading, empty and error states follow the shared components
  - [ ] build, lint, format, typecheck, unit and e2e pass
- **Verify:** `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npm --prefix ui run e2e`
- **Evidence:** `settings-scan-idle`, `settings-scan-running`, `settings-scan-refused`, `settings-scan-failed`, `settings-interval-invalid`, `settings-error`
- **Environment:** none
- **Out of scope:** routing fields and review badges (T8)

## T8 — Show routing in settings and on reviews

- **Goal:** the user turns routing on and sets the three models, and each review shows its level and model.
- **Requirements:** R13, R14
- **Diagram steps:** D6.1–D6.4, D6.9–D6.18
- **Skill:** testing
- **Tier:** medium
- **Files:** `ui/src/settings/*`, `ui/src/reviews/*`, `ui/e2e/*`
- **Done when:**
  - [ ] a routing switch and three model fields with the active provider's suggestions, a blank model rejected with its reason
  - [ ] a review shows level and model badges, and none for a review without them
  - [ ] saves send the scan fields unchanged, and a failed command shows the shared error state
  - [ ] build, lint, format, typecheck, unit and e2e pass
- **Verify:** `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui run test`, `npm --prefix ui run e2e`
- **Evidence:** `settings-routing-on`, `settings-routing-blank-model`, `review-routed`, `review-unrouted`, `reviews-error`
- **Environment:** none
- **Out of scope:** scan control (T7), per-repository models

## Change log

Changes after approval. Splitting a task or adding a fix task is recorded here; a change to a
requirement or a diagram needs a new approval through `/epic` and `/epic-run`.
