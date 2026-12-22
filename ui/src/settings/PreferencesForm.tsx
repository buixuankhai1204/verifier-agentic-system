import { useRef, useState, type SyntheticEvent } from 'react';
import { preferences, savePreferences, type Preferences } from './api';
import { done, failed, Status, type Outcome } from '../ui/Status';
import { ErrorRetry } from '../ui/ErrorRetry';
import { useLoaded } from '../ui/useLoaded';

const LARGEST_LIMIT = 4_294_967_295;

export function PreferencesSection() {
  const { loaded, retry } = useLoaded(preferences);

  return (
    <section aria-labelledby="preferences-heading">
      <h2 id="preferences-heading">Review preferences</h2>
      {loaded.status === 'loading' ? <p>Loading preferences…</p> : null}
      {loaded.status === 'failed' ? <ErrorRetry reason={loaded.reason} retry={retry} /> : null}
      {loaded.status === 'ready' ? <PreferencesForm initial={loaded.value} /> : null}
    </section>
  );
}

const asText = (values: Preferences) => ({
  tokenBudget: String(values.tokenBudget),
  dailyReviewLimit: String(values.dailyReviewLimit),
  scanIntervalMinutes: String(values.scanIntervalMinutes ?? 5),
  autoScan: values.autoScan ?? true,
});

function PreferencesForm({ initial }: { initial: Preferences }) {
  const [edited, setEdited] = useState(() => asText(initial));
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const budget = useRef<HTMLInputElement>(null);

  function edit(change: Partial<typeof edited>) {
    setEdited({ ...edited, ...change });
    setOutcome(null);
  }

  async function submit(event: SyntheticEvent) {
    event.preventDefault();
    setBusy(true);
    setOutcome(null);
    try {
      const latest = await preferences();
      const saved = await savePreferences({
        ...latest,
        tokenBudget: Number(edited.tokenBudget),
        dailyReviewLimit: Number(edited.dailyReviewLimit),
        scanIntervalMinutes: Number(edited.scanIntervalMinutes),
        autoScan: edited.autoScan,
      });
      setEdited(asText(saved));
      setOutcome(done('Preferences saved.'));
    } catch (reason) {
      setOutcome(failed(reason));
    }
    setBusy(false);
    budget.current?.focus();
  }

  return (
    <form onSubmit={(event) => void submit(event)}>
      <label>
        Token budget per review
        <input
          ref={budget}
          type="number"
          required
          min={1}
          max={Number.MAX_SAFE_INTEGER}
          step={1}
          readOnly={busy}
          value={edited.tokenBudget}
          onChange={(event) => edit({ tokenBudget: event.target.value })}
        />
      </label>
      <label>
        Reviews per repository per day
        <input
          type="number"
          required
          min={1}
          max={LARGEST_LIMIT}
          step={1}
          readOnly={busy}
          value={edited.dailyReviewLimit}
          onChange={(event) => edit({ dailyReviewLimit: event.target.value })}
        />
      </label>
      <label>
        Minutes between scans
        <input
          type="number"
          required
          min={1}
          max={1440}
          step={1}
          readOnly={busy}
          value={edited.scanIntervalMinutes}
          onChange={(event) => edit({ scanIntervalMinutes: event.target.value })}
        />
      </label>
      <label className="check">
        <input
          type="checkbox"
          disabled={busy}
          checked={edited.autoScan}
          onChange={(event) => edit({ autoScan: event.target.checked })}
        />
        Scan for new pull requests automatically
      </label>
      <div className="actions">
        <button type="submit" disabled={busy}>
          Save preferences
        </button>
      </div>
      <Status outcome={outcome} />
    </form>
  );
}
