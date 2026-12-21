---
name: review-concurrency
description: Read-only audit for race conditions in this app - reviews claimed or posted twice, work that overlaps between the scan timer and user commands, state lost on restart.
---

# Concurrency review

For each path that reads then writes shared state, ask what happens when it runs twice at once, is
interrupted halfway, or runs again after a restart.

- One review per repository, number and head, enforced by the database, not by a prior read.
- Claiming and state changes are single conditional updates inside the use case's transaction.
- No transaction is held across a network or git call.
- A side effect outside the database (posting) is checked against GitHub before repeating it.
- Timer ticks and commands cannot run the same work twice, and only one app instance runs.
