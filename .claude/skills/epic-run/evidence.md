# Task evidence

Each task's **Evidence** line in `tasks.md` names what must be shown: screenshot names in
backticks, or none with a reason and no backticks. Proof lives in `docs/epics/<id>/evidence/T<k>/`.

Screenshots come from Playwright on the UI in a browser, with Tauri IPC mocked
(`ui/e2e/support/evidence.ts` writes to `E2E_EVIDENCE_DIR`):

```bash
E2E_EVIDENCE_DIR="$PWD/docs/epics/<id>/evidence/T<k>" npm --prefix ui run e2e
python3 scripts/evidence.py check --epic <id> --task T<k>
```

Commit the named images only. Never commit a trace, a video, a key or a token.
