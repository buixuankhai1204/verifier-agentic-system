# Design: Polished agentic UI and multi-provider AI

Epic: [epic.md](epic.md) · Tasks: [tasks.md](tasks.md)

## Overview

The `AiProvider` port is already provider-neutral: prompts, tools, tool results, an opaque `AssistantTurn` and a `Reply`. So the work is two adapters (`adapter/openai`, `adapter/gemini`), a provider choice in `domain` and `settings`, and a registry the use cases ask for the active provider. Keys get one keychain entry per provider, the existing Anthropic entry unchanged. Each tool call during a review is stored as a step so the window can show what the agent did. The UI gains a design system and a shell with navigation, an onboarding checklist, and shared loading, empty and error states. No HTTP route or event topic is involved; the window talks to the core through Tauri commands.

## Sequence diagrams

### D1 — Choose a provider and save its key

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core
    participant PP as AI provider
    participant KC as OS keychain
    participant ADB as app DB

    UI->>APP: list AI providers and which keys the keychain holds
    APP-->>UI: providers with default models and key flags
    U->>UI: pick OpenAI and enter its key
    UI->>APP: save AI key for OpenAI
    APP->>PP: check the key with OpenAI
    alt accepted
        APP->>KC: store key in the OpenAI entry
        APP-->>UI: saved, key not returned
    else rejected
        APP-->>UI: reason, nothing stored
    else provider unreachable
        APP-->>UI: could not check, nothing stored
    else accepted but the keychain write fails
        APP-->>UI: could not store, nothing saved
    end
    U->>UI: choose provider and model
    UI->>APP: save preferences with provider and model
    alt valid
        APP->>ADB: txn: update settings(provider, model, budget, daily limit)
        APP-->>UI: preferences
    else invalid input
        APP-->>UI: reason, nothing changed
    end
```

### D2 — Review with the active provider

Lesson runs (`Learn`) read and pin the provider the same way as step 2.

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant ADB as app DB
    participant KC as OS keychain
    participant GH as GitHub
    participant PP as AI provider

    APP->>ADB: txn: claim queued review
    APP->>ADB: txn: read review, repository and settings(provider, model), delete steps of earlier attempts
    APP->>KC: read the GitHub token and the key of the active provider
    alt key missing or keychain unreadable
        APP->>ADB: txn: fail review(reason names the provider)
    else key present
        APP->>GH: read pull request
        loop until the model ends its turn
            APP->>PP: reply(prompt, history) on the pinned provider
            alt provider failed, refused or cut off
                APP->>ADB: txn: queue retry or fail review(reason names the provider)
            else tool call
                APP->>APP: run the tool on the git mirror
                APP->>ADB: txn: insert review step(position, tool, target, outcome)
                alt insert failed or 500 steps already stored
                    APP->>APP: log it and go on without the step
                end
            end
        end
        opt provider needs a separate structured-output call
            APP->>PP: ask for the structured output
            alt that call failed or was cut off
                APP->>ADB: txn: queue retry or fail review(reason names the provider)
            end
        end
        APP->>ADB: txn: store findings and summary, mark review draft
    end
```

### D3 — Open an install that predates providers

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant ADB as app DB
    participant KC as OS keychain

    APP->>ADB: apply additive migrations(settings.provider default anthropic, review steps)
    APP->>ADB: txn: read settings
    ADB-->>APP: provider anthropic, model unchanged
    APP->>KC: read the Anthropic entry
    KC-->>APP: key saved under the old entry name
    APP-->>APP: active provider is Anthropic with its key found
```

### D4 — Set up and move between views

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core

    UI->>APP: read saved keys, preferences and repositories
    APP-->>UI: what is saved
    alt something missing
        UI-->>U: checklist with the open steps and links
    else complete
        UI-->>U: reviews view
    end
    U->>UI: open Lessons or Settings from the navigation
    UI-->>U: that view with the current item marked
```

