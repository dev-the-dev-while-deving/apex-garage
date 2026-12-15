// The daily challenge's pure parts (the Daily object is in objects.ts, the routes in index.ts): which days take
// runs, and the run's inputs, sent as base64 of little-endian 32-bit packed inputs (one per 10 ms tick).

export const DAY_MS = 86_400_000;
/// Longest run, ticks (ten minutes; matches crates/web-sim/src/daily.rs MAX_TICKS).
export const MAX_TICKS = 60_000;
/// Days of boards kept.
export const KEEP_DAYS = 30;
/// Places listed on a board.
export const TOP = 20;

export const dayOf = (ms: number) => Math.floor(ms / DAY_MS);

/// Runs are taken for today, and for yesterday's challenge in the first hour after midnight (a run started
/// before midnight).
export function dayOpen(day: number, now: number): boolean {
  const today = dayOf(now);
  if (!Number.isInteger(day)) return false;
  if (day === today) return true;
  return day === today - 1 && now - today * DAY_MS < 3_600_000;
}

/// The run's inputs, or null if they aren't whole 32-bit numbers within the limit.
export function decodeInputs(b64: unknown): Uint32Array | null {
  if (typeof b64 !== 'string' || b64.length === 0 || b64.length > Math.ceil((MAX_TICKS * 4) / 3) * 4 + 4) return null;
  let bin: string;
  try {
    bin = atob(b64);
  } catch {
    return null;
  }
  if (bin.length % 4 !== 0 || bin.length / 4 > MAX_TICKS) return null;
  const out = new Uint32Array(bin.length / 4);
  for (let i = 0; i < out.length; i++) {
    const j = i * 4;
    out[i] = (bin.charCodeAt(j) | (bin.charCodeAt(j + 1) << 8) | (bin.charCodeAt(j + 2) << 16) | (bin.charCodeAt(j + 3) << 24)) >>> 0;
  }
  return out;
}

/// The browser's side of `decodeInputs`.
export function encodeInputs(inputs: ArrayLike<number>): string {
  let bin = '';
  for (let i = 0; i < inputs.length; i++) {
    const v = inputs[i] >>> 0;
    bin += String.fromCharCode(v & 0xff, (v >>> 8) & 0xff, (v >>> 16) & 0xff, (v >>> 24) & 0xff);
  }
  return btoa(bin);
}

export interface DailyEntry { name: string; time: number }
export interface DailyBoard { day: number; top: DailyEntry[]; entries: number; me: { time: number; rank: number } | null }

// ---------- The weekly event and friends ----------

/// Weeks run Monday to Sunday, UTC (matches crates/web-sim/src/daily.rs `week_of_day`).
export const weekOf = (ms: number) => Math.floor((dayOf(ms) + 3) / 7);
/// Weeks of weekly boards kept.
export const KEEP_WEEKS = 8;
/// Places listed on a weekly board.
export const WEEK_TOP = 50;
/// Friends one board request may ask about.
export const MAX_FRIENDS = 50;

/// Runs are taken for this week, and for last week's in the first hour of Monday.
export function weekOpen(week: number, now: number): boolean {
  const current = weekOf(now);
  if (!Number.isInteger(week)) return false;
  if (week === current) return true;
  const mondayMs = (current * 7 - 3) * DAY_MS;
  return week === current - 1 && now - mondayMs < 3_600_000;
}

const B32 = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
/// A player's friend code: eight letters and digits worked out from their player id, so a friend can find their
/// times and ghosts without learning the id (which signs runs for a browser with no account). The browser works
/// out the same code (web/src/friends.ts).
export async function friendCode(pid: string): Promise<string> {
  const h = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(`apex-friend:${pid}`)));
  let out = '';
  for (let i = 0; i < 8; i++) out += B32[h[i] % 32];
  return out;
}

export const validCode = (c: unknown): c is string => typeof c === 'string' && /^[A-HJ-NP-Z2-9]{8}$/.test(c);

/// The friend codes asked about in `?friends=A,B,...` (well formed, no repeats, at most MAX_FRIENDS).
export function cleanCodes(s: string | null): string[] {
  if (!s) return [];
  return [...new Set(s.toUpperCase().split(',').map((c) => c.trim()).filter(validCode))].slice(0, MAX_FRIENDS);
}

/// How a run is judged on this plan: `ticks` of it replayed per alarm, at most `perDay` alarms a day overall,
/// and at most `perPlayer` alarms a day per player so one account or IP cannot exhaust the shared daily cap.
/// The free Workers plan allows about 10 ms of CPU per request and 100,000 Durable Object requests a day (shared
/// with the race rooms); a tick of physics costs about 0.4 ms in WebAssembly, so a 2.5-minute lap is some 600
/// alarms. On the paid plan set JUDGE_TICKS to 60000 (wrangler.toml) and a run is judged in one go.
export function judgeLimits(env: Record<string, unknown>): { ticks: number; perDay: number; perPlayer: number } {
  const n = (v: unknown, d: number, lo: number, hi: number) => {
    const x = Math.floor(Number(v));
    return Number.isFinite(x) && x >= lo ? Math.min(x, hi) : d;
  };
  const perDay = n(env.JUDGE_ALARMS_PER_DAY, 40_000, 1, 10_000_000);
  const perPlayer = n(env.JUDGE_ALARMS_PER_PLAYER, Math.min(4_000, perDay), 1, perDay);
  return { ticks: n(env.JUDGE_TICKS, 25, 1, MAX_TICKS), perDay, perPlayer };
}
/// Daily alarm ceiling for a single IP address (shared NATs with signed-in accounts get a small multiple of
/// `perPlayer`, strictly below `perDay` when `perDay > perPlayer`, while unauthenticated traffic is capped at
/// `perPlayer`).
export function judgeIpLimit(env: Record<string, unknown>, limits: { perDay: number; perPlayer: number }): number {
  const x = Math.floor(Number(env.JUDGE_ALARMS_PER_IP));
  if (Number.isFinite(x) && x >= 1) return Math.min(x, limits.perDay);
  const defaultCap = limits.perDay > limits.perPlayer
    ? Math.min(limits.perPlayer * 2, limits.perDay - 1)
    : limits.perDay;
  return Math.max(limits.perPlayer, defaultCap);
}
/// Runs waiting to be judged before new ones are turned away.
export const MAX_QUEUE = 40;
/// Pending runs one player may have waiting in the judge queue at once.
export const MAX_PENDING_PER_PLAYER = 2;
/// Pending runs one IP address may have waiting in the judge queue at once (across signed-in accounts on a shared NAT).
export const MAX_PENDING_PER_IP = 4;

export interface WeekEntry { name: string; code: string; time: number }
export interface WeekBoard {
  week: number;
  top: WeekEntry[];
  entries: number;
  me: { time: number; rank: number; code: string } | null;
  /// The friends asked about who have a time this week, fastest first, with their place.
  friends: (WeekEntry & { rank: number })[];
}

/// A queued run's state, for the browser waiting on it.
export type Ticket =
  | { state: 'wait'; ahead: number; at: number; of: number; tomorrow: boolean }
  | { state: 'done'; ok: true; time: number; better: boolean; rank: number; entries: number }
  | { state: 'done'; ok: false; error: string }
  | { state: 'gone' };
