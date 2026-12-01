// Verifies: REQ-CFG-005 REQ-CFG-006
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BUCKET_HEADER, CLIENT_HEADER, CONFIG_PATH, MemoryConfigStorage } from '@tran/core';
import { describe, expect, it, vi } from 'vitest';
import { configStorage, createRemoteConfig, ROLLOUT_ID_KEY, rolloutId } from './remoteConfig.js';

/** `fixtures/flags.json`: the bucket every platform derives from each id. */
const { buckets } = JSON.parse(
  readFileSync(
    join(dirname(fileURLToPath(import.meta.url)), '../../../../../fixtures/flags.json'),
    'utf8'
  )
) as { buckets: { installationId: string; bucket: number }[] };

const BASE = 'http://api.example';

const answer = () =>
  new Response(
    JSON.stringify({
      config_version: 2,
      flags: { notify_me: true },
      client: { minimum_version: null, recommended_version: null },
    }),
    { status: 200 }
  );

/** A storage that refuses everything, like a browser with site data blocked. */
const blocked = {
  getItem: () => {
    throw new DOMException('blocked', 'SecurityError');
  },
  setItem: () => {
    throw new DOMException('blocked', 'SecurityError');
  },
  removeItem: () => {
    throw new DOMException('blocked', 'SecurityError');
  },
};

describe('the stored configuration never breaks the page (REQ-CFG-005)', () => {
  it('passes reads and writes through to Web Storage', () => {
    const storage = configStorage(localStorage);
    storage.setItem('k', 'v');
    expect(localStorage.getItem('k')).toBe('v');
    expect(storage.getItem('k')).toBe('v');
    storage.removeItem('k');
    expect(localStorage.getItem('k')).toBeNull();
  });

  it.each([
    ['blocked', blocked],
    ['missing', null],
  ])('acts as empty when storage is %s', (_n, raw) => {
    const storage = configStorage(raw);
    expect(() => storage.setItem('k', 'v')).not.toThrow();
    expect(() => storage.removeItem('k')).not.toThrow();
    expect(storage.getItem('k')).toBeNull();
  });

  it('defaults to localStorage, and to nothing when the browser refuses access to it', () => {
    configStorage().setItem('k', 'v');
    expect(localStorage.getItem('k')).toBe('v');
    const real = Object.getOwnPropertyDescriptor(globalThis, 'localStorage')!;
    Object.defineProperty(globalThis, 'localStorage', {
      configurable: true,
      get: () => {
        throw new DOMException('blocked', 'SecurityError');
      },
    });
    try {
      expect(configStorage().getItem('k')).toBeNull();
    } finally {
      Object.defineProperty(globalThis, 'localStorage', real);
    }
  });
});

describe('the rollout id is made once, kept, and used for nothing else (REQ-CFG-006)', () => {
  it('makes a random id on first use and keeps it', () => {
    const storage = new MemoryConfigStorage();
    const newId = vi.fn(() => 'id-1');
    expect(rolloutId(storage, newId)).toBe('id-1');
    expect(rolloutId(storage, newId)).toBe('id-1');
    expect(newId).toHaveBeenCalledOnce();
    expect(storage.getItem(ROLLOUT_ID_KEY)).toBe('id-1');
  });

  it('uses the browser random UUID by default', () => {
    expect(rolloutId(new MemoryConfigStorage())).toMatch(/^[0-9a-f-]{36}$/);
  });

  it('has no id when none can be made or kept, so no bucket is sent', () => {
    expect(
      rolloutId(new MemoryConfigStorage(), () => {
        throw new TypeError('crypto.randomUUID needs a secure origin');
      })
    ).toBeNull();
    expect(rolloutId(configStorage(blocked), () => 'id-1')).toBeNull();
  });
});

describe('the page store sends a bucket and never the id (REQ-CFG-006)', () => {
  it.each(buckets.filter((c) => c.installationId === c.installationId.trim()))(
    'id $installationId sends bucket $bucket',
    async ({ installationId, bucket }) => {
      const storage = new MemoryConfigStorage();
      storage.setItem(ROLLOUT_ID_KEY, installationId);
      const fetchFn = vi.fn<typeof fetch>(async () => answer());
      const store = createRemoteConfig({
        baseUrl: BASE,
        client: 'web/1.0.0',
        fetchFn,
        storage,
      });

      expect(await store.fetchInBackground()).toBe(true);

      const [url, init = {}] = fetchFn.mock.calls[0]!;
      const headers = new Headers(init.headers);
      expect(url).toBe(`${BASE}${CONFIG_PATH}`);
      expect(headers.get(CLIENT_HEADER)).toBe('web/1.0.0');
      expect(headers.get(BUCKET_HEADER)).toBe(String(bucket));
      const sent = JSON.stringify([url, [...headers], init.body ?? null]).toLowerCase();
      expect(sent).not.toContain(installationId.toLowerCase());
      expect(store.flags.notifyMe).toBe(true);
    }
  );

  it('sends no bucket without Web Crypto', async () => {
    const fetchFn = vi.fn<typeof fetch>(async () => answer());
    const store = createRemoteConfig({
      baseUrl: BASE,
      client: 'web/1.0.0',
      fetchFn,
      storage: new MemoryConfigStorage(),
      subtle: null,
      newId: () => 'id-1',
    });
    await store.fetchInBackground();
    expect(new Headers(fetchFn.mock.calls[0]![1]!.headers).has(BUCKET_HEADER)).toBe(false);
  });

  it('sends no bucket when no id can be kept, and still fetches', async () => {
    const fetchFn = vi.fn<typeof fetch>(async () => answer());
    const store = createRemoteConfig({
      baseUrl: BASE,
      client: 'web/1.0.0',
      fetchFn,
      storage: configStorage(blocked),
    });
    expect(await store.fetchInBackground()).toBe(true);
    expect(new Headers(fetchFn.mock.calls[0]![1]!.headers).has(BUCKET_HEADER)).toBe(false);
  });

  it('uses the page fetch and Web Storage by default', async () => {
    const fetchFn = vi.fn<typeof fetch>(async () => answer());
    vi.stubGlobal('fetch', fetchFn);
    const store = createRemoteConfig({ baseUrl: BASE, client: 'web/1.0.0' });
    expect(await store.fetchInBackground()).toBe(true);
    expect(fetchFn).toHaveBeenCalledOnce();
    expect(localStorage.getItem(ROLLOUT_ID_KEY)).not.toBeNull();
  });
});
