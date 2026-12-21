---
name: sequence-diagrams
description: Conventions for Mermaid sequence diagrams in this repo so that they stay true to the code. Load it before drawing, copying or reviewing one.
user-invocable: false
---

# Sequence diagrams

A diagram is a claim about the code. The `diagram-conformance-reviewer` checks ordering,
transactions and failure branches, and `scripts/check-diagrams.py` checks the syntax.

1. One flow per diagram, at most about 25 messages, with `autonumber`. Cite steps as `D<n>.<step>`.
2. In an epic design each diagram sits under `### D<n> — <flow name>`, and ids are never reused.
3. Declare every participant: `actor U as User`, `participant APP as reviewer core`, `participant ADB as app DB`.
4. Database arrows start with `txn:` and list what the one transaction does.
5. Failure branches use `alt` / `else` with the condition in words.
6. No styling, no `%%` comments, and no `;` in a label.

```bash
python3 scripts/check-diagrams.py docs/epics/<id>/design.md
```
