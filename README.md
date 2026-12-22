# Jarvis

A desktop pull request reviewer built with Rust and Tauri. It watches repositories, reviews
matching pull requests with your own AI and GitHub tokens, holds each review as a draft until you
post it, and keeps the lessons about a project that you accept.

The spec is in `docs/epics/1-pr-reviewer-desktop-agent/`, the coding rules in `CLAUDE.md`.

## Architecture

```mermaid
flowchart TB
    subgraph app["One desktop process"]
        UI["ui/<br/>React screens in the Tauri window"]
        SHELL["src-tauri/<br/>commands, composition root, scan timer"]
        subgraph core["core/ (no Tauri dependency)"]
            UC["usecase<br/>one flow per type, owns the transaction"]
            DOMAIN["domain<br/>rules, no framework imports"]
            PORT["platform/port<br/>traits and the transaction handle"]
            ADAPTER["adapter<br/>sqlite, keychain, github, gitmirror, anthropic"]
        end
    end
    UI -- IPC --> SHELL
    SHELL --> UC
    SHELL -- wires --> ADAPTER
    UC --> DOMAIN
    UC --> PORT
    PORT --> DOMAIN
    ADAPTER -- implements --> PORT
    ADAPTER --> DB[("SQLite file")]
    ADAPTER --> KC[("OS keychain")]
    ADAPTER --> GIT[("bare git mirrors")]
    ADAPTER --> GH["GitHub"]
    ADAPTER --> AI["Anthropic API"]
```

Source dependencies point inward, and only `src-tauri` wires adapters. There is no server: the
database is a file in the app's data directory, and tokens stay in the OS keychain.

### How a review happens

```mermaid
flowchart LR
    SCAN["scan every 5 minutes"] --> QUEUE["queue new heads"]
    QUEUE --> GATHER["gather diff, related code,<br/>your checks and lessons"]
    GATHER --> HUNT["hunt through five lenses<br/>and for missing changes"]
    HUNT --> DISPROVE["try to disprove each finding"]
    DISPROVE --> DRAFT["draft"]
    DRAFT -- "you post, or auto-post" --> POSTED["review on GitHub"]
    POSTED --> LEARN["later scans propose lessons<br/>from the feedback"]
```

## Run the app

The app has been built and tested in CI on macOS. There is no installer yet.

You need:

- Rust 1.94.1 or newer
- Node 24
- `git` on your `PATH`
- an Anthropic API key and a GitHub token that can read the repository and write pull request
  reviews

Install the UI packages once:

```bash
npm --prefix ui ci
```

Start the UI server and leave it running:

```bash
npm --prefix ui run dev
```

In a second terminal, start the app:

```bash
cargo run -p pr-reviewer
```

Then, in the window:

1. Save your AI key and GitHub token.
2. Add a repository. Its code is sent to the AI provider when a pull request is reviewed.
3. Open a pull request on a branch matching the repository's pattern (default `task/*`).
4. Read the draft, edit or remove comments, and post it.

Reviews spend your own tokens. The default model is `claude-sonnet-5-5`, with 1,500,000 tokens per
review and 20 reviews per repository per day, all changeable in settings. The app scans only while
it is open.

## Check the code

```bash
cargo fmt --all --check
```

```bash
cargo clippy --locked --workspace --all-targets -- -D warnings
```

```bash
cargo test --locked --workspace
```

In `ui/`: `npm run build`, `lint`, `format:check`, `typecheck`, `test` and `e2e`. The eval set is
described in `eval/README.md`.

## Check the code in Docker

Each worktree runs its checks in its own Compose project, so parallel agents share no toolchain,
cache, container or port:

```bash
scripts/check-in-docker.sh rust
scripts/check-in-docker.sh ui
scripts/check-in-docker.sh down
```

The script always derives the project name from the worktree folder and a SHA-256 hash of its
path. It copies the tracked files (their working-tree content, so edits are included) into a
per-project volume, so containers never see ignored or untracked files such as `.env`, nor `.git`,
and cannot change the working tree. A new file must be `git add`ed first (`git add -N` is enough).
Only regular files are copied, and a tracked symlink stops the run. Installs (`cargo fetch`, `npm ci --ignore-scripts`) run with network; the
checks themselves run with `network_mode: none`. `target`, the Cargo home and `ui/node_modules` are
per-project volumes, and `down` removes them. Images are pinned by digest (Rust stable image and
Node 24, with the Chromium of the Playwright version in `ui/package-lock.json`); update the digests on purpose.

`rust` runs `cargo fmt`, clippy and the tests of `pr-reviewer-core`, as the CI core job does. `ui`
runs build, lint, format check, typecheck, unit tests and the Playwright e2e. The only writable host
path is `evidence/` in the worktree (git-ignored), which receives the e2e screenshots.

What stays on the host: the app (`src-tauri`, which needs the desktop webview), its SQLite file and
the keychain, so `cargo test --workspace` and `cargo tauri dev` still run on the host. No token is
passed to a container.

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
