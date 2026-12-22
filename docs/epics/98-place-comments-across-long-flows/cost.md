# Cost of epic 98-place-comments-across-long-flows

Units are tokens weighted by price, for comparing runs, not money.

| Metric | 51-multi-provider-agentic-ui | 79-model-control-smart-routing | 98-place-comments-across-long-flows |
|---|---|---|---|
| Total, M units | 48.2 | 40.5 | 31.5 |
| Tasks | 12 | 8 | 9 |
| M units per task | 4.02 | 5.06 | 3.5 |
| Orchestrator share, % | 43 | 56 | 45 |
| Orchestrator cache read per turn, k | 285 | 268 | 241 |
| Turns per implementer run | 36 | 38 | 20 |
| Code reviews per task | 1.83 | 2.5 | 1.44 |

| Agent (model) | Runs | Turns per run | M units | Cache read per turn, k |
|---|---|---|---|---|
| orchestrator (sonnet) | 1 | 153 | 14.2 | 241 |
| implementer (sonnet) | 9 | 20 | 9.7 | 60 |
| code-reviewer (haiku) | 13 | 15 | 2.3 | 30 |
| diagram-conformance-reviewer (sonnet) | 7 | 8 | 2.0 | 24 |
| spec-reviewer (sonnet) | 1 | 14 | 1.5 | 80 |
| verifier (haiku) | 15 | 7 | 0.7 | 13 |
| security-reviewer (haiku) | 6 | 12 | 0.7 | 27 |
| security-reviewer (sonnet) | 1 | 9 | 0.3 | 20 |

## Retro

| Change | Metric it should move | From | Last retro's result |
|---|---|---|---|
| code-reviewer: search the spec before marking BLOCKING or MAJOR | orchestrator share | 45% | the MINOR-for-PR-form rule held: code reviews per task fell from 2.5 to 1.44 |
| merge-task.py: escape `<` in the Review table, so reviewer text is not read as an unfilled template | orchestrator cache read per turn (fewer wasted turns) | 241k | plain-JSON reports: orchestrator share fell from 56% to 45% |
| verifier: sum test totals, and rebuild alone when a build line names another worktree | verifier runs | 15 | - |

Observations, not changes:

- Several MAJOR findings were withdrawn once the reviewer was shown the design text (T2, T5, T6, T9), each costing the orchestrator a round.
- The orchestrator started T6 to T9 after its context was compacted instead of handing over first, and the later hand-over was refused by the app (Remote Control).
