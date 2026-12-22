# Eval set

Measures whether a change to the prompts or the lessons finds more and invents less.

## What is here

| Path | What |
|---|---|
| `cases/<name>/` | one change: `case.json`, the repository in `base/`, and in `head/` the files the change writes |
| `recorded/<name>.json` | the latest real result of a case, written by `run` |
| `recorded/sample/` | hand-written results that prove the scorer. No model produced them |

Eleven cases each plant one edge-case bug across the five review lenses, and three more are
clean. In `discount-none`, `renamed-event`, `status-without-label` and the three flow cases below
the bug shows in a file the change leaves alone. `status-without-label` and `sms-without-sender`
are missing changes.

In `prices-in-cents`, `sms-without-sender` and `job-retry-double-credit` the bug passes through
four or more files. Each names its `cause`, `fix` and `flow`. `clean-gift-note` is a clean change
across four files.

## Score recorded results

This calls no provider and costs nothing. CI does only this, on recorded results.

```bash
cargo run -p pr-reviewer-core --example eval -- score eval/recorded/sample
cargo run -p pr-reviewer-core --example eval -- score
```

The directory is relative to where you run the command, and defaults to `eval/recorded`.

## Run for real

**A real run spends your own tokens.** It calls the AI provider for every case, with the key the
app saved in your keychain (macOS may ask you to allow access). Nothing runs without
`--spend-tokens`.

```bash
cargo run -p pr-reviewer-core --example eval -- run --spend-tokens --case empty-basket-average
cargo run -p pr-reviewer-core --example eval -- run --spend-tokens
```

`--model <id>` picks the model (default: the app's default, `claude-sonnet-5-5`).
`--lessons <file>` adds lessons, one per line, as if you had accepted them. Each case has the
app's default token budget. A run overwrites the recorded result of each case it reviews.

To compare two versions of a prompt, run, commit `recorded/`, change the prompt, run again and
read the diff and the two reports.

## Read the report

- **found**: a comment points into one of the planted places. **missed**: none does.
- **on the cause**: of the found bugs in cases that name a `cause`, how many have the comment line
  in one.
- **names the fix**: of the found bugs in cases that name a `fix`, how many have the comment line,
  or a checked place of its trail, in one. Removed-line places of a trail do not count, because
  case places are head line numbers.
- **false alarms**: every other comment, including a second one on the planted bug and every
  comment on a clean change.
- **failed**: the review stopped. Its tokens count in the total, and it is neither found nor missed.
- **tokens**: input, output and cache tokens added together.
- Each comment shows its severity and whether it has a trigger and a fix.

A match is by file and line only. Read the comment text to see that it names the planted bug.

## Add a case

Give the title and description an author would write, without naming the bug. `planted` lists the
places a correct comment may point at, as line numbers in the head version. A clean case has
neither `planted` nor `lens`.

Three more lists are optional and take places in the same shape. `cause` is the changed lines that
create the problem, `fix` is where the fix belongs, and `flow` is every place the problem passes
through. Only a comment inside `planted` can find the bug, so list there each place a correct
comment may sit on.
