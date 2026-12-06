// The drag strip: a straight quarter mile (or eighth), a christmas-tree start, and a timeslip.
// Times follow real drag racing: the reaction time runs from the green light until the car has rolled one foot
// (it leaves the stage beam), and the elapsed time (ET) runs from there to the finish line. The win goes to whoever
// crosses the line first: reaction time plus ET. The robot driver's quarter mile in docs/validation.md uses the same
// one-foot rollout, so a slip's ET compares straight with it and with the real car's published figure.
//
// Opponents are paths along the strip, [time s, distance m, speed km/h] from their launch: the computer driver's
// run of a car (worked out by the physics), your own best run, or a friend's from a link.

import type { TrackFile } from './tracks.ts';

export const FOOT = 0.3048;
export const QUARTER = 402.336;
export const EIGHTH = 201.168;
export type Distance = 'quarter' | 'eighth';
export const LENGTH: Record<Distance, number> = { quarter: QUARTER, eighth: EIGHTH };

/// The strip: 1 km dead straight (car stages 6 m before the first point), a run-off, and a road back round.
export const DRAG_STRIP: TrackFile = {
  format: 'apex-track/0.1',
  id: 'drag-strip',
  name: 'Drag Strip',
  description: 'A dead-straight quarter mile with a long shutdown area and a return road.',
  width_m: 13,
  kerb_width_m: 1,
  runoff_m: 14,
  control_points: [
    [0, 0], [200, 0], [400, 0], [600, 0], [800, 0], [1000, 0],
    [1120, 15], [1180, 70], [1180, 150], [1120, 205], [1000, 220],
    [600, 220], [200, 220], [-120, 220],
    [-240, 205], [-300, 150], [-300, 70], [-240, 15], [-120, 0],
  ],
  scenery: { trees: 120, seed: 17 },
};

/// A run along the strip: samples [t, d, kmh], time from the launch (the first moment on the throttle).
export type Path = number[][];

/// Time when the path reaches distance `d` (interpolated), or null if it never does.
export function timeAt(path: Path, d: number): number | null {
  for (let i = 1; i < path.length; i++) {
    const [ta, da] = path[i - 1];
    const [tb, db] = path[i];
    if (db >= d) return db > da ? ta + ((tb - ta) * (d - da)) / (db - da) : tb;
  }
  return null;
}

/// Distance and speed at time `t` (holds the last sample past the end; keeps rolling at its last speed).
export function at(path: Path, t: number): { d: number; kmh: number } {
  if (!path.length || t <= path[0][0]) return { d: path[0]?.[1] ?? 0, kmh: 0 };
  for (let i = 1; i < path.length; i++) {
    const a = path[i - 1], b = path[i];
    if (b[0] >= t) {
      const k = (t - a[0]) / Math.max(1e-6, b[0] - a[0]);
      return { d: a[1] + (b[1] - a[1]) * k, kmh: a[2] + (b[2] - a[2]) * k };
    }
  }
  const last = path[path.length - 1];
  return { d: last[1] + (last[2] / 3.6) * (t - last[0]), kmh: last[2] };
}

/// The timeslip's numbers for a run (times in s from the one-foot rollout, speeds in km/h).
export interface Slip {
  rt: number;
  sixty: number | null;
  s330: number | null;
  eighth: number | null;
  eighthKmh: number | null;
  s1000: number | null;
  quarter: number | null;
  /// Trap speed: the average over the last 66 ft before the line, as the timing beams measure it.
  trapKmh: number | null;
  /// ET over the distance raced.
  et: number | null;
  /// Reaction plus ET: who gets to the line first.
  total: number | null;
  redLight: boolean;
}

const TRAP = 66 * FOOT;

function trap(path: Path, d: number): number | null {
  const a = timeAt(path, d - TRAP), b = timeAt(path, d);
  if (a === null || b === null || b <= a) return null;
  return (TRAP / (b - a)) * 3.6;
}

/// The slip for a path and reaction time (`rt` from green to the one-foot rollout). `jumped`: the car left before
/// the green (a red light).
export function slipOf(path: Path, rt: number, distance: Distance, jumped = false): Slip {
  const roll = timeAt(path, FOOT) ?? 0;
  const t = (d: number) => {
    const x = timeAt(path, d);
    return x === null ? null : x - roll;
  };
  const len = LENGTH[distance];
  const et = t(len);
  const eighth = t(EIGHTH);
  return {
    rt,
    sixty: t(60 * FOOT),
    s330: t(330 * FOOT),
    eighth,
    eighthKmh: eighth === null ? null : trap(path, EIGHTH),
    s1000: distance === 'quarter' ? t(1000 * FOOT) : null,
    quarter: distance === 'quarter' ? et : null,
    trapKmh: et === null ? null : trap(path, len),
    et,
    total: et === null ? null : rt + et,
    redLight: jumped,
  };
}

/// The computer driver's reaction: a quick human between 0.08 and 0.22 s, from a seed in 0..1.
export const aiReaction = (seed: number) => 0.08 + 0.14 * Math.min(1, Math.max(0, seed));

/// Result for the player against an opponent: positive margin means the player won by that many seconds.
export function verdictOf(me: Slip, them: Slip | null): { won: boolean; text: string } {
  if (me.redLight) return { won: false, text: 'RED LIGHT · YOU LEFT BEFORE THE GREEN' };
  if (!them || them.total === null) return { won: true, text: 'WIN' };
  if (me.total === null) return { won: false, text: 'DID NOT FINISH' };
  const m = them.total - me.total;
  return m >= 0 ? { won: true, text: `WIN BY ${m.toFixed(3)} S` } : { won: false, text: `LOST BY ${(-m).toFixed(3)} S` };
}

// ---------- The christmas tree ----------

