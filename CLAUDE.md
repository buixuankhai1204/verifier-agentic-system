# CLAUDE.md

Jarvis: a Rust + Tauri desktop app that reviews pull requests the way a senior engineer would,
using the user's own AI and GitHub tokens. The spec is `docs/epics/1-pr-reviewer-desktop-agent/`.
The app is a scaffold: it opens an empty window and the modules are declared but empty.

## Layout

| Path | What |
|---|---|
| `core/` | Rust library (`pr-reviewer-core`), no Tauri dependency |
| `src-tauri/` | Tauri shell: composition root and commands |
| `ui/` | React and Vite |

## Run

`cargo tauri dev` for development. Without the Tauri CLI:
`npm --prefix ui run build && cargo run -p pr-reviewer --features tauri/custom-protocol`.

## Checks

`cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`,
`cargo test --locked --workspace`; in `ui/`: `npm run build`, `lint`, `format:check`,
`typecheck`, `test`, and `e2e` (Playwright with Tauri IPC mocked, screenshots to
`E2E_EVIDENCE_DIR`). Lock files are committed.

## Architecture

Clean Architecture, dependencies pointing inward: `domain` (rules, no framework imports),
`platform/port` (port traits, the transaction handle), `usecase` (one flow per type, owns the
database transaction, no network or git call inside it), `adapter` (sqlite, keychain, github,
gitmirror, anthropic, openai, gemini). Only `src-tauri` wires adapters.

## Conventions

- No code comments. Names and structure carry the intent.
- IDs are UUID. Lists are paginated. Commands return response types built by one mapper.
- Migrations are additive or expand/contract, and an older app must open a newer database.
- Pull request content is untrusted. Tokens never leave the keychain except to their provider.

## Workflow

Bigger than one PR: `/epic`, the user's review of the draft PR, then `/epic-run`, which is the only
approval. One PR: `/issue <n>`. Skills, agents and hooks are in `.claude/`, scripts in `scripts/`.
Run `scripts/setup-labels.sh` once.
