# Cost of epic 51-multi-provider-agentic-ui

Units are tokens weighted by price, for comparing runs, not money.

| Metric | 51-multi-provider-agentic-ui |
|---|---|
| Total, M units | 48.2 |
| Tasks | 12 |
| M units per task | 4.02 |
| Orchestrator share, % | 43 |
| Orchestrator cache read per turn, k | 285 |
| Turns per implementer run | 36 |
| Code reviews per task | 1.83 |

| Agent (model) | Runs | Turns per run | M units | Cache read per turn, k |
|---|---|---|---|---|
| orchestrator (sonnet) | 1 | 204 | 21.0 | 285 |
| implementer (sonnet) | 12 | 36 | 16.9 | 60 |
| code-reviewer (haiku) | 22 | 17 | 4.5 | 36 |
| spec-reviewer (sonnet) | 2 | 18 | 2.0 | 46 |
| verifier (haiku) | 23 | 8 | 1.3 | 14 |
| diagram-conformance-reviewer (sonnet) | 6 | 9 | 1.2 | 19 |
| security-reviewer (sonnet) | 10 | 4 | 1.0 | 10 |
| concurrency-reviewer (sonnet) | 2 | 7 | 0.3 | 13 |

## Retro

| Change | Metric it should move | From | Last retro's result |
|---|---|---|---|
| none proposed: this is the first epic with a cost record, so there is no earlier retro to judge and one epic is a small sample | — | — | — |

Observations, not changes:

- Eight of twelve task PRs needed a fix round after the first code review, several of the MAJOR findings repeated one pattern (a test or PR sentence claiming more than it proved), and the implementers were told so from T6 on; compare the next epic's code reviews per task (1.83 here).
- The security and concurrency reviewers approved every task they reviewed with minor notes only; this epic cannot tell whether they pay for themselves.
- The `migration-reviewer` named in the spec's Reviewers column did not exist among the agents, so two migration tasks went without it. Decided by the user: drop the name, which this PR does in the `/epic` skill and its tasks template.
