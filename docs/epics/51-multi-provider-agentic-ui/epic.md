---
id: 51-multi-provider-agentic-ui
title: Polished agentic UI and multi-provider AI
issue: 51
status: integrating
merge_policy: auto
services: [pr-reviewer]
approved_by: buixuankhai1204
approved_at: 2026-12-22T03:46:19Z
approved_spec_sha: ddccb2cf206443136218e6ba4b4f84c4b836a48b
---

# Polished agentic UI and multi-provider AI

## Problem

Jarvis only works with an Anthropic API key, so anyone with an OpenAI or Gemini key cannot use it at all. The window is one long page that stacks reviews, settings and lessons with minimal styling, gives no first-run guidance, and shows nothing of what the agent did during a review. Issue [#51](https://github.com/buixuankhai1204/verifier-agentic-system/issues/51).

## Outcome

A user with only an OpenAI or Gemini key installs Jarvis, is walked through setup, picks that provider and a model, and gets reviews the same way an Anthropic user does. The window is a navigable app (Reviews, Lessons, Settings) that explains empty and failed states and shows, for each review, the steps the agent took.

## Scope

- **In:** OpenAI and Gemini adapters behind the existing `AiProvider` port; one active provider and model chosen in settings; one keychain entry per provider; upgrade of existing installs; a persisted per-review activity timeline; a design system, app shell, onboarding checklist, redesigned reviews view with filters, and consistent loading, empty and error states on every screen.
- **Out:** local or self-hosted models and custom base URLs (a later epic); mixing providers inside one review; streaming tokens to the window; a router or component library (plain React and CSS stay); changing what a review finds or how it is scored; translations.

## Requirements

| ID | Requirement | Proven by |
|---|---|---|
| R1 | THE app SHALL list Anthropic, OpenAI and Gemini as AI providers, each with its default model. | unit: the provider list holds exactly those three with non-empty default models |
| R2 | WHEN the user saves an AI key for a provider THE core SHALL check it with that provider and store it in the keychain under that provider's own entry. | unit: save with a mock provider and secret store asserts the check precedes the store and the entry is the provider's |
| R3 | IF a provider rejects a key THEN THE core SHALL store nothing and return the reason without echoing the key. | unit: rejected key leaves the secret store untouched and the error text excludes the key |
| R4 | WHEN the user saves a provider and model THE core SHALL persist both and use them for every review and lesson run started afterwards. | unit: preferences round trip; a run built after the change calls the chosen provider, not the others |
| R5 | WHILE the active provider has no readable key THE core SHALL fail a claimed review without calling any provider and SHALL name the provider. | unit: a run with no readable key for the active provider fails with a reason naming it and calls no provider; e2e: screenshot of such a failed review |
| R6 | WHEN an install that predates providers opens its database THE core SHALL treat its saved key and model as Anthropic's without asking the user. | integration: a database from the previous schema plus the old keychain entry resolves to Anthropic with the key found |
| R7 | WHEN a review runs on OpenAI or Gemini THE adapter SHALL carry prompts, tool calls, tool results and the structured output exactly as the Anthropic adapter does. | integration: the same scripted tool loop against a stub server per provider yields the same `Reply` shape |
| R8 | IF OpenAI or Gemini answers with a rejected key, rate limit, server error, refusal or cut-off THEN THE adapter SHALL return the matching `AiError` or `StopReason` that the retry and failure rules already handle. | integration: one stub status or body per case maps to the expected variant |
| R9 | WHEN the agent calls a tool during a review THE core SHALL record the step in order with its tool, target and outcome, and never the tool output. | unit: a scripted loop produces ordered steps; none contains tool output |
| R10 | THE core SHALL list a review's steps in pages in the order they happened, and SHALL store at most 500 per review and say when it stopped storing. | unit: page size clamped, order stable across pages, the 501st step is dropped and the page reports truncation |
| R11 | THE app SHALL present Reviews, Lessons and Settings as separate views behind a persistent navigation. | e2e: each view opens from the navigation and the current one is marked |
| R12 | WHILE setup is incomplete THE app SHALL show a checklist of the missing steps (provider and key, GitHub token, repository) with a link to each. | e2e: with nothing saved the checklist shows three open steps; each completed step closes |
| R13 | WHEN a list is loading, empty or failed THE view SHALL show a skeleton, an explanation with the next action, or the error with a Retry button, respectively. | e2e: three screenshots per list from mocked IPC states; Retry calls the command again |
| R14 | WHEN the user filters reviews by status THE core SHALL return only reviews in that status, across pages. | unit: the status filter returns one status across pages |
| R15 | WHEN the user opens a review THE app SHALL show its summary, findings with severity and location, and the activity timeline. | e2e: screenshot of an open review with findings and five steps |
| R16 | THE core SHALL send each provider key only to that provider and SHALL NOT log or return it. | unit: errors, logs and command responses built from a failing call never contain the key |
| R17 | IF the active provider fails a review for good THEN THE core SHALL record a failure reason that names the provider. | unit: terminal failure reason contains the provider's display name |
| R18 | THE app SHALL keep every control reachable and visibly focused by keyboard and legible in light and dark schemes. | e2e: tab order reaches each navigation item and control; screenshots in both schemes |
| R19 | WHEN the user filters an open review's findings by severity THE window SHALL show only those findings and the matching count. | e2e: severity filter hides other findings and the count follows |

## Constraints

- Clean Architecture per CLAUDE.md: provider selection lives in `usecase`, wire formats in `adapter`; no framework imports in `domain`.
- Migrations are additive; an older app must open a newer database.
- Pull request content is untrusted: step records hold tool name, path and outcome only.
- Tokens never leave the keychain except to their provider.
- No code comments; IDs are UUID; lists are paginated; commands return mapped response types.
- UI keeps plain React and CSS with the existing `tokens.css` approach.

## Assumptions

- A1: OpenAI uses Chat Completions and Gemini uses `generateContent`, both over `reqwest` with serde types written in the repo; no new SDK crates. Chat Completions has the widest tool and JSON-schema support.
- A2: One provider is active at a time and is pinned when a review starts, so a settings change never splits one review across providers.
- A3: The model is a text field with the provider's default pre-filled and a short suggested list; the app does not fetch model lists and does not check the name against the provider. Saving preferences rejects only what \`Settings::new\` rejects today: an empty, over-long or non-graphic model name and a zero budget or limit.
- A4: The Anthropic-only fallback model feature stays Anthropic-only; other providers report `fell_back: false`.
- A5: Gemini cannot always combine tools and a response schema in one call, so its adapter finishes a tool loop and then asks for the structured output in a last call.
- A6: Progress is shown from persisted steps that the window reads on open and by pull while a review runs, not by pushed events.
- A7: Downgrading to the old app while a non-Anthropic provider is active is unsupported; the old app fails the review with a rejected-key message.
- A8: The keychain entry name for Anthropic stays `anthropic-api-key`; the others are `openai-api-key` and `gemini-api-key`.

## Open questions

- none
