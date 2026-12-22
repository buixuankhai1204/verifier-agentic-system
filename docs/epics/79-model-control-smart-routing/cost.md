# Cost of epic 79-model-control-smart-routing

Units are tokens weighted by price, for comparing runs, not money.

| Metric | 51-multi-provider-agentic-ui | 79-model-control-smart-routing |
|---|---|---|
| Total, M units | 48.2 | 40.5 |
| Tasks | 12 | 8 |
| M units per task | 4.02 | 5.06 |
| Orchestrator share, % | 43 | 56 |
| Orchestrator cache read per turn, k | 285 | 268 |
| Turns per implementer run | 36 | 38 |
| Code reviews per task | 1.83 | 2.5 |

| Agent (model) | Runs | Turns per run | M units | Cache read per turn, k |
|---|---|---|---|---|
| orchestrator (sonnet) | 1 | 238 | 22.6 | 267 |
| implementer (sonnet) | 8 | 37 | 11.1 | 56 |
| code-reviewer (haiku) | 20 | 11 | 2.5 | 25 |
| diagram-conformance-reviewer (sonnet) | 6 | 9 | 1.2 | 18 |
| spec-reviewer (sonnet) | 2 | 9 | 1.2 | 31 |
| verifier (haiku) | 17 | 8 | 1.0 | 14 |
| concurrency-reviewer (sonnet) | 6 | 4 | 0.6 | 11 |
| security-reviewer (sonnet) | 4 | 5 | 0.4 | 10 |

## Retro

| Change | Metric it should move | From | Last retro's result |
|---|---|---|---|
| code-reviewer: PR description form (template order, accurate but missing sections, emoji, unpasted output) is MINOR; MAJOR only when a claim is untrue or a Done-when line has no evidence | code reviews per task | 2.5 | the last retro only told implementers to stop over-claiming; reviews per task rose from 1.83 to 2.5, so that did not hold; most of the extra rounds here were PR-body wording |
| epic-run §4 and code-reviewer: report files are plain JSON, and the orchestrator saves the JSON of a reviewer that cannot write | orchestrator share | 56% | this epic: four report files were missing or fenced and each cost the orchestrator a turn |

Observations, not changes:

- Orchestrator share rose from 43% to 56% while the task count fell from 12 to 8: the orchestrator held many long fix rounds on single tasks (T2 four rounds, T5 four, T6 four) and two stops for the user. One epic is a small sample.
- The undrawn-branch finding at integration (diagrams leave out existing per-repository error handling) came from the spec review not listing existing behaviour of the code the tasks touch; a question for the user: should the spec reviewer be told to check that each flow's existing failure branches are drawn?
- The security and concurrency reviewers again approved everything with minor notes, but the concurrency review of T6 found one real bug (a stored route reused after routing was switched off); that is a reason to keep it for `job` tasks.
