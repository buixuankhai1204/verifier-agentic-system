# Design: Review comments point at the right place when a flow has many parts

Epic: [epic.md](epic.md) · Tasks: [tasks.md](tasks.md)

## Overview

The model proposes places and code verifies them. The diff is sent with a number on every line. The disprove pass answers with a trail of places, each quoting its line. A pure `domain` rule matches each quote against the patch or the file at the head and corrects or unchecks the number. An optional merge pass joins findings that share a checked place. Anchoring picks the comment line from the trail by role, and the trail is stored on the finding and rendered by code into the posted text and the window. No command is added.

## Matching a quoted line

The numbered diff writes `L12 - text` for a removed line, `R13 + text` for an added one and `R14   text` for context. The model quotes the text only. `locate` still strips such a prefix from a quote, and compares with surrounding whitespace ignored. A left place is matched against the removed lines of the patch, a right place against the file at the head, which holds every added and context line. The claimed line wins when it matches, else the nearest within 50 lines, the earlier on a tie. A quote with fewer than four letters or digits matches only at the claimed line.

A finding's location is its first checked changed place by role order (`cause`, `fix`, `breaks`, `through`), else its first checked place, else its first place. When the trail step at the location is unchecked, the window and the summary show the path without a line. The trail alone anchors: the `caused_by` of the missing-change pass stays an input to the disprove pass.

## Sequence diagrams

### D1 — A finding is checked and placed

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant AI as AI provider
    participant MIR as git mirror
    participant ADB as app DB

    APP->>APP: number every diff line
    APP->>AI: hunt and missing-change passes per chunk
    AI-->>APP: candidates
    APP->>AI: disprove pass per chunk
    AI-->>APP: verdicts with a trail of quoted places
    opt a confirmation without a trail
        APP->>APP: reject the candidate with the reason
    end
    loop each place of each confirmed finding
        alt left side
            APP->>APP: take the nearest matching removed line of the patch
        else right side
            APP->>MIR: read the file at the head around the line
            MIR-->>APP: lines
            APP->>APP: take the nearest matching line
        end
    end
    break token budget spent
        APP->>ADB: txn: mark the review failed with the reason, no findings
    end
    APP->>AI: write pass with the checked trails
    AI-->>APP: comments
    APP->>APP: anchor on the first checked changed line by role
    APP->>ADB: txn: update review to draft with summary and coverage, insert findings with their trails
```

### D2 — A place cannot be checked

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant MIR as git mirror
    participant ADB as app DB

    APP->>MIR: read the file at the head around the line
    alt unreachable, rejected, missing commit or git failure
        MIR-->>APP: failure
        APP->>ADB: txn: update review to be retried later, no findings
    else not a readable file, or quote not within 50 lines
        MIR-->>APP: not found, not a file, link, binary, bad path or other lines
        APP->>APP: mark the place unchecked
        opt no checked changed line in the trail
            APP->>APP: put the finding in the summary
        end
        APP->>ADB: txn: update review to draft with a note of the unchecked places, insert findings
    end
    opt left quote not among the removed lines of the patch
        APP->>APP: mark the place unchecked without a mirror read
    end
```

### D3 — One problem seen from several parts

```mermaid
sequenceDiagram
    autonumber
    participant APP as reviewer core
    participant AI as AI provider

    alt no two confirmed findings share a checked place
        APP->>APP: keep all findings
    else some share one
        APP->>AI: merge pass over the findings that share places
        alt answer readable
            AI-->>APP: groups of ids
            APP->>APP: keep the most severe of each group, add the others' places, reject the rest as repeats
        else provider error or unreadable answer
            AI-->>APP: failure
            APP->>APP: keep all findings
        end
    end
    APP->>AI: write pass
    AI-->>APP: comments
```

### D4 — Show and post a draft with its flow

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as app window
    participant APP as reviewer core
    participant ADB as app DB
    participant GH as GitHub

    U->>UI: open the review
    UI->>APP: list findings
    APP->>ADB: txn: read findings
    APP-->>UI: findings with their places, none for older reviews
    U->>UI: post
    UI->>APP: post review
    APP->>ADB: txn: move review to posting, read findings
    APP->>APP: append the flow to each line comment and summary entry
    APP->>GH: read pull request and reviews
    alt already posted or head moved
        APP->>ADB: txn: mark posted or stale
    else post
        APP->>GH: create review with event COMMENT
        alt accepted
            APP->>ADB: txn: mark posted
        else refused
            APP->>ADB: txn: return review to draft with the reason
        end
    end
