// Typed browser storage helpers. Every reader validates the shape of what came out of storage so a missing,
// damaged, or mismatched value falls back cleanly instead of corrupting the data (for example, object-spreading
// arrays or primitives into `{}`). Compatible with web/src/sync.ts's wire format.

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

function defaultStorage(): StorageLike | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

function readRaw(key: string, storage: StorageLike | null): string | null {
  if (!storage) return null;
  try {
    return storage.getItem(key);
  } catch {
    return null;
  }
}

/// Read a JSON object merged over `fallback`. Rejects arrays, null, and primitives.
export function loadObject<T extends object>(key: string, fallback: T, storage: StorageLike | null = defaultStorage()): T {
  const raw = readRaw(key, storage);
  if (raw === null) return { ...fallback };
  try {
    const parsed: unknown = JSON.parse(raw);
    if (parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed)) {
      return { ...fallback, ...(parsed as Partial<T>) };
    }
  } catch {
    /* damaged JSON falls back */
  }
  return { ...fallback };
}

/// Read a JSON array, falling back if the stored value is missing, damaged, or not an array.
export function loadArray<T>(key: string, fallback: readonly T[] = [], storage: StorageLike | null = defaultStorage()): T[] {
  const raw = readRaw(key, storage);
  if (raw === null) return [...fallback];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed)) return parsed as T[];
  } catch {
    /* damaged JSON falls back */
  }
  return [...fallback];
}

/// Read a finite number stored as JSON (e.g. `1200` or `0`), falling back on non-numeric or damaged values.
export function loadNumber(key: string, fallback: number, storage: StorageLike | null = defaultStorage()): number {
  const raw = readRaw(key, storage);
  if (raw === null || raw.trim() === '') return fallback;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed === 'number' && Number.isFinite(parsed)) return parsed;
  } catch {
    /* damaged JSON falls back */
  }
  return fallback;
}

/// Read a string, accepting both raw strings (as written by `saveValue`) and JSON-encoded strings for
/// backwards compatibility with existing browsers and synced saves.
export function loadString(key: string, fallback = '', storage: StorageLike | null = defaultStorage()): string {
  const raw = readRaw(key, storage);
  if (raw === null) return fallback;
  if (raw.length >= 2 && raw.startsWith('"') && raw.endsWith('"')) {
    try {
      const parsed: unknown = JSON.parse(raw);
      if (typeof parsed === 'string') return parsed;
    } catch {
      /* treat as raw string */
    }
  }
  return raw;
}

/// Write a value to storage. Strings are stored verbatim (matching sync.ts and pre-existing keys such as
/// `apex.nick`, `apex.track`, and `apex.style`); everything else is JSON-encoded.
export function saveValue(key: string, value: unknown, storage: StorageLike | null = defaultStorage()): void {
  if (!storage || value === undefined) return;
  try {
    storage.setItem(key, typeof value === 'string' ? value : JSON.stringify(value));
  } catch {
    /* private mode or quota exceeded: value won't persist */
  }
}
