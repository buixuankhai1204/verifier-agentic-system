import { useEffect } from 'react';

const SETUP_CHANGED = 'jarvis:setup-changed';

export const notifySetupChanged = () => window.dispatchEvent(new Event(SETUP_CHANGED));

export function useSetupChanged(listener: () => void) {
  useEffect(() => {
    window.addEventListener(SETUP_CHANGED, listener);
    return () => window.removeEventListener(SETUP_CHANGED, listener);
  }, [listener]);
}
