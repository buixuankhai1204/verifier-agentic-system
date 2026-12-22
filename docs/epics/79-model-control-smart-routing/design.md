# Design: Scan control, interval and complexity-based model choice

Epic: [epic.md](epic.md) · Tasks: [tasks.md](tasks.md)

## Overview

Preferences already hold provider, model, token budget and daily limit in one `settings` row. This epic adds five columns to it (scan interval, automatic-scan switch, routing switch, a low-level model and a high-level model) and three nullable columns to `reviews` (complexity, routed model and provider). A pure `domain` function rates a pull request from its changed files. `RunReview` calls it once, after it has read the files and before it builds the request, and stores the result on the review so a retry reuses it. A `Schedule` usecase decides each cycle, from the saved interval and switch, whether to wait or scan, and the loop in `src-tauri` only waits on a timer or a wake signal that saving preferences and finished scans send. `Scan` gets a single-flight guard so the timer and a manual scan cannot overlap, and a `scan_now` command starts one on demand. No HTTP route or event topic is involved; the window talks to the core through Tauri commands.

## Sequence diagrams

### D1 — Save scan and routing preferences

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core
    participant SCH as scanner loop
    participant ADB as app DB

    U->>UI: set interval, automatic scan, routing and the three models
    UI->>APP: save preferences
    alt interval outside 1 to 1440 or routing on with a blank model
        APP-->>UI: reason, nothing changed
    else valid
        APP->>ADB: txn: update settings(interval, auto scan, routing, models, provider, model, budget, daily limit)
        APP->>SCH: wake the loop
        APP-->>UI: preferences
        SCH->>APP: ask what to do next
        APP->>APP: recompute the next scan time from the last scan start
    end
```

### D2 — Scheduled scan with the saved interval

```mermaid
sequenceDiagram
    autonumber
    participant SCH as scanner loop
    participant APP as reviewer core
    participant ADB as app DB
    participant GH as GitHub

    SCH->>APP: ask what to do next(now, last scan start)
    APP->>ADB: txn: read settings
    alt settings unreadable
        APP-->>SCH: wait five minutes
    else automatic scan off
        APP-->>SCH: wait until woken
    else next scan time not reached
        APP-->>SCH: wait until that time or until woken
    else due
        APP-->>SCH: scan now
    end
    opt due
        SCH->>APP: scan all repositories
        alt another scan is running
            APP-->>SCH: already scanning
            SCH->>SCH: wait until woken by the end of that scan
        else free
            APP->>APP: claim the scanning flag
            APP->>GH: list open pull requests per repository
            APP->>ADB: txn: insert queued reviews up to each repository's daily limit
            APP->>APP: learn lessons for each repository
            APP->>APP: record the scan start time and clear scanning
            APP->>APP: wake the queue worker and the scanner loop
        end
    end
```

### D3 — Scan now

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core
    participant KC as OS keychain
    participant GH as GitHub
    participant ADB as app DB

    U->>UI: press scan now for all repositories or one
    UI->>APP: scan now(repository or all)
    APP->>APP: claim the scanning flag in one step
    alt a scan is already running
        APP-->>UI: refused, already scanning
    else claimed
        APP->>ADB: txn: read settings, the target repositories and their reviews of the last 24 hours
        alt chosen repository unknown
            APP->>APP: clear scanning
            APP-->>UI: failed, unknown repository
        else every target repository at its daily limit
            APP->>APP: clear scanning
            APP-->>UI: refused, daily limit reached
        else some target under its limit
            APP->>KC: read the GitHub token
            alt token missing or keychain unreadable
                APP->>APP: clear scanning
                APP-->>UI: failed, reason names the token
            else token present
                APP-->>UI: started
                APP->>GH: list open pull requests for the target repositories
                APP->>ADB: txn: insert queued reviews up to each repository's daily limit
                APP->>APP: learn lessons for each target repository
                APP->>APP: record the scan start time and clear scanning
                APP->>APP: wake the queue worker and the scanner loop
            end
        end
    end
    UI->>APP: read scan status
    APP-->>UI: scanning flag, last scan time, errors per repository
```

