import { notifySetupChanged } from '../onboarding/setupChanged';
import { useId, useRef, useState, type SyntheticEvent } from 'react';
import { deleteToken, savedTokens, saveToken, type TokenKind } from './api';
import { done, failed, Status, type Outcome } from '../ui/Status';
import { ErrorRetry } from '../ui/ErrorRetry';
import { useLoaded } from '../ui/useLoaded';

export function Tokens() {
  const { loaded, retry } = useLoaded(savedTokens);

  return (
    <section aria-labelledby="tokens-heading">
      <h2 id="tokens-heading">GitHub</h2>
      <p className="muted">The token is checked with GitHub, then kept only in the OS keychain.</p>
      {loaded.status === 'loading' ? <p>Reading the keychain…</p> : null}
      {loaded.status === 'failed' ? <ErrorRetry reason={loaded.reason} retry={retry} /> : null}
      {loaded.status === 'ready' ? (
        <>
          <TokenForm
            kind="githubToken"
            label="GitHub token"
            initiallySaved={loaded.value.githubToken}
          />
        </>
      ) : null}
    </section>
  );
}

interface TokenFormProps {
  kind: TokenKind;
  label: string;
  initiallySaved: boolean;
}

function TokenForm({ kind, label, initiallySaved }: TokenFormProps) {
  const [saved, setSaved] = useState(initiallySaved);
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState<'saving' | 'deleting' | null>(null);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const input = useRef<HTMLInputElement>(null);
  const state = useId();

  async function change(work: 'saving' | 'deleting') {
    setBusy(work);
    setOutcome(null);
    try {
      if (work === 'saving') {
        await saveToken(kind, token);
        setToken('');
        setSaved(true);
        setOutcome(done(`${label} saved.`));
        notifySetupChanged();
      } else {
        await deleteToken(kind);
        setSaved(false);
        setOutcome(done(`${label} deleted.`));
        notifySetupChanged();
      }
    } catch (reason) {
      setOutcome(failed(reason));
    }
    setBusy(null);
    input.current?.focus();
  }

  function submit(event: SyntheticEvent) {
    event.preventDefault();
    void change('saving');
  }

  return (
    <form onSubmit={submit}>
      <label>
        {label}
        <input
          ref={input}
          type="password"
          autoComplete="off"
          spellCheck={false}
          required
          data-setup={kind === 'githubToken' ? 'github-token' : undefined}
          readOnly={busy !== null}
          value={token}
          aria-describedby={state}
          onChange={(event) => {
            setToken(event.target.value);
            setOutcome(null);
          }}
        />
      </label>
      <p id={state} className="muted">
        {saved ? 'Saved in the keychain. Saving again replaces it.' : 'Not saved.'}
      </p>
      <div className="actions">
        <button type="submit" disabled={busy !== null}>
          {busy === 'saving' ? `Checking ${label}…` : `Save ${label}`}
        </button>
        {saved ? (
          <button
            type="button"
            className="secondary"
            disabled={busy !== null}
            onClick={() => void change('deleting')}
          >
            Delete {label}
          </button>
        ) : null}
      </div>
      <Status outcome={outcome} />
    </form>
  );
}
