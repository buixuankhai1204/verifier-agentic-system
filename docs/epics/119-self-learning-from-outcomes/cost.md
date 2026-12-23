# Cost of epic 119-self-learning-from-outcomes

Units are tokens weighted by price, for comparing runs, not money.

| Metric | 51-multi-provider-agentic-ui | 79-model-control-smart-routing | 98-place-comments-across-long-flows | 119-self-learning-from-outcomes |
|---|---|---|---|---|
| Total, M units | 48.2 | 40.5 | 31.5 | 38.4 |
| Tasks | 12 | 8 | 9 | 9 |
| M units per task | 4.02 | 5.06 | 3.5 | 4.26 |
| Orchestrator share, % | 43 | 56 | 45 | 43 |
| Orchestrator cache read per turn, k | 285 | 268 | 241 | 229 |
| Turns per implementer run | 36 | 38 | 20 | 22 |
| Code reviews per task | 1.83 | 2.5 | 1.44 | 1.0 |

| Agent (model) | Runs | Turns per run | M units | Cache read per turn, k |
|---|---|---|---|---|
| orchestrator (sonnet) | 1 | 187 | 16.4 | 228 |
| implementer (sonnet) | 9 | 21 | 11.3 | 70 |
| diagram-conformance-reviewer (sonnet) | 9 | 8 | 3.1 | 26 |
| spec-reviewer (sonnet) | 3 | 9 | 2.6 | 90 |
| code-reviewer (haiku) | 9 | 22 | 2.6 | 44 |
| security-reviewer (sonnet) | 4 | 6 | 1.0 | 21 |
| verifier (haiku) | 10 | 8 | 0.5 | 14 |
| concurrency-reviewer (sonnet) | 2 | 7 | 0.5 | 20 |
| security-reviewer (haiku) | 4 | 12 | 0.4 | 25 |

## Retro

| Change | Metric it should move | From | Last retro's result |
|---|---|---|---|
| epic skill: draw one call per command, the whole transaction, and refused or per-item failures | spec re-approvals per epic | 2 | code-reviewer searching the spec before MAJOR: orchestrator share fell from 45% to 43% |
| merge-task.py: ignore Markdown fence lines in report files | orchestrator cache read per turn (fewer wasted turns) | 229k | escaping `<`: cache read per turn fell from 241k to 229k |
| implementer: task number in temporary file names | PRs given another task's description | 1 | verifier test totals: verifier runs fell from 15 to 10 |

Observations, not changes:

- Both re-approvals came from diagrams that did not match the design or the code (D1, then D6 with D4). The spec review ran three rounds and caught neither.
- Code reviews per task (1.0) counts reviewer agents, not rounds: a resumed reviewer is one run. T8 alone had four review passes, so this metric cannot be compared with earlier epics.
- The orchestrator again started tasks (T7, T8) after its context was compacted instead of handing over first, and the hand-over it did try was refused because the turn came from an automated event. A question for the user: should the skill keep the hand-over at all?
