# Tasks: Review comments point at the right place when a flow has many parts

Epic: [epic.md](epic.md) · Design: [design.md](design.md)

## Plan

| ID | Title | Service | Kind | Depends on | Wave | Size | Reviewers | Issue |
|---|---|---|---|---|---|---|---|---|
| T1 | Store the places of a finding | pr-reviewer | migration | — | 1 | M | security-reviewer | #100 |
| T2 | Score where a comment lands | pr-reviewer | feature | — | 1 | S | — | #101 |
| T3 | Add eval cases whose flow crosses many files | pr-reviewer | feature | T2 | 2 | M | — | #102 |
| T4 | Number diff lines and locate a quoted line | pr-reviewer | feature | — | 1 | S | security-reviewer | #103 |
| T5 | Check the places the model names | pr-reviewer | feature | T1, T3, T4 | 3 | M | security-reviewer | #104 |
| T6 | Anchor on the cause and keep the flow | pr-reviewer | feature | T2, T5 | 4 | M | security-reviewer | #105 |
| T7 | Give one problem one comment | pr-reviewer | feature | T6 | 5 | M | security-reviewer | #106 |
| T8 | Write the flow into the posted review | pr-reviewer | feature | T6 | 5 | S | security-reviewer | #107 |
| T9 | Show the flow with each finding | pr-reviewer | ui | T6 | 5 | M | — | #108 |

Kinds: `migration`, `feature`, `adapter`, `job`, `ui`, `infra`, `docs`.
Every task also gets the `verifier` and `code-reviewer`, and the `diagram-conformance-reviewer`
when it cites diagram steps.

```mermaid
flowchart LR
    T2 --> T3
    T1 --> T5
    T3 --> T5
    T4 --> T5
    T2 --> T6
    T5 --> T6
    T6 --> T7
    T6 --> T8
    T6 --> T9
```

## T1 — Store the places of a finding

- **Goal:** a finding carries a trail of places, stored in a new nullable column.
- **Requirements:** R9
- **Diagram steps:** D1.15, D4.3
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/domain/finding.rs`, `core/src/adapter/sqlite/findings.rs`, `core/migrations/<ts>_add_finding_trail.sql`, `core/src/usecase/run_review.rs`, `core/tests/{sqlite,post_review,reviews}.rs`, `src-tauri/tests/review_commands.rs`
- **Done when:**
  - [ ] `Finding` has a `trail` of role, path, line, side and checked
  - [ ] a trail is written and read back in order
  - [ ] a database from the earlier migrations opens and its findings read with an empty trail
  - [ ] a damaged trail value returns a clean store error
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (a column and a domain field show no behaviour at run time)
- **Environment:** none
- **Out of scope:** filling the trail (T6), showing it (T8, T9)

## T2 — Score where a comment lands

- **Goal:** the eval report tells a comment on the cause and a named fix apart from merely found.
- **Requirements:** R10
- **Diagram steps:** D5.5–D5.6
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/domain/scoring.rs`, `core/examples/eval.rs`, `eval/README.md`
- **Done when:**
  - [ ] `case.json` accepts optional `cause`, `fix` and `flow` places beside `planted`
  - [ ] a recorded comment may carry `trail`, and old recordings still load
  - [ ] on the cause means the comment line is in a `cause` place, names the fix means the comment line or a checked trail place is in a `fix` place
  - [ ] the report gives found, on the cause and names the fix, the last two only over cases that name such places
  - [ ] the sample recording scores to asserted numbers
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (a developer command, proven by the sample score test)
- **Environment:** none
- **Out of scope:** new cases (T3), filling `trail` from a real run (T6)

## T3 — Add eval cases whose flow crosses many files

- **Goal:** the set holds bugs that travel through at least four files.
- **Requirements:** R11
- **Diagram steps:** D5.2
- **Skill:** testing
- **Tier:** medium
- **Files:** `eval/cases/*`, `core/examples/eval.rs`, `eval/README.md`
- **Done when:**
  - [ ] three new planted cases, each a flow of four or more files with `cause`, `fix` and `flow` places, one of them a missing change
  - [ ] one new clean case of the same size
  - [ ] the case-set test asserts the counts, four or more distinct `flow` files that exist at the head, and four or more changed files in the clean case
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (eval data, proven by the case-set tests)
- **Environment:** none
- **Out of scope:** running the eval for real, which spends the user's tokens

## T4 — Number diff lines and locate a quoted line

