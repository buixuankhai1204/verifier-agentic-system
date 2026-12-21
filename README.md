# Jarvis

A desktop pull request reviewer built with Rust and Tauri. See `CLAUDE.md` and `docs/epics/`.

## Your own checks

Add `.pr-reviewer/checks.md` to a repository to give the reviewer rules of your own. Each
`## <path glob>` heading is followed by its rules, in Markdown:

```markdown
# Review checks

## *.sql
- A migration only adds. It never renames or drops a column.

## src/api/**
- Every new route checks who is calling.
- A list route is paginated.
```

- A heading applies when its glob matches a changed file, including the old path of a renamed one.
- A glob without a `/` matches the file name in any directory. With a `/` it starts at the
  repository root, where `*` stays inside one directory and `**` crosses directories. A glob ending
  in `/` covers the whole directory.
- Only the file in the pull request's base commit counts, so a pull request cannot change the rules
  it is reviewed by.
- A missing or malformed file is noted on the review and does not fail it.
