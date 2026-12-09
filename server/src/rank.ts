// Skill ratings and matchmaking, as plain functions (no Cloudflare APIs), so they can be tested in Node.
//
// Ratings are Elo, extended to a race of many cars: each finished race counts as a set of head-to-head results
// between every pair of drivers, the one placed higher winning. A driver's change is the sum over their pairs,
// scaled so a race against seven others moves a rating about as much as one head-to-head game.

export const START_RATING = 1500;
/// The largest change one race can make: high while a driver is new, settling as they race more.
const K_NEW = 48;
const K_SETTLED = 24;
const SETTLED_AFTER = 20;

export interface Rated {
  pid: string;
  rating: number;
  races: number;
  /// Finishing place, 1 is the winner. Drivers who didn't finish share the last place.
  place: number;
}

/// The chance the first driver beats the second.
export function expected(a: number, b: number): number {
  return 1 / (1 + 10 ** ((b - a) / 400));
}

export function kFactor(races: number): number {
  const t = Math.min(1, races / SETTLED_AFTER);
  return K_NEW + (K_SETTLED - K_NEW) * t;
}

/// Each driver's rating change for one race (rounded to whole points). Fewer than two drivers: no change.
export function raceDeltas(field: Rated[]): Map<string, number> {
  const out = new Map<string, number>();
  const n = field.length;
  for (const d of field) out.set(d.pid, 0);
  if (n < 2) return out;
  for (const a of field) {
    let sum = 0;
    for (const b of field) {
      if (a === b) continue;
      const score = a.place < b.place ? 1 : a.place > b.place ? 0 : 0.5;
      sum += score - expected(a.rating, b.rating);
    }
    out.set(a.pid, Math.round((kFactor(a.races) * sum) / (n - 1)));
  }
  return out;
}

/// A public room as the lobby list keeps it.
export interface PublicRoom {
  code: string;
  trackName: string;
  mode: string;
  laps: number;
  players: number;
  /// Average rating of the drivers in it.
  rating: number;
  phase: 'lobby' | 'countdown' | 'race' | 'results';
  /// When the room last reported, ms since 1970.
  at: number;
  /// The fastest class it allows ('' or missing for any car).
  classCap?: string;
}

/// Performance classes, slowest first (matches the game's).
export const CLASS_ORDER = ['D', 'C', 'B', 'A', 'S1', 'S2', 'X'];

/// Whether a car of class `cls` may race in a room ('' class: not known, so only rooms open to any car).
export function classFits(room: PublicRoom, cls: string): boolean {
  if (!room.classCap) return true;
  const c = CLASS_ORDER.indexOf(cls);
  return c >= 0 && c <= CLASS_ORDER.indexOf(room.classCap);
}

export const ROOM_SIZE = 8;
/// A room that hasn't reported for this long is gone.
export const ROOM_STALE_MS = 45_000;

export function isOpen(r: PublicRoom, now: number): boolean {
  return now - r.at < ROOM_STALE_MS && r.players > 0 && r.players < ROOM_SIZE;
}

/**
 * The best public room for a driver: same mode, open, closest in rating, preferring rooms waiting in the lobby and
 * rooms with more drivers already in, among rooms the driver's car is allowed in. `null` when none fits (the driver then opens a public room of their own).
 */
export function pickRoom(rooms: PublicRoom[], want: { mode: string; rating: number; cls?: string }, now: number): PublicRoom | null {
  let best: PublicRoom | null = null;
  let bestScore = Infinity;
  for (const r of rooms) {
    if (r.mode !== want.mode || !isOpen(r, now) || !classFits(r, want.cls ?? '')) continue;
    // Rating distance in points, less for a room about to race with a crowd, more for one mid-race.
    const gap = Math.abs(r.rating - want.rating);
    if (gap > 400) continue;
    const waiting = r.phase === 'lobby' ? 0 : r.phase === 'results' ? 60 : 150;
    const score = gap + waiting - 15 * r.players;
    if (score < bestScore) {
      bestScore = score;
      best = r;
    }
  }
  return best;
}

/// A browser's player id: 32 hex digits it made up and keeps. Anything else is refused.
export function validPid(pid: unknown): pid is string {
  return typeof pid === 'string' && /^[0-9a-f]{32}$/.test(pid);
}

/** A shared ghost lap: lap time, then samples of [t, x, y, z, qx, qy, qz, qw]. */
export interface GhostLap {
  time: number;
  samples: number[][];
}

export const GHOST_MAX_SAMPLES = 20 * 60 * 10; // ten minutes at 20 a second

/**
 * Check a ghost before it is shared: well-formed, in time order, covering the lap it claims, and not longer than
 * it. The lap time itself was checked by the referee; this only stops malformed or padded uploads.
 */