/// Sportsman tree: the stage bulbs, then three ambers half a second apart, then green. A random hold before the
/// ambers stops anyone timing the start from the moment they stage.
export type Light = 'prestage' | 'stage' | 'amber1' | 'amber2' | 'amber3' | 'green';
export const AMBER_GAP = 0.5;

export function treeAt(t: number, hold: number): Light {
  if (t < 0.6) return 'prestage';
  if (t < 0.6 + hold) return 'stage';
  const a = t - 0.6 - hold;
  if (a < AMBER_GAP) return 'amber1';
  if (a < 2 * AMBER_GAP) return 'amber2';
  if (a < 3 * AMBER_GAP) return 'amber3';
  return 'green';
}

/// When the tree turns green (s after it starts).
export const greenAt = (hold: number) => 0.6 + hold + 3 * AMBER_GAP;

// ---------- Saved runs and friend links ----------

/// A run kept or shared: who, which car, the mode and distance, and the path every 0.05 s. `lead` is the time from
/// the green light to the path's time 0 (the computer driver's reaction; 0 for a path timed from the green).
export interface DragRun {
  name: string;
  car: string;
  mode: string;
  distance: Distance;
  lead: number;
  path: Path;
}

/// A run's position `t` seconds after the green light.
export const runAt = (r: DragRun, t: number) => at(r.path, t - r.lead);

/// A run's timeslip: its reaction is the lead plus the time to roll the first foot.
export function runSlip(r: DragRun): Slip {
  return slipOf(r.path, r.lead + (timeAt(r.path, FOOT) ?? 0) - (r.path[0]?.[0] ?? 0), r.distance);
}

/// Keep a path short: 20 samples a second up to the finish, rounded to centimetres and tenths of km/h.
export function trimPath(path: Path, distance: Distance): Path {
  const out: Path = [];
  const len = LENGTH[distance];
  const end = len + 2;
  let lastT = -1;
  let crossed = false;
  for (const p of path) {
    // Always keep the first sample past the line, so the run still reaches it.
    const crossing = !crossed && p[1] >= len;
    if (crossing) crossed = true;
    if (p[0] - lastT < 0.049 && !crossing && p[1] < end) continue;
    lastT = p[0];
    out.push([Math.round(p[0] * 1000) / 1000, Math.round(p[1] * 100) / 100, Math.round(p[2] * 10) / 10]);
    if (p[1] >= end) break;
  }
  return out;
}

/// Check a run from storage or a link. `null` when it isn't one.
export function readRun(v: unknown): DragRun | null {
  const r = v as Partial<DragRun>;
  if (!r || typeof r !== 'object' || (r.distance !== 'quarter' && r.distance !== 'eighth')) return null;
  if (typeof r.lead !== 'number' || !Number.isFinite(r.lead) || r.lead < 0 || r.lead > 10 || !Array.isArray(r.path) || r.path.length < 5 || r.path.length > 4000) return null;
  let last = -1;
  for (const p of r.path) {
    if (!Array.isArray(p) || p.length !== 3 || !p.every((x) => typeof x === 'number' && Number.isFinite(x)) || p[0] < last) return null;
    last = p[0];
  }
  if (timeAt(r.path, LENGTH[r.distance]) === null) return null;
  return {
    name: String(r.name ?? 'FRIEND').slice(0, 24),
    car: String(r.car ?? '').slice(0, 60),
    mode: String(r.mode ?? 'fun').slice(0, 12),
    distance: r.distance,
    lead: r.lead,
    path: r.path,
  };
}

// A link holds [name, car, mode, q|e, lead ms, t0 ms, d0 cm, v0 dkmh, dt, dd, dv, ...] (later samples as
// differences), as JSON then base64url.
function b64url(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let s = '';
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function unb64url(code: string): string {
  const s = atob(code.replace(/-/g, '+').replace(/_/g, '/'));
  return new TextDecoder().decode(Uint8Array.from(s, (c) => c.charCodeAt(0)));
}

export function encodeRun(r: DragRun): string {
  const flat: number[] = [];
  let prev = [0, 0, 0];
  for (const p of r.path) {
    const q = [Math.round(p[0] * 1000), Math.round(p[1] * 100), Math.round(p[2] * 10)];
    flat.push(q[0] - prev[0], q[1] - prev[1], q[2] - prev[2]);
    prev = q;
  }
  return b64url(JSON.stringify([r.name, r.car, r.mode, r.distance === 'quarter' ? 'q' : 'e', Math.round(r.lead * 1000), ...flat]));
}

/// Read a run from a link's code. `null` when the link is damaged.
export function decodeRun(code: string): DragRun | null {
  try {
    const a = JSON.parse(unb64url(code));
    if (!Array.isArray(a) || a.length < 5 + 15 || (a.length - 5) % 3 !== 0) return null;
    const path: Path = [];
    let q = [0, 0, 0];
    for (let i = 5; i < a.length; i += 3) {
      q = [q[0] + Number(a[i]), q[1] + Number(a[i + 1]), q[2] + Number(a[i + 2])];
      path.push([q[0] / 1000, q[1] / 100, q[2] / 10]);
    }
    return readRun({ name: a[0], car: a[1], mode: a[2], distance: a[3] === 'q' ? 'quarter' : 'eighth', lead: Number(a[4]) / 1000, path });
  } catch {
    return null;
  }
}

/// Unpack the computer driver's run from the physics worker ([t, d, kmh, ...]).
export function pathOf(flat: ArrayLike<number>): Path {
  const out: Path = [];
  for (let i = 0; i + 2 < flat.length; i += 3) out.push([flat[i], flat[i + 1], flat[i + 2]]);
  return out;
}

export const fmtS = (x: number | null, digits = 3) => (x === null ? '-' : x.toFixed(digits));
