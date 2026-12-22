import { useId, useRef, useState, type SyntheticEvent } from 'react';
import { aiProviders, preferences, savePreferences, type Preferences } from './api';
import { Field } from '../ui/Field';
import { done, failed, Status, type Outcome } from '../ui/Status';
import { ErrorRetry } from '../ui/ErrorRetry';
import { useLoaded } from '../ui/useLoaded';

const LARGEST_LIMIT = 4_294_967_295;

const MODEL_REQUIRED = 'Name a model, or switch routing off.';

async function readPreferences() {
  const [saved, providers] = await Promise.all([preferences(), aiProviders().catch(() => [])]);
  const active = providers.find((provider) => provider.id === saved.provider);
  return { saved, suggestions: active?.suggestedModels ?? [] };
}

export function PreferencesSection() {
  const { loaded, retry } = useLoaded(readPreferences);

  return (
    <section aria-labelledby="preferences-heading">
      <h2 id="preferences-heading">Review preferences</h2>
      {loaded.status === 'loading' ? <p>Loading preferences…</p> : null}
      {loaded.status === 'failed' ? <ErrorRetry reason={loaded.reason} retry={retry} /> : null}
      {loaded.status === 'ready' ? (
        <PreferencesForm initial={loaded.value.saved} suggestions={loaded.value.suggestions} />
      ) : null}
    </section>
  );
}

const asText = (values: Preferences) => ({
  tokenBudget: String(values.tokenBudget),
  dailyReviewLimit: String(values.dailyReviewLimit),
  scanIntervalMinutes: String(values.scanIntervalMinutes ?? 5),
  autoScan: values.autoScan ?? true,
  smartRouting: values.smartRouting ?? false,
  modelLow: values.modelLow ?? '',
  modelHigh: values.modelHigh ?? '',
});

function PreferencesForm({
  initial,
  suggestions,
}: {
  initial: Preferences;
  suggestions: string[];
}) {
  const [edited, setEdited] = useState(() => asText(initial));
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const [checked, setChecked] = useState(false);
  const budget = useRef<HTMLInputElement>(null);
  const suggestionsId = useId();
  const low = useRef<HTMLInputElement>(null);
  const high = useRef<HTMLInputElement>(null);
  const blank = (value: string) => value.trim() === '';
  const lowMissing = checked && edited.smartRouting && blank(edited.modelLow);
  const highMissing = checked && edited.smartRouting && blank(edited.modelHigh);

  function edit(change: Partial<typeof edited>) {
    setEdited({ ...edited, ...change });
    setOutcome(null);
  }

  async function submit(event: SyntheticEvent) {
    event.preventDefault();
    setChecked(true);
    if (edited.smartRouting && (blank(edited.modelLow) || blank(edited.modelHigh))) {
      (blank(edited.modelLow) ? low : high).current?.focus();
      return;
    }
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
        smartRouting: edited.smartRouting,
        modelLow: edited.modelLow.trim(),
        modelHigh: edited.modelHigh.trim(),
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
      <fieldset>
        <legend>Routing by pull request size</legend>
        <label className="check">
          <input
            type="checkbox"
            disabled={busy}
            checked={edited.smartRouting}
            onChange={(event) => edit({ smartRouting: event.target.checked })}
          />
          Route by pull request size
        </label>
        <Field
          ref={low}
          label="Small pull requests use"
          spellCheck={false}
          list={suggestionsId}
          readOnly={busy}
          aria-invalid={lowMissing}
          hint={lowMissing ? MODEL_REQUIRED : undefined}
          value={edited.modelLow}
          onChange={(event) => edit({ modelLow: event.target.value })}
        />
        <p className="muted">Medium pull requests use the model chosen under Provider above.</p>
        <Field
          ref={high}
          label="Large pull requests use"
          spellCheck={false}
          list={suggestionsId}
          readOnly={busy}
          aria-invalid={highMissing}
          hint={highMissing ? MODEL_REQUIRED : undefined}
          value={edited.modelHigh}
          onChange={(event) => edit({ modelHigh: event.target.value })}
        />
        <datalist id={suggestionsId}>
          {suggestions.map((suggested) => (
            <option key={suggested} value={suggested} />
          ))}
        </datalist>
      </fieldset>
      <div className="actions">
        <button type="submit" disabled={busy}>
          Save preferences
        </button>
      </div>
      <Status outcome={outcome} />
    </form>
  );
}
