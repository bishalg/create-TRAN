// Verifies: REQ-CFG-005 REQ-CFG-008
import { act, render, screen, waitFor, within } from '@testing-library/react';
import {
  CONFIG_PATH,
  MemoryConfigStorage,
  RemoteConfigStore,
  ScreenIds,
  STORAGE_KEY_CONFIG,
  STORED_RECORD_SCHEMAS,
} from '@tran/core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createFakeApi, VOTER_SESSION } from '../../tests/helpers/fakeApi.js';
import { App, type AppProps } from './App.js';

const instant: AppProps['retry'] = { sleep: async () => {}, random: () => 0 };

const config = (minimum: string | null, recommended: string | null) => ({
  config_version: 2,
  flags: { notify_me: false },
  client: { minimum_version: minimum, recommended_version: recommended },
});

/** A store whose fetch answers `respond`, so each test decides what the config route says. */
function store(respond: () => Promise<Response>, storage = new MemoryConfigStorage()) {
  const fetch = vi.fn<typeof globalThis.fetch>(() => respond());
  return {
    fetch,
    store: new RemoteConfigStore({
      baseUrl: 'http://api.test',
      storage,
      fetch,
      bucket: 3,
    }),
  };
}

const ok = (body: unknown) => async () => new Response(JSON.stringify(body), { status: 200 });

/** The page is hidden or shown again, as switching tabs does. */
function setVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: state });
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'));
  });
}

function renderApp(remoteConfig: RemoteConfigStore, props: AppProps = {}) {
  vi.stubGlobal('fetch', createFakeApi().fetchFn);
  return render(
    <App retry={instant} initialSession={VOTER_SESSION} remoteConfig={remoteConfig} {...props} />
  );
}

afterEach(() => setVisibility('visible'));

describe('App: configuration never holds the page up (REQ-CFG-005)', () => {
  it('fetches at load and each time the page is shown again, never while hidden', async () => {
    const { fetch, store: remoteConfig } = store(ok(config(null, null)));
    renderApp(remoteConfig);
    expect(screen.getByTestId(ScreenIds.eligibility.checkButton)).toBeVisible();
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    expect(String(fetch.mock.calls[0]![0])).toBe(`http://api.test${CONFIG_PATH}`);

    setVisibility('hidden');
    await act(async () => {});
    expect(fetch).toHaveBeenCalledTimes(1);

    setVisibility('visible');
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(2));
  });

  it('a failed fetch shows nothing and leaves the page as it was', async () => {
    const { fetch, store: remoteConfig } = store(async () => {
      throw new TypeError('Failed to fetch');
    });
    renderApp(remoteConfig);
    await waitFor(() => expect(fetch).toHaveBeenCalled());
    await screen.findByText(/API online/);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.getByTestId(ScreenIds.eligibility.checkButton)).toBeVisible();
  });

  it('stops listening once the app is gone', async () => {
    const { fetch, store: remoteConfig } = store(ok(config(null, null)));
    const { unmount } = renderApp(remoteConfig);
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    unmount();
    setVisibility('visible');
    expect(fetch).toHaveBeenCalledTimes(1);
  });
});

describe('App: the thresholds act like the 426 and the update header (REQ-CFG-008)', () => {
  it('a stored minimum above this build blocks at once, before any product call', () => {
    const storage = new MemoryConfigStorage();
    storage.setItem(
      STORAGE_KEY_CONFIG,
      JSON.stringify({ ...config('999.0.0', null), schema: STORED_RECORD_SCHEMAS.config })
    );
    const { store: remoteConfig } = store(() => new Promise<Response>(() => {}), storage);
    renderApp(remoteConfig);
    expect(screen.getByTestId(ScreenIds.eligibility.updateButton)).toBeVisible();
    expect(screen.queryByTestId(ScreenIds.eligibility.checkButton)).toBeNull();
  });

  it('a fetched recommended version offers the dismissible prompt', async () => {
    const { store: remoteConfig } = store(ok(config(null, '999.0.0')));
    renderApp(remoteConfig);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('A new version is available')).toBeVisible();
    expect(screen.getByTestId(ScreenIds.eligibility.checkButton)).toBeInTheDocument();
  });

  it('a fetched minimum above this build replaces the page with the update screen', async () => {
    const { store: remoteConfig } = store(ok(config('999.0.0', '999.0.0')));
    renderApp(remoteConfig);
    expect(await screen.findByTestId(ScreenIds.eligibility.updateButton)).toBeVisible();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('thresholds this build meets say nothing', async () => {
    const { fetch, store: remoteConfig } = store(ok(config('0.0.1', '0.0.1')));
    renderApp(remoteConfig);
    await waitFor(() => expect(fetch).toHaveBeenCalled());
    await screen.findByText(/API online/);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByTestId(ScreenIds.eligibility.updateButton)).toBeNull();
  });
});
