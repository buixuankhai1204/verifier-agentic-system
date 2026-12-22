import { useId, useRef, useState, type SyntheticEvent } from 'react';
import { notifySetupChanged } from '../onboarding/setupChanged';
import {
  aiProviders,
  deleteToken,
  preferences,
  savePreferences,
  saveToken,
  type AiProvider,
  type Preferences,
  type ProviderId,
} from './api';
import { Button } from '../ui/Button';
import { Chip } from '../ui/Chip';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Field } from '../ui/Field';
import { Skeleton } from '../ui/Skeleton';
import { done, failed, Status, type Outcome } from '../ui/Status';
import { useLoaded } from '../ui/useLoaded';

const readProviders = () => Promise.all([aiProviders(), preferences()]);

export function Providers() {
  const { loaded, retry } = useLoaded(readProviders);

  return (
    <section aria-labelledby="providers-heading">
      <h2 id="providers-heading">AI provider</h2>
      <p className="muted">
        The key is checked with its provider, then kept only in the OS keychain.
      </p>
      {loaded.status === 'loading' ? <Skeleton label="Reading providers…" /> : null}
      {loaded.status === 'failed' ? <ErrorRetry reason={loaded.reason} retry={retry} /> : null}
      {loaded.status === 'ready' ? (
        <Ready providers={loaded.value[0]} saved={loaded.value[1]} />
      ) : null}
    </section>
  );
}

interface ProviderFormProps {
  providers: AiProvider[];
  saved: Preferences;
}

function Ready({ providers, saved }: ProviderFormProps) {
  const initial = providers.find((provider) => provider.id === saved.provider) ?? providers[0];
  if (!initial)
    return (
      <p role="alert" className="note danger">
        No AI provider is available.
      </p>
    );
  return <ProviderForm providers={providers} saved={saved} initial={initial} />;
}

function ProviderForm({ providers, saved, initial }: ProviderFormProps & { initial: AiProvider }) {
  const [selected, setSelected] = useState<ProviderId>(initial.id);
  const [model, setModel] = useState(
    saved.provider === initial.id ? saved.model : initial.defaultModel,
  );
  const [keys, setKeys] = useState(() =>
    Object.fromEntries(providers.map((provider) => [provider.id, provider.keySaved])),
  );
  const [key, setKey] = useState('');
  const [busy, setBusy] = useState<'saving' | 'deleting' | null>(null);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const keyInput = useRef<HTMLInputElement>(null);
  const models = useId();
  const current = providers.find((provider) => provider.id === selected) ?? initial;
  const keySaved = keys[selected] ?? false;

  function choose(provider: AiProvider) {
    setSelected(provider.id);
    setModel(provider.defaultModel);
    setKey('');
    setOutcome(null);
  }

  async function submit(event: SyntheticEvent) {
    event.preventDefault();
    setBusy('saving');
    setOutcome(null);
    try {
      if (key !== '') {
        await saveToken('aiKey', key, selected);
        setKey('');
        setKeys({ ...keys, [selected]: true });
        notifySetupChanged();
      }
      const latest = await preferences();
      const stored = await savePreferences({ ...latest, provider: selected, model });
      setModel(stored.model);
      setOutcome(done(`${current.name} is the active provider.`));
      notifySetupChanged();
    } catch (reason) {
      setOutcome(failed(reason));
    }
    setBusy(null);
    keyInput.current?.focus();
  }

  async function removeKey() {
    setBusy('deleting');
    setOutcome(null);
    try {
      await deleteToken('aiKey', selected);
      setKeys({ ...keys, [selected]: false });
      setOutcome(done(`${current.name} key deleted.`));
      notifySetupChanged();
    } catch (reason) {
      setOutcome(failed(reason));
    }
    setBusy(null);
  }

  return (
    <form onSubmit={(event) => void submit(event)}>
      <fieldset className="providers" disabled={busy !== null}>
        <legend>Provider</legend>
        {providers.map((provider) => (
          <label key={provider.id} className="check provider-choice">
            <input
              type="radio"
              name="provider"
              checked={selected === provider.id}
              onChange={() => choose(provider)}
            />
            <span>{provider.name}</span>
            <Chip tone={keys[provider.id] ? 'success' : 'neutral'}>
              {keys[provider.id] ? 'Key saved' : 'No key'}
            </Chip>
          </label>
        ))}
      </fieldset>
      <Field
        label="Model"
        required
        spellCheck={false}
        list={models}
        readOnly={busy !== null}
        value={model}
        onChange={(event) => {
          setModel(event.target.value);
          setOutcome(null);
        }}
      />
      <datalist id={models}>
        {current.suggestedModels.map((suggested) => (
          <option key={suggested} value={suggested} />
        ))}
      </datalist>
      <Field
        ref={keyInput}
        label={`${current.name} key`}
        type="password"
        autoComplete="off"
        spellCheck={false}
        required={!keySaved}
        readOnly={busy !== null}
        data-setup="provider-key"
        hint={keySaved ? 'Saved in the keychain. Leave empty to keep it.' : 'Not saved.'}
        value={key}
        onChange={(event) => {
          setKey(event.target.value);
          setOutcome(null);
        }}
      />
      <div className="actions">
        <Button type="submit" disabled={busy !== null}>
          {busy === 'saving' ? 'Checking…' : 'Test and save'}
        </Button>
        {keySaved ? (
          <Button variant="secondary" disabled={busy !== null} onClick={() => void removeKey()}>
            Delete {current.name} key
          </Button>
        ) : null}
      </div>
      <Status outcome={outcome} />
    </form>
  );
}
