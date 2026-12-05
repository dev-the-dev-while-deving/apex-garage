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
