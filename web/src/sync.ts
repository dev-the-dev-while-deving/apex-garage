// Save sync: what a signed-in player's devices share through their account (web/src/account.ts sends it).
// The save is a snapshot of the game's own browser storage. When two devices both changed it since they last
// agreed, the two are merged: saved builds, imported parts and custom tracks are put together, the faster ghost
// and the longer endless run are kept, and for settings this device wins (it is the one in the player's hands).

import { cleanProgress, mergeProgress } from './career.ts';
import { cleanBests, mergeBests } from './daily.ts';
import { mergeFriends, thisWeek } from './friends.ts';

export interface Store {
  get(key: string): string | null;
  set(key: string, value: string): void;
  keys(): string[];
}

export interface Snapshot { v: 1; keys: Record<string, string> }

/// The keys that travel. Not: the browser's player id, the account itself, or caches the game rebuilds.
const KEYS = [
  'apex.assists', 'apex.build', 'apex.car', 'apex.career', 'apex.collection', 'apex.conditions', 'apex.daily', 'apex.friends', 'apex.weekly',
  'apex.endless.best', 'apex.nick', 'apex.paint', 'apex.parts', 'apex.race', 'apex.settings', 'apex.style', 'apex.track', 'apex.tracks',
];
const GHOST = 'apex.ghost.';

export const synced = (k: string) => KEYS.includes(k) || k.startsWith(GHOST);

export function snapshot(store: Store): Snapshot {
  const keys: Record<string, string> = {};
  for (const k of store.keys()) {
    if (!synced(k)) continue;
    const v = store.get(k);
    if (v !== null) keys[k] = v;
  }
  return { v: 1, keys };
}

/// A short fingerprint of a snapshot, to tell whether a device changed anything since the last sync.
export function fingerprint(s: Snapshot): string {
  const text = Object.keys(s.keys).sort().map((k) => `${k}\u0000${s.keys[k]}`).join('\u0001');
  let h1 = 0x811c9dc5, h2 = 0x01000193;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    h1 = Math.imul(h1 ^ c, 0x01000193);
    h2 = Math.imul(h2 ^ c, 0x5bd1e995);
  }
  return `${(h1 >>> 0).toString(36)}${(h2 >>> 0).toString(36)}`;
}

function parse<T>(text: string | undefined, fallback: T): T {
  try {
    return text === undefined ? fallback : (JSON.parse(text) as T);
  } catch {
    return fallback;
  }
}

type Merger = (mine: string | undefined, theirs: string | undefined) => string | undefined;

/// Lists of things with ids: everything from both, and for an id on both, the newer (`at`) or else mine.
const byId: Merger = (mine, theirs) => {
  const a = parse<{ id?: string; at?: number }[]>(mine, []);
  const b = parse<{ id?: string; at?: number }[]>(theirs, []);
  if (!Array.isArray(a) || !Array.isArray(b)) return mine ?? theirs;
  const out = new Map<string, { id?: string; at?: number }>();
  for (const x of b) if (x && typeof x.id === 'string') out.set(x.id, x);
  for (const x of a) {
    if (!x || typeof x.id !== 'string') continue;
    const o = out.get(x.id);
    if (!o || (x.at ?? 0) >= (o.at ?? 0)) out.set(x.id, x);
  }
  return JSON.stringify([...out.values()]);
};

const MERGE: Record<string, Merger> = {
  'apex.collection': byId,
  'apex.tracks': byId,
  'apex.parts': (mine, theirs) => JSON.stringify({ ...parse(theirs, {}), ...parse(mine, {}) }),
  'apex.career': (mine, theirs) =>
    JSON.stringify(mergeProgress(cleanProgress(parse(mine, null)), cleanProgress(parse(theirs, null)))),
  'apex.daily': (mine, theirs) => {
    const day = Math.floor(Date.now() / 86_400_000);
    return JSON.stringify(mergeBests(cleanBests(parse(mine, {}), day), cleanBests(parse(theirs, {}), day)));
  },
  'apex.weekly': (mine, theirs) => {
    const week = thisWeek();
    return JSON.stringify(mergeBests(cleanBests(parse(mine, {}), week), cleanBests(parse(theirs, {}), week)));
  },
  'apex.friends': (mine, theirs) => JSON.stringify(mergeFriends(parse(mine, []), parse(theirs, []))),
  'apex.endless.best': (mine, theirs) => String(Math.max(Number(parse(mine, 0)) || 0, Number(parse(theirs, 0)) || 0)),
};

const ghost: Merger = (mine, theirs) => {
  const t = (s: string | undefined) => parse<{ time?: number } | null>(s, null)?.time ?? Infinity;
  return t(theirs) < t(mine) ? theirs : mine;
};

/// Put two snapshots together (see the top of this file).
export function merge(mine: Snapshot, theirs: Snapshot): Snapshot {
  const keys: Record<string, string> = { ...theirs.keys };
  for (const [k, v] of Object.entries(mine.keys)) {
    const f = MERGE[k] ?? (k.startsWith(GHOST) ? ghost : null);
    const m = f ? f(v, theirs.keys[k]) : v;
    if (m !== undefined) keys[k] = m;
  }
  return { v: 1, keys };
}

/// What a sync should do, from what changed since the devices last agreed (`base` is the fingerprint then):
/// take the account's save, send ours, merge both, or nothing.
export function plan(local: Snapshot, remote: Snapshot | null, base: string, remoteRev: number, knownRev: number):
  'take' | 'send' | 'merge' | 'none' {
  const localChanged = fingerprint(local) !== base;
  if (!remote) return 'send';
  const remoteChanged = remoteRev !== knownRev;
  if (!remoteChanged) return localChanged ? 'send' : 'none';
  if (!localChanged) return 'take';
  return 'merge';
}

/// Write a snapshot into the store (keys it doesn't have are left alone). Answers whether anything changed.
export function apply(store: Store, s: Snapshot): boolean {
  let changed = false;
  for (const [k, v] of Object.entries(s.keys)) {
    if (!synced(k) || store.get(k) === v) continue;
    store.set(k, v);
    changed = true;
  }
  return changed;
}