### D4 — Review with a model chosen by complexity

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant ADB as app DB
    participant GH as GitHub
    participant PP as AI provider

    APP->>ADB: txn: read running review, repository and settings, delete steps of earlier attempts
    APP->>GH: read pull request and changed files
    alt review has a stored level and model for the active provider
        APP->>APP: reuse them
    else routing off
        APP->>APP: standard model, nothing stored
    else routing on and nothing stored or stored for another provider
        APP->>APP: rate changed files low, medium or high
        APP->>APP: pick the model of that level, standard model if it is blank
        APP->>ADB: txn: store level, model and provider on the review
        alt store failed
            APP->>ADB: txn: queue retry and stop this attempt
        end
    end
    loop until the model ends its turn
        APP->>PP: reply(prompt, history) with the chosen model
    end
    APP->>ADB: txn: store findings and summary, mark review draft
```

### D5 — Open an install that predates this epic

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant ADB as app DB

    APP->>ADB: apply additive migrations(settings interval default 5, auto scan on, routing off, models blank, reviews level, model and provider null)
    APP->>ADB: txn: read settings and an old review
    ADB-->>APP: five minutes, automatic scan on, routing off, review without level or model
    APP->>APP: scan every five minutes and review with the standard model
```

### D6 — Settings and review screens

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core

    U->>UI: open settings
    UI->>APP: read preferences, providers and scan status
    APP-->>UI: interval, switches, three models, suggested models, scan status
    UI-->>U: form with scan now control in idle or running state
    U->>UI: press scan now
    UI->>APP: scan now
    APP-->>UI: started, or refused or failed with a reason
    UI-->>U: running, refused or failed state
    U->>UI: save preferences
    UI->>APP: save preferences
    alt rejected
        APP-->>UI: reason
        UI-->>U: invalid state that keeps the form
    end
    U->>UI: open a review
    UI->>APP: list reviews
    APP-->>UI: review with level and model or neither
    UI-->>U: level and model badges, none for an old review
    alt a command fails
        APP-->>UI: reason
        UI-->>U: error state with the reason and a retry
    end
```

### D7 — Run queued reviews whatever the scan switch says

```mermaid
sequenceDiagram
    autonumber
    participant WRK as queue worker
    participant APP as reviewer core
    participant ADB as app DB

    WRK->>APP: drain the queue when started or woken
    APP->>ADB: txn: claim the next queued review
    alt none queued
        APP-->>WRK: wait until woken
    else claimed
        APP->>APP: run the review as in D4
    end
