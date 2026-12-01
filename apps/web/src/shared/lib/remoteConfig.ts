/**
 * The web's remote configuration (spec 029, ADR-0048): one store for the page, made at start by
 * `main.tsx` with the API's real address. It keeps the last answer in Web Storage, beside a random
 * id the web makes for one purpose only: deriving the rollout bucket (REQ-CFG-006). Neither is a
 * credential or personal (REQ-CFG-010, REQ-SEC-018); the id never leaves the browser, only the
 * bucket the Rust rule derives from it does.
 */
import {
  type ConfigStorage,
  clientFetch,
  deriveBucket,
  RemoteConfigStore,
  RETRY_POLICY,
  timedFetch,
} from '@tran/core';

/** The random id the bucket is derived from; never sent anywhere. */
export const ROLLOUT_ID_KEY = 'tran.rolloutId';

type Storage = Pick<globalThis.Storage, 'getItem' | 'setItem' | 'removeItem'>;

/** `localStorage`, or nothing when the browser blocks it (private browsing). */
function browserStorage(): Storage | null {
  try {
    return globalThis.localStorage;
  } catch {
    return null;
  }
}

/**
 * Web Storage that never throws: a blocked or full storage keeps the configuration for this
 * visit only (REQ-CFG-005).
 */
export function configStorage(storage: Storage | null = browserStorage()): ConfigStorage {
  const attempt = <T>(action: () => T, fallback: T): T => {
    try {
      return storage ? action() : fallback;
    } catch {
      return fallback;
    }
  };
  return {
    getItem: (key) => attempt(() => storage!.getItem(key), null),
    setItem: (key, value) => attempt(() => storage!.setItem(key, value), undefined),
    removeItem: (key) => attempt(() => storage!.removeItem(key), undefined),
  };
}

/** The id kept for the bucket, made on first use; `null` when it cannot be kept or made. */
export function rolloutId(
  storage: ConfigStorage = configStorage(),
  newId: () => string = () => globalThis.crypto.randomUUID()
): string | null {
  const kept = storage.getItem(ROLLOUT_ID_KEY);
  if (kept) return kept;
  let id: string;
  try {
    id = newId();
  } catch {
    return null; // No secure random source (an insecure origin): no bucket is sent.
  }
  storage.setItem(ROLLOUT_ID_KEY, id);
  // Only an id that persists gives a stable bucket; one that would change each visit is not used.
  return storage.getItem(ROLLOUT_ID_KEY) === id ? id : null;
}

export interface RemoteConfigOptions {
  baseUrl: string;
  /** `X-Tran-Client`, as every other request sends it (REQ-VER-004). */
  client: string;
  fetchFn?: typeof fetch;
  storage?: ConfigStorage;
  /** Web Crypto, or `null` where it is missing; injected in tests. */
  subtle?: SubtleCrypto | null;
  newId?: () => string;
}

/**
 * The page's store: the API client's own fetch (client header, deadline, error classes) and the
 * bucket derived by the Rust rule's TypeScript twin, pinned by `fixtures/flags.json`.
 */
export function createRemoteConfig({
  baseUrl,
  client,
  fetchFn = globalThis.fetch.bind(globalThis),
  storage = configStorage(),
  subtle,
  newId,
}: RemoteConfigOptions): RemoteConfigStore {
  const id = rolloutId(storage, newId);
  return new RemoteConfigStore({
    baseUrl,
    storage,
    fetch: timedFetch(clientFetch(fetchFn, { client }), RETRY_POLICY.requestTimeoutMs),
    bucket: id === null ? null : deriveBucket(id, subtle),
  });
}
