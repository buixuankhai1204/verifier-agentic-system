---
name: testing
description: How tests are written in this repo - which tier a change needs, where each file lives, what each tier fakes, and the rules that keep suites small. Load it before writing or reviewing tests.
---

# Testing

| Tier | Covers | Lives in | Fakes |
|---|---|---|---|
| unit | domain rules, use cases | next to the code | ports are mocked, a fake transaction |
| integration | `adapter/*` | `core/tests/` | in-process stub HTTP servers, temporary SQLite, fixture git repositories, the provider crate's mock transport |
| ui | screens | `ui/src/`, `ui/e2e/` | Tauri IPC mocked |

- Few and high-value: test what is easy to get wrong and hard to see by hand.
- If a domain test is hard to write because the code hides the clock or randomness, change the code.
- Test names are sentences, and each test fails when the behaviour breaks.
- No test calls a real AI provider or GitHub. Runs that spend tokens are manual.
