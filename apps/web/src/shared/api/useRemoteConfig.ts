import { useEffect } from 'react';
import { type RemoteConfigStore, type StandingSignal, thresholdSignal } from '@tran/core';
import { WEB_CLIENT } from './clientIdentity.js';

/**
 * Keeps the page's remote configuration fresh without ever waiting for it (REQ-CFG-005): a fetch in
 * the background when the page loads and each time it becomes visible again, the stored answer in
 * use meanwhile, and a failure shown nowhere. The client thresholds of the stored and of each new
 * answer go to `onStanding`, the place a `426` or the update header already reach, so an outdated
 * build learns it at load (REQ-CFG-008).
 */
export function useRemoteConfig(
  store: RemoteConfigStore | undefined,
  onStanding: (signal: StandingSignal) => void
): void {
  useEffect(() => {
    if (!store) return;
    const act = () => {
      const signal = thresholdSignal(WEB_CLIENT, store.getClientThresholds());
      if (signal) onStanding(signal);
    };
    const refresh = () => {
      if (document.visibilityState === 'visible') void store.fetchInBackground();
    };
    act();
    const unsubscribe = store.subscribe(act);
    refresh();
    document.addEventListener('visibilitychange', refresh);
    return () => {
      unsubscribe();
      document.removeEventListener('visibilitychange', refresh);
    };
  }, [store, onStanding]);
}
