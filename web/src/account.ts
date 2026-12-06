// Accounts: a player's devices share their saves (see sync.ts) and their rating, and the share hub knows who
// shared and rated what. No email or password: the account is a random id and secret made in this browser, and
// the "sync code" (the two together) signs another device in. The server keeps only a hash of the secret.
// A sign-in provider (email, Google, Apple) can be added later in front of the same accounts.

import { diagnose } from './notice.ts';
import { serverUrl, playerId } from './online.ts';
import { snapshot, merge, plan, apply, fingerprint, type Store, type Snapshot } from './sync.ts';

const KEY = 'apex.account';
const BASE = 'apex.sync.base';
const REV = 'apex.sync.rev';

export interface Me { id: string; name: string; created: number }

const hex = (n: number) => Array.from(crypto.getRandomValues(new Uint8Array(n)), (b) => b.toString(16).padStart(2, '0')).join('');

function read(k: string): string | null {
  try { return localStorage.getItem(k); } catch { return null; }
}
function write(k: string, v: string | null) {
  try { v === null ? localStorage.removeItem(k) : localStorage.setItem(k, v); } catch { /* storage blocked */ }
}

export const browserStore: Store = {
  get: read,
  set: (k, v) => write(k, v),
  keys: () => {
    try { return Object.keys(localStorage); } catch { return []; }
  },
};

/// This device's account token, or null when signed out.
export function token(): string | null {
  const t = read(KEY);
  return t && /^[0-9a-f]{32}\.[0-9a-f]{64}$/.test(t) ? t : null;
}

export const signedIn = () => token() !== null && !!serverUrl();

export class ApiError extends Error {
  constructor(message: string, readonly status: number, readonly body: Record<string, unknown> = {}) { super(message); }
}

/// Call the server: JSON in and out, with the account token when there is one.
export async function api<T>(method: string, path: string, body?: unknown): Promise<T> {
  if (!serverUrl()) throw new ApiError('The game server is not switched on for this copy of the game yet.', 0);
  const headers: Record<string, string> = {};
  const t = token();
  if (t) headers.authorization = `Bearer ${t}`;
  if (body !== undefined) headers['content-type'] = 'application/json';
  let r: Response;
  try {
    r = await fetch(`${serverUrl()}${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch {
    void diagnose(serverUrl());
    throw new ApiError("Couldn't reach the game server.", 0);
  }
  const out = (await r.json().catch(() => ({}))) as Record<string, unknown>;
  if (!r.ok) {
    if (r.status >= 500 || out.status === 'limit') void diagnose(serverUrl(), r.status, out);
    throw new ApiError(String(out.error ?? `The server answered ${r.status}.`), r.status, out);
  }
  return out as T;
}

/// Make an account for this browser. It takes over this browser's player id, so the rating earned so far
/// comes with it.
export async function createAccount(name: string): Promise<Me> {
  let id = playerId() || hex(16);
  const secret = hex(32);
  try {
    await api('POST', '/account', { id, secret, name });
  } catch (e) {
    // This browser's id already belongs to an account (one made here before, then signed out): use a new id.
    if (!(e instanceof ApiError) || e.status !== 409) throw e;
    id = hex(16);
    await api('POST', '/account', { id, secret, name });
  }
  write(KEY, `${id}.${secret}`);
  write('apex.pid', id);
  write(BASE, null);
  write(REV, null);
  return me();
}

export const me = () => api<Me>('GET', '/account');

/// Sign this device in with a sync code from another device. Answers the account.
export async function signInWithCode(code: string): Promise<Me> {
  const t = code.replace(/\s+/g, '').toLowerCase();
  if (!/^[0-9a-f]{32}\.[0-9a-f]{64}$/.test(t)) throw new ApiError('That is not a sync code.', 400);
  const before = read(KEY);
  write(KEY, t);
  try {
    const who = await me();
    write('apex.pid', who.id);
    write(BASE, null);
    write(REV, null);
    return who;
  } catch (e) {
    write(KEY, before);
    throw e instanceof ApiError && e.status === 401 ? new ApiError('That sync code is not right, or its account was deleted.', 401) : e;
  }
}

/// Sign this device out. Its saves stay here; it gets a fresh browser id, so it races unrated until signed in.
export function signOut() {
  write(KEY, null);
  write(BASE, null);
  write(REV, null);
  write('apex.pid', null);
  playerId();
}

export const rename = (name: string) => api<Me>('POST', '/account/name', { name });

/// Delete the account on the server: its saved game, shared builds, votes and rating. This device keeps its saves.
export async function deleteAccount() {
  await api('DELETE', '/account');
  signOut();
}

interface RemoteSave { rev: number; at: number; body: string }

/// Bring this device and the account's save into step (see sync.ts). Answers whether this device's saves
/// changed (the game should then reload them).
export async function syncNow(store: Store = browserStore): Promise<boolean> {
  if (!signedIn()) return false;
  for (let attempt = 0; attempt < 3; attempt++) {
    const remote = await api<RemoteSave>('GET', '/save');
    let theirs: Snapshot | null = null;
    try { theirs = remote.body ? (JSON.parse(remote.body) as Snapshot) : null; } catch { theirs = null; }
    const local = snapshot(store);
    const knownRev = Number(store.get(REV) ?? -1);
    const what = plan(local, theirs, store.get(BASE) ?? '', remote.rev, knownRev);
    let pulled = false;
    let next = local;
    if (what === 'take' && theirs) {
      pulled = apply(store, theirs);
      next = snapshot(store);
    } else if (what === 'merge' && theirs) {
      next = merge(local, theirs);
      pulled = apply(store, next);
    }
    if (what === 'none' || what === 'take') {
      store.set(BASE, fingerprint(next));
      store.set(REV, String(remote.rev));
      return pulled;
    }
    try {
      const put = await api<{ rev: number }>('PUT', '/save', { rev: remote.rev, body: JSON.stringify(next) });
      store.set(BASE, fingerprint(next));
      store.set(REV, String(put.rev));
      return pulled;
    } catch (e) {
      // Another device saved in between: read again and merge with that.
      if (e instanceof ApiError && e.status === 409) continue;
      throw e;
    }
  }
  return false;
}
