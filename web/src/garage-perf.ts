// Session-scoped performance cache and single-slot latest-only coalescer for Dawn Garage test-strip requests.
import type { Setup } from './garage.ts';

export type PerfSheet = Record<string, number>;

export class PerfCancelledError extends Error {
  constructor() {
    super('Performance evaluation superseded');
    this.name = 'PerfCancelledError';
  }
}

export function isPerfCancelled(err: unknown): boolean {
  return err instanceof PerfCancelledError;
}

/// Deterministic cache key from the base vehicle JSON and normalized setup entries.
export function setupCacheKey(baseVehicle: string, setup: Setup): string {
  const entries = Object.entries(setup)
    .filter(([, v]) => Boolean(v))
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return JSON.stringify([baseVehicle, entries]);
}

interface PendingJob {
  readonly key: string;
  readonly run: () => Promise<PerfSheet>;
  readonly resolve: (value: PerfSheet) => void;
  readonly reject: (err: unknown) => void;
}

/// Caches in-flight and resolved Dawn Garage performance promises per session while ensuring at most one
/// uncached worker simulation runs at a time, coalescing queued requests to the latest selection only.
export class GaragePerfCache {
  private readonly cache = new Map<string, Promise<PerfSheet>>();
  private readonly maxEntries: number;
  private active = false;
  private pending: PendingJob | null = null;

  constructor(maxEntries = 64) {
    this.maxEntries = maxEntries;
  }

  get size(): number {
    return this.cache.size;
  }

  has(baseVehicle: string, setup: Setup): boolean {
    return this.cache.has(setupCacheKey(baseVehicle, setup));
  }

  get(baseVehicle: string, setup: Setup, evaluate: () => Promise<PerfSheet>): Promise<PerfSheet> {
    const key = setupCacheKey(baseVehicle, setup);
    const cached = this.cache.get(key);
    if (cached) return cached;

    let raw: Promise<PerfSheet>;
    if (!this.active) {
      this.active = true;
      raw = this.execute(evaluate);
    } else {
      this.cancelPending();
      raw = new Promise<PerfSheet>((resolve, reject) => {
        this.pending = { key, run: evaluate, resolve, reject };
      });
    }

    const tracked = raw.catch((err) => {
      if (this.cache.get(key) === tracked) this.cache.delete(key);
      throw err;
    });
    this.evictIfFull();
    this.cache.set(key, tracked);
    return tracked;
  }

  /// Discard any queued unstarted performance request so newer cached selections or next-night starts do not wait on it.
  cancelPending(): void {
    const prev = this.pending;
    if (!prev) return;
    this.pending = null;
    this.cache.delete(prev.key);
    prev.reject(new PerfCancelledError());
  }

  /// Clear all cached setups and discard any queued request (e.g. when baseVehicle changes).
  clear(): void {
    this.cancelPending();
    this.cache.clear();
  }

  private execute(evaluate: () => Promise<PerfSheet>): Promise<PerfSheet> {
    let p: Promise<PerfSheet>;
    try {
      p = evaluate();
    } catch (err) {
      p = Promise.reject(err);
    }
    return p.then(
      (value) => {
        this.drain();
        return value;
      },
      (err) => {
        this.drain();
        throw err;
      },
    );
  }

  private drain(): void {
    const next = this.pending;
    if (!next) {
      this.active = false;
      return;
    }
    this.pending = null;
    this.execute(next.run).then(next.resolve, next.reject);
  }

  private evictIfFull(): void {
    if (this.cache.size < this.maxEntries) return;
    const oldest = this.cache.keys().next().value;
    if (oldest !== undefined) this.cache.delete(oldest);
  }
}
