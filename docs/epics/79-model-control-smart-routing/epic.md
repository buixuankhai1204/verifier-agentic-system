---
id: 79-model-control-smart-routing
title: Scan control, interval and complexity-based model choice
issue: 79
status: integrating
merge_policy: auto
services: [pr-reviewer]
approved_by: buixuankhai1204
approved_at: 2026-12-22T07:07:05Z
approved_spec_sha: 630131f1378a200477be6fca65d8ba371650ead5
---

# Scan control, interval and complexity-based model choice

## Problem

Jarvis scans every repository on a fixed five-minute timer that the user cannot change, pause or trigger by hand, and every review uses the one model saved in settings, whether the pull request is a typo fix or a rewrite of the auth layer. A user who wants to scan right now, scan less often, or spend more on risky pull requests and less on trivial ones cannot. Issue [#79](https://github.com/buixuankhai1204/verifier-agentic-system/issues/79).

## Outcome

The user chooses how often Jarvis scans (or pauses scanning), starts a scan on demand for all repositories or one, and can turn on smart model choice: each pull request is rated low, medium or high complexity and reviewed with the model the user set for that level. Each review shows its complexity and the model it ran on.

## Scope

- **In:** a saved scan interval and an automatic-scan switch that apply without a restart; a manual scan for all repositories or one, safe against overlapping the timer; a deterministic complexity rating from the changed files; one model per complexity level for the active provider; the rating and chosen model stored on the review and shown in the window; the settings and review screens for all of this; upgrade of existing installs.
- **Out:** per-repository provider, model or interval (a later epic); letting the model itself rate complexity (costs a call and is not repeatable); switching provider per complexity level or inside one review; fetching a provider's live model list (the suggested list plus free text stay); cron-style schedules; cost or price display; changing what a review finds or how it is scored.

## Requirements

| ID | Requirement | Proven by |
|---|---|---|
| R1 | WHEN the user saves a scan interval THE core SHALL persist it and THE scanner SHALL use it for its next wait without an app restart. | unit: preferences round trip; integration: a scheduler test with a short saved interval then a changed one waits the new length |
| R2 | IF the scan interval is below 1 or above 1440 minutes THEN THE core SHALL reject the save and change nothing. | unit: 0, 1441 and a valid value against the saved settings |
| R3 | WHILE automatic scanning is off THE scanner SHALL start no scheduled scan and SHALL still run queued reviews. | integration: scheduler with the switch off makes no scan call and still drains a queued review |
| R4 | WHEN the user starts a scan now THE core SHALL run one scan, including lessons, over all repositories or the chosen one, and SHALL queue reviews exactly as the scheduled scan does. | unit: scan-now with a mock host queues the same reviews as a scheduled scan for the same state |
| R5 | IF a scan is already running WHEN a scan is requested THEN THE core SHALL refuse the request with an already-scanning reason and SHALL start no second scan. | unit: two concurrent requests give one run and one refusal; the host is read once per repository |
| R6 | IF the GitHub token is missing or unreadable WHEN a scan is requested by hand THEN THE core SHALL return a reason that names the token and SHALL queue nothing. | unit: scan-now with no readable token returns the reason and the store holds no new review |
| R7 | IF every repository to be scanned is at its daily review limit WHEN a scan is requested by hand THEN THE core SHALL refuse with a daily-limit reason and queue nothing, and otherwise SHALL queue up to each repository's own limit. | unit: all repositories at the limit refused, one under the limit queues for it only |
| R8 | WHERE smart model choice is on THE core SHALL rate each pull request low, medium or high from its changed files and SHALL review it with the model saved for that level. | unit: a stub provider receives the low, medium and high model for three scripted diffs |
| R9 | THE complexity rating SHALL depend only on the changed files, so the same files always give the same level. | unit: table of file sets with expected levels, run twice, equal |
| R10 | WHERE smart model choice is off, or the model for the rated level is blank, THE core SHALL review with the standard model. | unit: routing off and a blank high model both call the standard model |
| R11 | WHEN a review is retried after a transient failure with the same active provider THE core SHALL reuse the level and model chosen on its first attempt, and IF the provider changed THEN THE core SHALL rate again with the new provider's models. | unit: a retry calls the same model although the files now rate differently, and after a provider change it calls the new provider's model for the new rating |
| R12 | WHEN the user saves routing preferences THE core SHALL persist the switch and the three models, and IF routing is on and a model is blank THEN THE core SHALL reject the save and change nothing. | unit: round trip, a blank-model rejection with routing on, and a save with blank models and routing off |
| R13 | WHEN the window shows a review THE window SHALL show its complexity level and the model it ran on, or neither for a review made before this epic or with routing off. | e2e: screenshots of a routed review and of an old review |
| R14 | WHEN the user opens settings THE window SHALL show the interval, the automatic-scan switch, the routing switch and the three models with the active provider's suggested models, and a scan-now control with idle, running, refused and failed states. | e2e: screenshots of each state with Tauri IPC mocked |
| R15 | WHEN an install that predates this epic opens its database THE core SHALL read a five-minute interval, automatic scanning on and routing off, so its behaviour is unchanged. | integration: a database from the earlier migrations only resolves to those defaults and an old review reads without complexity |
| R16 | IF the chosen repository of a manual scan is unknown THEN THE core SHALL refuse with a reason and queue nothing. | unit: an unknown id returns the reason and the store holds no new review |

## Constraints

- Clean Architecture per CLAUDE.md: the rating lives in `domain`, preferences and scan flows in `usecase`, no network or git call inside a transaction, wiring only in `src-tauri`.
- The window talks to the core through Tauri commands; there is no HTTP route or event. Commands return response types built by one mapper; lists stay paginated.
- Migrations are additive and an older app must open the newer database.
- Pull request content is untrusted: the rating reads paths and patch sizes only and never changes what the model is told. Tokens stay in the keychain and are not logged.
- No code comments.

## Assumptions

- A1: Smart model choice is off by default, so existing installs keep reviewing with the one saved model.
- A2: The rating is a fixed heuristic on changed-file count, changed lines counted from patches, and a risky-path list (migrations, auth, security, secrets, tokens, permissions, crypto), which raises the level by one. Thresholds are recorded in design.md and are constants, not settings.
- A3: There are three levels and three models: the existing standard model serves medium, and two new slots serve low and high. Slots hold free text with suggestions from the active provider, and are stored on the settings row, not per provider. Changing provider means saving models for it.
- A4: The interval is whole minutes from 1 to 1440, default 5. A saved change recomputes the next scan time from the last scan start, so a shorter interval or turning automatic scanning on after a long pause can make a scan due at once.
- A5: A manual scan obeys the daily review limit like a scheduled one. The existing per-review "review now" is unchanged.
- A6: A manual scan returns as soon as it has started or been refused. Progress and errors come from the existing scan status.
- A7: The chosen level, model and provider are stored on the review when an attempt picks them, in three nullable columns. A review made with routing off stores none and shows no badges.
- A8: The daily limit stays per repository, as the code has it. A manual scan across all repositories is refused only when every target is at its limit.
- A10: The last scan start is kept in memory, so after an app restart the first scan is due at once, as today.
- A9: The scan time the core records is the scan's start time, as the code does today.

## Open questions

- none