export function checkGhost(g: unknown, lapTime: number): GhostLap | null {
  if (!g || typeof g !== 'object') return null;
  const s = (g as { samples?: unknown }).samples;
  if (!Array.isArray(s) || s.length < 10 || s.length > GHOST_MAX_SAMPLES) return null;
  let last = -1;
  for (const p of s) {
    if (!Array.isArray(p) || p.length !== 8 || !p.every((v) => typeof v === 'number' && Number.isFinite(v))) return null;
    if (p[0] < last || Math.abs(p[1]) > 1e5 || Math.abs(p[2]) > 1e5 || Math.abs(p[3]) > 1e4) return null;
    last = p[0];
  }
  if (s[0][0] > 1 || last > lapTime + 0.2 || last < lapTime - 1.0) return null;
  return { time: lapTime, samples: s as number[][] };
}

export interface BoardEntry {
  /// Stable driver key (`pid || name`), kept in storage so drivers sharing a display name don't overwrite each other.
  key?: string;
  name: string;
  car: string;
  build: string;
  time: number;
  at: number;
}

export interface PublicBoardEntry {
  name: string;
  car: string;
  build: string;
  time: number;
  at: number;
}

export interface StoredGhostMeta {
  /// Stable driver key (`pid || name`), stripped from public responses.
  key?: string;
  name: string;
  build: string;
  car: string;
  time: number;
  at: number;
}

export interface PublicGhostMeta {
  name: string;
  build: string;
  car: string;
  time: number;
  at: number;
}

export function driverKeyOf(e: { key?: string; name: string }): string {
  return e.key ?? e.name;
}

export function ghostStorageKey(mode: string, e: { key?: string; name: string; build: string }): string {
  return `ghost:${mode}:${driverKeyOf(e)}:${e.build}`;
}

/// Insert or improve one driver+build lap on a track board, keyed by stable driver id (`pid || name`) + `build`.
export function recordBoardLap(
  list: BoardEntry[],
  lap: { driver?: string; name: string; car: string; build: string; time: number },
  keep: number,
  now = Date.now(),
): { list: BoardEntry[]; changed: boolean } {
  const key = String(lap.driver || lap.name).slice(0, 64);
  const next = list.map((e) => ({ ...e }));
  const same = next.find((e) => driverKeyOf(e) === key && e.build === lap.build);
  if (same) {
    if (lap.time >= same.time) return { list, changed: false };
    same.key = key;
    same.name = lap.name;
    same.time = lap.time;
    same.car = lap.car;
    same.at = now;
  } else {
    next.push({ key, name: lap.name, car: lap.car, build: lap.build, time: lap.time, at: now });
  }
  next.sort((x, y) => x.time - y.time);
  return { list: next.slice(0, keep), changed: true };
}

/// Decide whether a verified ghost joins the fastest `keep` for a mode (one per stable driver key + build),
/// returning the updated list and any displaced entries whose stored samples should be deleted.
export function planGhostKeep(
  list: StoredGhostMeta[],
  incoming: { driver?: string; name: string; build: string; car: string; time: number },
  keep: number,
  now = Date.now(),
): { kept: boolean; list: StoredGhostMeta[]; entry: StoredGhostMeta; evicted: StoredGhostMeta[] } {
  const name = String(incoming.name).slice(0, 16);
  const build = String(incoming.build).slice(0, 40);
  const key = String(incoming.driver || name).slice(0, 64);
  const entry: StoredGhostMeta = { key, name, build, car: String(incoming.car).slice(0, 60), time: incoming.time, at: now };
  const same = list.find((e) => driverKeyOf(e) === key && e.build === build);
  if (same && same.time <= incoming.time) return { kept: false, list, entry, evicted: [] };
  const next = list.filter((e) => e !== same);
  next.push(entry);
  next.sort((x, y) => x.time - y.time);
  const keptList = next.slice(0, keep);
  if (!keptList.includes(entry)) return { kept: false, list, entry, evicted: [] };
  const evicted = next.slice(keep);
  if (same && driverKeyOf(same) !== key) evicted.push(same);
  return { kept: true, list: keptList, entry, evicted };
}

/// Strip internal driver keys from leaderboard responses so player ids are never exposed publicly.
export function publicBoard(top: Record<string, BoardEntry[]>): Record<string, PublicBoardEntry[]> {
  const out: Record<string, PublicBoardEntry[]> = {};
  for (const [mode, list] of Object.entries(top)) {
    out[mode] = list.map(({ name, car, build, time, at }) => ({ name, car, build, time, at }));
  }
  return out;
}

/// Strip internal driver keys from ghost metadata responses.
export function publicGhosts(ghosts: Record<string, StoredGhostMeta[]>): Record<string, PublicGhostMeta[]> {
  const out: Record<string, PublicGhostMeta[]> = {};
  for (const [mode, list] of Object.entries(ghosts)) {
    out[mode] = list.map(({ name, build, car, time, at }) => ({ name, build, car, time, at }));
  }
  return out;
}
