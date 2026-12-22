---
id: 98-place-comments-across-long-flows
title: Review comments point at the right place when a flow has many parts
issue: 98
status: integrating
merge_policy: auto
services: [pr-reviewer]
approved_by: buixuankhai1204
approved_at: 2026-12-22T10:04:40Z
approved_spec_sha: dce79225c1ff8eb1b48b03ffd39de6161147a975
---

# Review comments point at the right place when a flow has many parts

## Problem

When a change travels through many files, a comment can land in the wrong place or name only one end of the problem. The model counts line numbers itself from raw hunk headers and nothing checks them. A finding holds one place, and when the cause is on a changed line the place where the fix is missing is thrown away. The eval set cannot see any of this, because it counts a comment on any planted line as found. See issue #98.

## Outcome

Every line a comment names was checked against the code. The comment sits on the changed line that causes the problem, lists the other parts of the flow including where to fix it, and one problem gets one comment. The eval set reports how often that happens.

## Scope

- **In:** numbered diff lines in prompts, a checked trail for each finding, anchoring on the cause, one comment per problem, the flow in posted text and in the window, placement scores and multi-part eval cases.
- **Out:** parsing languages or building call graphs, deeper related-code gathering, a retry turn that asks the model to correct a place, multi-line comments, changes to lessons, scanning or model routing.

## Requirements

| ID | Requirement | Proven by |
|---|---|---|
| R1 | WHEN a review sends a diff to the model THE app SHALL prefix every diff line with its side and line number. | unit: a patch with several hunks, removed and added lines is numbered exactly |
| R2 | WHEN the disprove pass confirms a candidate THE app SHALL require a trail of one or more places, each with a role (`cause`, `through`, `breaks`, `fix`), path, line, side and the text of the line, and SHALL keep at most eight. | unit: a confirmation without a trail is rejected, a ninth place is cut |
| R3 | WHEN the text of a place is at another line within 50 lines of the claimed one THE app SHALL move the place to the nearest matching line, the earlier one on a tie, and SHALL accept text with fewer than four letters or digits only at the claimed line. | unit: wrong numbers are corrected on both sides, a lone brace does not move, a correct unchanged line is not pulled onto a changed twin |
| R4 | IF the text of a place is not found, or its file cannot be read as a file at the head, THEN THE app SHALL mark the place unchecked, put no line comment on it, show no line number for it and record how many places were unchecked. | unit: an invented line yields no line comment and a coverage note |
| R5 | THE app SHALL anchor a comment on the first checked changed line in the order `cause`, `fix`, `breaks`, `through`, and SHALL put the finding in the review summary when there is none. | unit: table over the role orders and the no-changed-line case |
| R6 | WHERE a finding has more than one checked place THE app SHALL list the checked ones, in the order of the flow, with role, path and line under the posted comment or summary entry, written by the app, never including the quoted text. | unit: the posted body and the summary carry the list, no unchecked place and no quote |
| R7 | WHEN two or more confirmed findings of a review share a checked place THE app SHALL ask one further pass which are the same problem, keep one of each and add to it the places of the others. | unit: two chunks reporting one cause give one comment naming both fix places |
| R8 | IF the provider fails that pass or its answer cannot be read THEN THE app SHALL keep every finding and finish the review. | unit: a provider error and unreadable output leave all findings |
| R9 | THE app SHALL store each finding's places and show them with the draft, and SHALL show findings stored before this change as before. | integration: an older database opens and reads; component: a finding with and without a flow |
| R10 | THE eval command SHALL report, apart from found and missed, how many found bugs have the comment line in a `cause` place, and how many have the comment line or a checked place of the trail in a `fix` place. | unit: scoring on recorded results |
| R11 | THE eval set SHALL carry at least three bugs whose flow passes through four or more files and one clean change of that size. | unit: three planted cases list four or more distinct `flow` files that exist at the head, one clean case changes four or more files |
| R12 | IF reading the repository fails while places are checked (unreachable, rejected, missing commit or git failure) THEN THE app SHALL treat the review as failed for now, post nothing and keep no findings. | unit: a missing commit and a git failure fail the passes |

## Constraints

- Clean Architecture as in CLAUDE.md. Place matching and line numbering are pure `domain` rules.
- Reading files to check places happens outside any database transaction.
- The migration only adds a nullable column, so an older app opens the newer database.
- Pull request content is untrusted: quoted line text is used to match and is never stored or posted.

## Assumptions

Defaults taken without asking. The reviewer can overturn any of them.

- A1: "Our comment" means the app's review comments, and "too many parts" means a flow that crosses many files or layers.
- A2: "Harness engineer" means the model proposes and code verifies, with a measurement before and after.
- A3: The main comment goes on the cause, because that is what the author changed. The fix place is named in the comment.
- A4: A place that cannot be checked is demoted to the summary, not dropped, so a real bug is not lost to a bad quote.
- A5: Whether placement got better is judged by the user running the eval for real before and after, which spends tokens. CI proves the mechanics with scripted replies only.
- A6: The merge pass runs only when findings share a place, so most reviews make no extra call.

## Open questions

- none
