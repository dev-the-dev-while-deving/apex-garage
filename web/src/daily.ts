// The daily challenge, the browser's side: today's car, track and mode (picked by crates/web-sim/src/daily.rs, the
// same everywhere), the player's own best runs, and the global board. A run is driven in fixed 10 ms ticks like an
// online race; its packed inputs go to the server, which replays them and times the run itself.

export interface Challenge {
  day: number;
  track_id: string;
  track_name: string;
  /// The track file.
  track: string;
  car_id: string;
  car_name: string;
  /// The vehicle file.
  vehicle: string;
  mode: string;
  laps: number;
}

export interface BoardEntry { name: string; time: number }
export interface Board { day: number; top: BoardEntry[]; entries: number; me: { time: number; rank: number } | null }

export const DAY_MS = 86_400_000;
export const today = (now = Date.now()) => Math.floor(now / DAY_MS);

/// Time left in a day, for the "new challenge in" line.
export function untilTomorrow(now = Date.now()): string {
  const left = DAY_MS - (now % DAY_MS);
  const h = Math.floor(left / 3_600_000);
  const m = Math.floor((left % 3_600_000) / 60_000);
  return h > 0 ? `${h} H ${m} MIN` : `${m} MIN`;
}

/// The player's best time per day, kept for the last days only.
export type Bests = Record<string, number>;
const KEEP_DAYS = 30;

export function cleanBests(v: unknown, day: number): Bests {
  const out: Bests = {};
  if (!v || typeof v !== 'object') return out;
  for (const [k, t] of Object.entries(v as Record<string, unknown>)) {
    const d = Number(k);
    if (Number.isInteger(d) && d > day - KEEP_DAYS && d <= day + 1 && typeof t === 'number' && t > 0 && Number.isFinite(t)) out[k] = t;
  }
  return out;
}

/// Keep the better time. Answers whether it improved.
export function recordBest(b: Bests, day: number, time: number): boolean {
  const old = b[String(day)];
  if (old !== undefined && old <= time) return false;
  b[String(day)] = time;
  return true;
}

/// Two devices' bests together: the faster of each day.
export function mergeBests(a: Bests, b: Bests): Bests {
  const out: Bests = { ...b };
  for (const [k, t] of Object.entries(a)) out[k] = out[k] === undefined ? t : Math.min(out[k], t);
  return out;
}

/// Inputs as base64 of little-endian 32-bit numbers (server/src/daily.ts `decodeInputs` reads them).
export function encodeInputs(inputs: ArrayLike<number>): string {
  let bin = '';
  for (let i = 0; i < inputs.length; i++) {
    const v = inputs[i] >>> 0;
    bin += String.fromCharCode(v & 0xff, (v >>> 8) & 0xff, (v >>> 16) & 0xff, (v >>> 24) & 0xff);
  }
  return btoa(bin);
}

/// Collects a run's inputs from the physics worker's batches (each `{from, i}`), refusing gaps.
export class RunRecorder {
  inputs: number[] = [];
  broken = false;

  add(from: number, batch: number[]) {
    if (from !== this.inputs.length) { this.broken = true; return; }
    for (const x of batch) this.inputs.push(x >>> 0);
  }

  reset() {
    this.inputs = [];
    this.broken = false;
  }
}
