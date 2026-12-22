import { useState } from 'react';
import { listRepositories, preferences, savedTokens } from '../settings/api';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Chip } from '../ui/Chip';
import { ErrorRetry } from '../ui/ErrorRetry';
import { Skeleton } from '../ui/Skeleton';
import { useLoaded } from '../ui/useLoaded';
import { useSetupChanged } from './setupChanged';
import './onboarding.css';

export type SetupTarget = 'provider-key' | 'github-token' | 'repository';

interface Step {
  target: SetupTarget;
  label: string;
  action: string;
  done: boolean;
}

async function readSetup(): Promise<Step[]> {
  const [tokens, saved, repositories] = await Promise.all([
    savedTokens(),
    preferences(),
    listRepositories(1),
  ]);
  const providerKey = saved.provider ? tokens.aiKeys?.[saved.provider] : undefined;
  return [
    {
      target: 'provider-key',
      label: 'Choose an AI provider and save its key',
      action: 'Set up provider',
      done: providerKey ?? tokens.aiKey,
    },
    {
      target: 'github-token',
      label: 'Save a GitHub token',
      action: 'Add token',
      done: tokens.githubToken,
    },
    {
      target: 'repository',
      label: 'Watch a repository',
      action: 'Add repository',
      done: repositories.total > 0,
    },
  ];
}

export function Checklist({ open }: { open: (target: SetupTarget) => void }) {
  const { loaded, reload, retry } = useLoaded(readSetup);
  useSetupChanged(reload);
  const [wasIncomplete, setWasIncomplete] = useState(false);

  const steps = loaded.status === 'ready' ? loaded.value : [];
  const complete = loaded.status === 'ready' && steps.every((step) => step.done);

  if (loaded.status === 'ready' && !complete && !wasIncomplete) setWasIncomplete(true);

  if (loaded.status === 'loading') return <Skeleton label="Checking your setup…" lines={1} />;
  if (loaded.status === 'failed') return <ErrorRetry reason={loaded.reason} retry={retry} />;
  if (complete && !wasIncomplete) return null;

  return (
    <div className="checklist-card">
      <Card>
        <section aria-labelledby="setup-heading" className="checklist">
          <h2 id="setup-heading">{complete ? 'Setup complete' : 'Finish setting up'}</h2>
          <ul>
            {steps.map((step) => (
              <li key={step.target}>
                <Chip tone={step.done ? 'success' : 'neutral'}>{step.done ? 'Done' : 'Open'}</Chip>
                <span className={step.done ? 'checklist-done' : undefined}>{step.label}</span>
                {step.done ? null : (
                  <Button variant="secondary" onClick={() => open(step.target)}>
                    {step.action}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        </section>
      </Card>
    </div>
  );
}
