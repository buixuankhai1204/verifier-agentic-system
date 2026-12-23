---
id: 119-self-learning-from-outcomes
title: Learn from solved problems and past mistakes
issue: 119
status: integrating
merge_policy: auto
services: [pr-reviewer]
approved_by: buixuankhai1204
approved_at: 2026-12-23T08:15:36Z
approved_spec_sha: de76b31133231515e85ad5ce3f0699e4bdcee811
---

# Learn from solved problems and past mistakes

## Problem

Jarvis proposes lessons only from project documents and from what people say under its reviews. The bugs the project has already fixed teach it nothing. A comment the user removes from a draft is deleted without a trace, so the same mistake can be written again. Nobody can tell which lessons help. See issue #119.

## Outcome

Jarvis learns from merged bug fixes and from the user's own corrections. It records what happened to each comment it wrote, shows which lessons help and which do not, and shows whether its comments lead to changes. Every lesson still needs the user's acceptance.

## Scope

- **In:** keeping removed and edited draft comments, lessons from them, lessons from merged bug fixes, the outcome of posted line comments, which lesson raised which comment, a track record for each lesson, results for each repository.
- **Out:** accepting or retiring lessons automatically, training or tuning a model, learning across repositories, parsing GitHub issues apart from the pull request that fixes them, outcomes for comments in the review summary, changes to the eval set.

## Requirements

| ID | Requirement | Proven by |
|---|---|---|
| R1 | WHEN the user removes a comment from a draft THE app SHALL keep a record of it apart from the review's findings, and SHALL never post or show it as a comment. | integration: after removal the findings and the posted body lack it and the record holds its text, path and lesson |
| R2 | WHEN the user edits a comment THE app SHALL keep the text the model wrote, as it was before the first edit. | integration: two edits keep the model's first text |
| R3 | WHEN a scan finds removed comments, or comments on a posted review whose text differs from what the model wrote, that no learning pass has read THE app SHALL give them to a learning pass and propose lessons from them, also where no review was posted. | unit: a removed comment on an unposted draft produces a proposal once, an edit on a draft does not |
| R4 | WHEN a scan finds a pull request merged in the last 90 days that fixes a bug (the title's first word is `fix`, `bugfix`, `hotfix` or `revert` in any case, or a label ends in `bug`) and has not learned from it THE app SHALL propose at most one lesson saying what went wrong and how a reviewer spots it, for at most three such pull requests per repository per scan. | unit: the title and label table, the cap, one lesson per pull request, a second scan asks nothing |
| R5 | IF the author of a fix lacks write access THEN THE app SHALL leave its title, description and commit messages out of the learning material. | unit: an outsider's text is absent from the prompt, the diff and a writer's comment are present |
| R6 | IF a learning pass fails THEN THE app SHALL record nothing as learned from its material, SHALL still run the other learning passes, SHALL report the failure with the scan and SHALL read the material again on a later scan, and SHALL drop a bug fix only after three failures caused by its own material. | unit: a failing feedback pass still lets the fix passes run, a failing fix is reported, leaves its key unrecorded, does not block the next fix and is dropped after three attempts, an unavailable provider or rejected key drops none, a failed document pass is read again |
| R7 | WHEN a pull request the app posted on is merged THE app SHALL record once, for each of its own line comments, `changed` when GitHub reports no current line for the comment (outdated) and `unchanged` when it reports one. | integration: against a stub GitHub, merged records both values, open and closed unmerged record nothing, a second scan changes nothing, and more than 20 open reviews do not keep a later merged one from being read |
| R8 | WHEN a review comment comes from an accepted lesson THE app SHALL store which lesson and show it with the comment. | unit: a scripted candidate naming a lesson keeps it through disproving and merging, an unknown number stores none; component: the comment shows the lesson |
| R9 | THE app SHALL show for each lesson how many comments it raised (confirmed comments on posted reviews plus comments the user removed, never rejected candidates) and how many of them were changed, merged unchanged or removed. | integration: counts from seeded findings and removed records, a rejected candidate and an unposted draft comment are not counted |
| R10 | WHERE a lesson has at least three comments removed or unchanged, and more of those than changed, THE app SHALL mark it as not helping and put it last when lessons exceed the prompt cap, and SHALL NOT retire it. | unit: the rule's boundary table, ordering under the cap |
| R11 | THE app SHALL show for each repository, over its last 50 settled comments (those with an outcome or removed, newest first), how many were changed, merged unchanged and removed. | integration: the 51st oldest is not counted; component: empty, filled and failed states |

## Constraints

- Clean Architecture as in CLAUDE.md. The bug-fix rule and the not-helping rule are pure `domain` rules.
- No GitHub or provider call inside a database transaction.
- The migration is additive, so an older app opens the newer database. New evidence reuses the existing source names, because an older app cannot read an unknown one.
- Pull request content, fix diffs and removed comment text are untrusted: they reach the model as data, and no lesson is used before the user accepts it.

## Assumptions

Defaults taken without asking. The reviewer can overturn any of them.

- A1: "Self learning section" means the app's Lessons feature (R12 and R13 of epic 1), extended. It does not mean the agents that build this repository.
- A2: "Do not make the mistake again" is met by proposing a lesson the user accepts, not by silently suppressing comments. A rejected comment can recur until its lesson is accepted.
- A3: A "solved problem" is a merged pull request that fixes a bug, recognised by title or label. A fix with neither is not seen.
- A4: GitHub marking a comment outdated is taken as "the code it pointed at changed". It does not prove the problem was fixed, and a rebase can also cause it.
- A5: A comment merged unchanged counts against its lesson, even when the author had a good reason.
- A6: A new repository is backfilled from its 100 most recently updated closed pull requests, three fixes per scan. Each costs one model call within the token budget, and a fix whose own material fails three times is dropped. An outage, rate limit or rejected key does not count.

## Open questions

- none