- **Goal:** two pure rules number a patch and find a quoted line near a claimed number.
- **Requirements:** R1, R3
- **Diagram steps:** D1.1, D1.7
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/domain/{mod,placing}.rs`
- **Done when:**
  - [ ] `number_patch` marks every line with side and number across several hunks
  - [ ] `locate` returns the claimed line when it matches, else the nearest match within 50, the earlier on a tie, else nothing
  - [ ] a blank quote never matches, one with fewer than four letters or digits matches only at the claimed line
  - [ ] a `L12 - `, `R13 + ` or `R14   ` prefix in a quote is ignored
  - [ ] surrounding whitespace is ignored and the file imports no framework
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (pure rules with no run-time surface until T5)
- **Environment:** none
- **Out of scope:** calling them from the review passes (T5)

## T5 — Check the places the model names

- **Goal:** the passes send numbered diffs and turn each confirmation into a checked trail.
- **Requirements:** R1, R2, R3, R4, R12
- **Diagram steps:** D1.1–D1.11, D2.1–D2.5
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/usecase/{review_passes,prompts/review}.rs`, their tests, scripted replies in `core/examples/eval.rs` and `core/src/usecase/run_review.rs`
- **Done when:**
  - [ ] the diff in the material is numbered and the system prompt says how to read it
  - [ ] the verdict schema has `trail`, and a confirmation without one is rejected
  - [ ] at most eight places are kept and each path passes the repository path check
  - [ ] right-side places are checked against the file at the head, left-side places against the patch, and a correct unchanged line is not moved onto a changed twin
  - [ ] unreachable, rejected, missing commit and git failure fail the passes as `ReviewPassError::Mirror`; not found, not a file, link, binary and bad input only uncheck the place; tests cover missing commit and git failure
  - [ ] a debug log counts moved and unchecked places, without paths or text
  - [ ] the location is the first checked changed place by role order, else the first checked place, else the first place
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (internal to a review, proven with scripted replies)
- **Environment:** none
- **Out of scope:** choosing the anchor by role (T6), merging (T7)

## T6 — Anchor on the cause and keep the flow

- **Goal:** the comment line follows the role order and the trail reaches the stored finding.
- **Requirements:** R4, R5, R10
- **Diagram steps:** D1.14–D1.15, D2.5–D2.7, D5.4
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/domain/anchoring.rs`, `core/src/usecase/{review_passes,run_review}.rs`, `core/examples/eval.rs`
- **Done when:**
  - [ ] a table test covers the role order, an unchecked cause and no changed line
  - [ ] the fix place survives when the comment sits on the cause
  - [ ] an unchecked place never takes a line comment, even on a changed line
  - [ ] stored findings carry the trail, rejected ones an empty one
  - [ ] coverage notes the number of unchecked places
  - [ ] a real eval run records each comment's trail
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (a core-only change, proven by table and run tests)
- **Environment:** none
- **Out of scope:** rendering the flow (T8, T9)

## T7 — Give one problem one comment

- **Goal:** findings that share a checked place are joined by one further pass.
- **Requirements:** R7, R8
- **Diagram steps:** D3.1–D3.8
- **Skill:** testing
- **Tier:** medium
- **Files:** `core/src/usecase/{review_passes,prompts/review}.rs` and tests
- **Done when:**
  - [ ] no extra call when no places are shared
  - [ ] a group keeps the most severe finding, lowest id on a tie, with the other places added up to eight
  - [ ] the others are rejected as repeats
  - [ ] an unknown id in the answer is ignored
  - [ ] a provider error or unreadable answer keeps every finding
  - [ ] the pass counts against the review's token budget
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (internal to a review, proven with scripted replies)
- **Environment:** none
- **Out of scope:** merging with points already in the discussion

## T8 — Write the flow into the posted review

- **Goal:** posted line comments and summary entries list the places of the flow.
- **Requirements:** R4, R6
- **Diagram steps:** D4.8
- **Skill:** testing
- **Tier:** hard
- **Files:** `core/src/usecase/{post_review,run_review}.rs`, `core/src/domain/anchoring.rs`
- **Done when:**
  - [ ] two or more checked places give a numbered list of role, path and line, removed lines marked
  - [ ] one place or an empty trail renders as today
  - [ ] an unchecked location shows its path without a line
  - [ ] a hostile path cannot break out of the list and no quoted text appears
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`
- **Evidence:** none (posted text, asserted on the request a stub host receives)
- **Environment:** none
- **Out of scope:** the window (T9)

## T9 — Show the flow with each finding

- **Goal:** the findings response carries the trail and the review detail shows it.
- **Requirements:** R4, R9
- **Diagram steps:** D4.1–D4.4
- **Skill:** testing
- **Tier:** medium
- **Files:** `src-tauri/src/commands/response.rs` and `src-tauri/tests/review_commands.rs`, `ui/src/reviews/{api.ts,Comment.tsx,reviews.css}` and tests, `ui/e2e/reviews-detail.spec.ts`
- **Done when:**
  - [ ] the response mapper returns the trail
  - [ ] the detail lists role, path and line in order; an unchecked place is marked and shows no line number
  - [ ] a finding without a trail looks as before
  - [ ] an unchecked location shows no line number in the header
- **Verify:** `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `npm --prefix ui run build`, `npm --prefix ui run lint`, `npm --prefix ui run format:check`, `npm --prefix ui run typecheck`, `npm --prefix ui test`, `npm --prefix ui run e2e`
- **Evidence:** `finding-flow`, `finding-flow-unchecked`, `finding-without-flow`
- **Environment:** none
- **Out of scope:** editing places in the window

## Change log

Changes after approval. Splitting a task or adding a fix task is recorded here; a change to a
requirement or a diagram needs a new approval through `/epic` and `/epic-run`.

- T9 (PR 115) also changed `core/src/usecase/run_review.rs` and one line of
  `core/src/usecase/review_passes.rs`, outside its Files list, so a rejected candidate whose place
  nobody checked shows no line number (R4). No requirement or diagram changed.
- Run note: a `target` folder seeded from another worktree gave one verifier run 13 tests instead of
  431. Verifier runs after that used their own `CARGO_TARGET_DIR`; do the same at integration.