```

## Changes by service

### pr-reviewer

| Layer | Change |
|---|---|
| domain | `Settings` gains `scan_interval_minutes`, `auto_scan`, `smart_routing`, `model_low`, `model_high`, validated in `Settings::new` (the two slots use the same model-name rules as `model`, and may be blank while routing is off). New `complexity.rs`: `Complexity { Low, Medium, High }` and `Complexity::rate(files)`. `Review` gains optional `complexity`, `routed_model` and `routed_provider`. |
| platform/port | `Store` already carries `settings`, `save_settings`, `update_review` and `reviews_created_since`; no new method. `Settings` and `Review` carry the new fields. |
| usecase | `SavePreferences` and `ReadPreferences` carry the new fields. A new `Schedule` type decides wait, wait-for-wake or scan now from the saved settings, the last scan start and the clock. `Scan` gets a claim guard in `ScanState` that clears the flag on drop, and `run_now(repository)`. `RunReview` rates and picks the model after reading files, stores them in one transaction, and reuses stored ones while the provider is unchanged. No network call runs inside a transaction. |
| adapter/sqlite | read and write the new columns, an unknown complexity string returns a clean store error. |
| src-tauri | the scanner loop only waits on a timer or a `Notify` wake and calls `Schedule` and `Scan`. New `scan_now` command. `save_preferences`, `preferences` and `list_reviews` carry the new fields through the one mapper; the new `save_preferences` fields are optional and default to the saved values. |
| migrations | one additive file for `settings` and `reviews` columns with defaults and nulls. |
| ui | settings: scan block with scan now, routing block with three models. Review screen: level and model badges. |

## API

No HTTP route. Tauri commands:

| Command | Request | Responses |
|---|---|---|
| `preferences` | none | preferences with the five new fields |
| `save_preferences` | preferences, the five new fields optional | preferences, or a reason for a bad interval or a blank model with routing on |
| `scan_now` | optional repository id | started, or a reason (already scanning, unknown repository, daily limit, token) |
| `scan_status` | page | unchanged |
| `list_reviews` | page | reviews with optional `complexity` and `routed_model` |

## Events

None. Waking the scanner and the queue worker is an in-process `Notify`, not a stored or published event.

## Data

One migration, additive: `settings.scan_interval_minutes INTEGER NOT NULL DEFAULT 5`, `settings.auto_scan INTEGER NOT NULL DEFAULT 1`, `settings.smart_routing INTEGER NOT NULL DEFAULT 0`, `settings.model_low TEXT NOT NULL DEFAULT ''`, `settings.model_high TEXT NOT NULL DEFAULT ''`, `reviews.complexity TEXT`, `reviews.routed_model TEXT`, `reviews.routed_provider TEXT`. An older app ignores the new columns, so no expand/contract phase is needed. No backfill: old reviews stay without a level.

## Failure handling

| Failure | Detected by | Response | Diagram |
|---|---|---|---|
| bad interval, or blank model with routing on | `Settings::new` | reject, change nothing | D1.3 |
| settings unreadable in the loop | store error | log, wait five minutes, try again | D2.3 |
| scan already running | claim guard | skip or refuse, start no second scan, the loop waits for the end of that scan | D2.8–D2.9, D3.4 |
| unknown repository | store read | clear the flag, return the reason | D3.7 |
| daily limit reached for every target | review count | clear the flag, return the reason | D3.9 |
| GitHub token unreadable | keychain read | clear the flag, return the reason | D3.12 |
| scan task panics or is cancelled | drop guard on the claim | the flag is cleared | D2.10, D3.3 |
| storing the level fails | store error | queue a retry, the next attempt rates again | D4.8 |
| tier model blank | `Settings` | standard model | D4.6 |
| provider changed since the level was stored | stored provider differs | rate again with the new provider's models | D4.5–D4.7 |

## Security

The rating reads only file paths and patch lengths and never feeds them to a prompt. A pull request can raise its own rating with a risky path, which only costs the user a stronger model, and cannot lower it below what its size gives. The interval is bounded. The two model slots follow the same validation as the standard model and go only to the active provider. Tokens and keys are not read for the rating and are not logged. `scan_now` takes an id the core looks up and never a path or URL.

## Observability

Log lines on the scan start with the trigger (timer or manual) and the repository count, on a refusal with its reason, and on a review with its level and model. No token, key or pull request text is logged.

## Rollout

One desktop app, one database. The migration runs on first open and is additive, so rollback to the older app keeps working: it ignores the new columns and goes back to a fixed five-minute scan and one model.

## Decisions

| Decision | Why | Alternatives considered |
|---|---|---|
| Rate by a fixed heuristic | repeatable, free, testable, immune to prompt injection | ask a cheap model to rate (costs a call, varies, injectable) |
| Thresholds as constants: low up to 5 files and 150 changed lines, high above 25 files or 800 lines, medium between, a file without a patch counts as medium at least, a risky path raises one level | simple and explainable in the window | user-set thresholds (more surface for little gain) |
| Rate after reading files, store on the review with the provider | files are already read there, a retry stays on one model, and a provider change re-rates | rate at scan time (needs an extra GitHub call per pull request) |
| Standard model serves medium | an install that turns routing on only adds two slots | three new slots (breaks the saved model's meaning) |
| Claim flag in `ScanState` with a drop guard | one atomic check-and-set, cleared on panic, no database row | database lock row (a restart could leave it set) |
| Loop waits on timer or `Notify`, decision in a `Schedule` usecase | interval changes apply at once and the rule is testable with a fake clock | restart the loop task (races with a running scan) |
| Daily limit stays per repository | matches the code, no new store method | one global limit (changes existing behaviour) |

## Traceability

| Requirement | Diagram steps | Tasks |
|---|---|---|
| R1 | D1.4–D1.8, D2.1–D2.2, D2.5 | T3, T4 |
| R2 | D1.3 | T3 |
| R3 | D2.4, D7.1–D7.4 | T4 |
| R4 | D3.13–D3.20, D2.13 | T5, T4 |
| R5 | D2.8–D2.9, D3.3–D3.4 | T4, T5 |
| R6 | D3.10–D3.12 | T5 |
| R7 | D3.5, D3.8–D3.9 | T5 |
| R8 | D4.5–D4.6, D4.9 | T2, T6 |
| R9 | D4.5 | T2 |
| R10 | D4.4, D4.6 | T6 |
| R11 | D4.3, D4.7 | T6 |
| R12 | D1.2–D1.4 | T3 |
| R13 | D6.13–D6.16 | T8 |
| R14 | D6.1–D6.12, D6.17–D6.18, D3.4, D3.9, D3.12 | T7, T8 |
| R15 | D5.1–D5.4 | T1 |
| R16 | D3.5–D3.7 | T5 |