### D5 — Browse reviews and read one

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core
    participant ADB as app DB

    UI-->>U: skeleton while loading
    UI->>APP: list reviews(status filter, page)
    APP->>ADB: read reviews page
    alt the read fails
        UI-->>U: error with Retry
    else no reviews match
        UI-->>U: empty state with the next action
    else reviews found
        UI-->>U: list with chips and count
    end
    U->>UI: open a review
    UI->>APP: list findings
    APP->>ADB: read findings page
    UI->>APP: list review steps(page)
    APP->>ADB: read review steps page
    alt a read fails
        UI-->>U: error with Retry for that part, the rest stays
    else loaded
        UI-->>U: summary, findings with severity filter applied in the window, timeline
    end
    loop while the review runs
        UI->>APP: refresh the review and its steps
        APP-->>UI: status and new steps
    end
```

## Changes by service

### pr-reviewer

| Layer | Change |
|---|---|
| domain | `ProviderKind` (Anthropic, OpenAi, Gemini) with display name, keychain entry, default model and suggested models; `Settings` gains `provider`; `ReviewStep` (id, review id, position, tool, target, outcome) |
| platform/port | `SecretKind::AiKey(ProviderKind)`; `AiProviders` port: `for_kind(ProviderKind) -> Arc<dyn AiProvider>`; `StepLog` port: every method takes the caller's transaction; insert a step (position assigned as count plus one, nothing stored past 500), list a page with a `truncated` flag, delete a review's steps in the caller's transaction |
| usecase | `SaveToken` checks the key with the chosen provider; `RunReview`, `Learn` and scan recovery read the provider from settings once, pin it for the run, and name it in failure reasons; the tool wrapper used by the review passes begins a short transaction per tool call through `Transactor` and writes the step through `StepLog` after the tool ran, so positions stay continuous across lens and chunk passes; the run-start transaction deletes steps of earlier attempts; `ListReviewSteps`; the redaction already used in `RunReview::attempt` is reused in scan for the active provider's key |
| adapter/openai | Chat Completions: tools as function tools, tool results as `tool` messages, structured output via `json_schema`; maps 401/403, 429, 5xx, `content_filter` refusal and `length` cut-off to `AiError` and `StopReason` |
| adapter/gemini | `generateContent`: function declarations, `functionResponse` parts, final structured-output call (A5); same mapping for `PERMISSION_DENIED`, `RESOURCE_EXHAUSTED`, 5xx, safety block, `MAX_TOKENS` |
| adapter/anthropic | unchanged apart from registration |
| adapter/keychain | entry per provider; Anthropic keeps `anthropic-api-key` |
| adapter/sqlite | settings `provider` column; `review_steps` table; step insert and page read |
| src-tauri | composition builds the registry from the three adapters; commands `ai_providers`, `save_token`, `delete_token` and `saved_tokens` take or return provider (additive: a missing provider means Anthropic), `preferences` carries provider, `list_review_steps`; `list_reviews` takes a status filter and returns the repository name; one mapper per response |
| ui | tokens and primitives (button, field, chip, card, skeleton, empty state, toast); app shell with navigation; onboarding checklist; reviews list and detail with filters and timeline; shared loading, empty and error states |
| migrations | `<ts>_add_settings_provider.sql` (additive, default `'anthropic'`); `<ts>_create_review_steps.sql` |

## API

No HTTP routes. Tauri commands changed or added:

| Command | Request | Response |
|---|---|---|
| `ai_providers` | none | providers: id, name, default model, suggested models, key saved |
| `save_token` | kind (`ai_key` with optional provider, or `github`), token | saved, or reason; token never returned |
| `delete_token` | kind (with optional provider) | deleted |
| `saved_tokens` | none | per-provider key flags and GitHub flag |
| `preferences` / `save_preferences` | provider, model, budget, daily limit | preferences |
| `list_review_steps` | review id, page | page of steps: position, tool, target, outcome, and `truncated` |
| `list_reviews` | optional status, page | page of reviews, each with its repository name and created time |

`ai_providers` and `saved_tokens` return the fixed set of three providers, so they are not paginated.

## Events

None.

## Data

1. `core/migrations/<ts>_add_settings_provider.sql`: `ALTER TABLE settings ADD COLUMN provider TEXT NOT NULL DEFAULT 'anthropic'`. An older app ignores the column.
2. `core/migrations/<ts>_create_review_steps.sql`: `review_steps(id BLOB PK, review_id BLOB REFERENCES reviews, position INTEGER, tool TEXT, target TEXT, outcome TEXT, UNIQUE(review_id, position))`. At most 500 steps are stored per review; a page response sets `truncated` when a step was dropped. Every run deletes its review's earlier steps in the transaction that reads the settings (D2.2), so a retry or a restart never collides with leftovers.

## Failure handling

| Failure | Detected by | Response | Diagram |
|---|---|---|---|
| Key rejected on save | provider check | nothing stored, reason shown | D1.8 |
| Provider unreachable on save | provider check | nothing stored, asks to retry | D1.9 |
| Keychain write fails after acceptance | keychain error | nothing saved, reason shown | D1.10 |
| Invalid provider, model or limits | `InvalidInput` | nothing changed, reason shown | D1.15 |
| Active provider has no key, or the keychain is locked | keychain read | review fails naming the provider, no provider call (today's behaviour for a locked keychain) | D2.4 |
| Rate limit, outage, network | `AiError::is_transient` | existing backoff and queue, then fail after the third | D2.7 |
| Refusal or cut-off | `StopReason` | existing handling, reason names the provider | D2.7 |
| List or step page fails in the window | command error | error with Retry, rest of the view stays | D5.4, D5.12 |
| Final structured-output call fails or is cut off (Gemini, A5) | `AiError` or `StopReason` | same retry or failure rule, reason names the provider | D2.11–D2.12 |
| Step insert fails or the 500 cap is reached | store error or cap | logged, the review goes on, later pages report `truncated` | D2.10 |
| Run interrupted by a restart | recovery | steps of the dead run are deleted when the next run starts | D2.2 |

## Security

- Each key is read from the keychain at call time and sent only to its own provider's host over TLS; adapters use fixed base URLs, no redirects, and never put the key in URLs that are logged (Gemini sends it in a header, not the query string).
- Errors from adapters pass through a mapper that drops request and response bodies containing the key; tests assert the key never appears in `AiError` text, logs or command responses.
- Step records hold the tool name, a path or query argument capped in length, and `ok` or `error`. Tool output and model text never go into steps. The UI renders them as text, not markup.
- No new window permissions; the content security policy stays strict, and provider hosts are called from Rust, not the webview.

## Observability

Logs name the provider and model, never the key or prompt. `served_models` on the review already records the model; the failure reason now names the provider.

## Rollout

Single desktop release. Order of tasks keeps each merge building: storage and adapters first, then use cases, then commands, then screens. An old app opening the new database ignores new columns and tables (A7 for the non-Anthropic downgrade case). Rollback is shipping the previous version.

## Decisions

| Decision | Why | Alternatives considered |
|---|---|---|
| Hand-written adapters over `reqwest` | matches the port's opaque `AssistantTurn`; avoids immature SDK crates | community OpenAI and Gemini SDK crates |
| One active provider, pinned per run | a review's history is provider-native and cannot move | per-repository providers; automatic failover |
| Key entry per provider | switching back needs no re-entry; no cross-provider leak | one shared entry replaced on switch |
| Steps persisted, read by pull | survives restart; no new event channel | pushed Tauri events |
| Plain React and CSS, no router | keeps the bundle and the review surface small | component library; router |
| Final structured-output call for Gemini | works on every Gemini model | single call with tools and schema |

## Traceability

| Requirement | Diagram steps | Tasks |
|---|---|---|
| R1 | D1.1–D1.2 | T1, T5 |
| R2 | D1.4–D1.7 | T5, T9 |
| R3 | D1.8 | T5, T9 |
| R4 | D1.11–D1.14, D2.2 | T1, T5, T6, T9 |
| R5 | D2.3–D2.4 | T6, T11 |
| R6 | D3.1–D3.6 | T1 |
| R7 | D2.6, D2.11 | T2, T3 |
| R8 | D2.6–D2.7 | T2, T3 |
| R9 | D2.8–D2.10 | T7, T8 |
| R10 | D5.10–D5.11 | T7, T8, T11 |
| R11 | D4.5–D4.6 | T4, T12 |
| R18 | D4.5–D4.6 | T4, T12 |
| R12 | D4.1–D4.4 | T9 |
| R13 | D5.1–D5.6, D5.12 | T4, T10, T11, T12 |
| R14 | D5.2 | T10 |
| R19 | D5.13 | T11 |
| R15 | D5.7–D5.13 | T11 |
| R16 | D1.4–D1.7, D2.3 | T2, T3, T5, T6 |
| R17 | D2.4, D2.7, D2.12 | T6, T11 |
