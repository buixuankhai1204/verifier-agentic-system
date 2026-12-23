import { useEffect, useRef, useState } from 'react';
import { Checklist, type SetupTarget } from '../onboarding/Checklist';
import { LessonsScreen } from '../lessons/LessonsScreen';
import { Reviews } from '../reviews/Reviews';
import { SettingsScreen } from '../settings/SettingsScreen';
import './shell.css';

const views = [
  { id: 'reviews', label: 'Reviews' },
  { id: 'lessons', label: 'Lessons' },
  { id: 'settings', label: 'Settings' },
] as const;

const FOCUS_WAIT_MS = 10_000;

type ViewId = (typeof views)[number]['id'];

export function Shell() {
  const [view, setView] = useState<ViewId>('reviews');
  const main = useRef<HTMLElement>(null);
  const [focusRequest, setFocusRequest] = useState<{ target: SetupTarget } | null>(null);

  useEffect(() => {
    const container = main.current;
    if (focusRequest === null || container === null) return;
    const focusTarget = () => {
      const field = container.querySelector<HTMLElement>(`[data-setup="${focusRequest.target}"]`);
      field?.focus();
      return field !== null;
    };
    if (focusTarget()) return;
    const observer = new MutationObserver(() => {
      if (focusTarget()) observer.disconnect();
    });
    observer.observe(container, { childList: true, subtree: true });
    const giveUp = setTimeout(() => observer.disconnect(), FOCUS_WAIT_MS);
    return () => {
      observer.disconnect();
      clearTimeout(giveUp);
    };
  }, [focusRequest]);

  function openSetup(target: SetupTarget) {
    setView('settings');
    setFocusRequest({ target });
  }

  function open(next: ViewId) {
    setFocusRequest(null);
    setView(next);
    main.current?.focus();
  }

  return (
    <div className="shell">
      <header className="shell-bar">
        <h1>Jarvis</h1>
        <nav aria-label="Views">
          <ul>
            {views.map(({ id, label }) => (
              <li key={id}>
                <button
                  type="button"
                  className="shell-link"
                  aria-current={view === id ? 'page' : undefined}
                  onClick={() => open(id)}
                >
                  {label}
                </button>
              </li>
            ))}
          </ul>
        </nav>
      </header>
      <main ref={main} tabIndex={-1}>
        <Checklist open={openSetup} />
        <div hidden={view !== 'reviews'}>
          <Reviews />
        </div>
        <div hidden={view !== 'lessons'}>
          <LessonsScreen shown={view === 'lessons'} />
        </div>
        <div hidden={view !== 'settings'}>
          <SettingsScreen />
        </div>
      </main>
    </div>
  );
}