```

### D5 — Measure placement

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant EV as eval command
    participant AI as AI provider

    U->>EV: run with the spend flag, or score recorded results
    opt run
        EV->>AI: the same review passes as the app, per case
        AI-->>EV: replies
        EV->>EV: record anchor line and trail per comment
    end
    EV->>EV: score found, on the cause, names the fix
    EV-->>U: report
```

## Changes by service

### pr-reviewer

| Layer | Change |
|---|---|
| domain | `TrailStep` (role, path, line, side, checked) on `Finding`; `number_patch`; `locate(quote, claimed line, numbered lines)`; `anchor` picks by role and no longer overwrites the fix place; place scoring |
| platform/port | none, `CodeReader::read_file` already takes a first line |
| usecase | verdict schema carries `trail` in place of `location`; places checked between disprove and merge; merge pass; flow rendered in `summary_of` and `post_review` |
| adapter/sqlite | read and write `findings.trail` as JSON |
| migrations | `ALTER TABLE findings ADD COLUMN trail TEXT`, expand only |
| src-tauri | `FindingResponse.trail` through the existing mapper |
| ui | the flow under each finding in the review detail |

## API

No HTTP route and no new command. The existing findings response gains `trail`: a list of `{role, path, line, side, checked}`, empty for older findings.

## Events

None: the app publishes no events.

## Data

One migration adds nullable `findings.trail`. No backfill: null reads as an empty trail. An older app ignores the column and inserts rows that leave it null.

## Failure handling

| Failure | Detected by | Response | Diagram |
|---|---|---|---|
| quote not found or file missing | `locate` finds no line | unchecked, path only, coverage note | D2 |
| reader failure (unreachable, rejected, missing commit, git failed) | `CodeReaderError` | unreachable gets the existing backoff; all four fail the passes as `ReviewPassError::Mirror`, which is retried later | D2 |
| confirmation without a trail | empty trail | candidate rejected with the reason | D1 |
| merge pass fails | provider or parse error | keep all findings; a spent budget or lost mirror follows the usual rules | D3 |
| token budget spent | existing budget check | the review fails as today | D1 |

## Security

- Trail paths pass the existing `is_repository_path` check; reads go through `CodeReader` at the head commit only.
- Quoted line text is compared and then dropped: it is not stored, posted or logged.
- The flow list is built by code from role names, checked paths and numbers, and the whole body still passes `clean_text`.
- At most eight places per finding bounds the reads a hostile reply can cause.

## Observability

A coverage note states how many places were unchecked. A debug log counts moved and unchecked places per review, without paths or text.

## Rollout

One desktop app, no deploy order. Rolling back leaves the column unused. To get a baseline for A5, run the eval at the merge of T3, before the pipeline changes, then again when the epic is done.

## Decisions

| Decision | Why | Alternatives considered |
|---|---|---|
| Quote the line and match it in code | Line numbers are the least reliable thing a model says, a quote is checkable | numbering alone; asking the model to re-read |
| Trail from the disprove pass only | It already reads the code to confirm, and hunting passes stay cheap | trails from every hunting pass |
| No correction turn for a failed quote | Measure the unchecked rate first | one retry turn per review |
| Merge pass only when places are shared | No extra cost for most reviews | always merge; match bodies by text |
| Flow rendered at post time | Editing a comment cannot lose or forge it | have the model write it into the body |

## Traceability

| Requirement | Diagram steps | Tasks |
|---|---|---|
| R1 | D1.1 | T4, T5 |
| R2 | D1.4–D1.6 | T5 |
| R3 | D1.7–D1.10 | T4, T5 |
| R4 | D2.4–D2.7 | T5, T6, T8, T9 |
| R5 | D1.14, D2.6 | T6 |
| R6 | D4.8 | T8 |
| R7 | D3.1–D3.4 | T7 |
| R8 | D3.5–D3.6 | T7 |
| R9 | D1.15, D4.2–D4.4 | T1, T9 |
| R10 | D5.4–D5.6 | T2, T6 |
| R11 | D5.2 | T3 |
| R12 | D2.1–D2.3 | T5 |
