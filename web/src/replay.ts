// Replays: every car's position recorded while you drive (30 times a second, the last ten minutes), played back
// with any camera, at any speed, scrubbed back and forth, and cut into video clips. Photo mode uses the same
// cameras on a paused race or a replay.

/// One moment: the time (s since the recording began), the player's physics state, and the other cars as the
/// renderer takes them (10 numbers each).
export interface Frame { t: number; state: Float32Array; others: Float32Array }

export const REPLAY_HZ = 30;
export const REPLAY_MAX_S = 600;

export class ReplayRecorder {
  frames: Frame[] = [];
  private clock = 0;
  private lastAt = -Infinity;

  clear() {
    this.frames = [];
    this.clock = 0;
    this.lastAt = -Infinity;
  }

  /// Advance the recording clock by `dt` s of driving (not called while paused) and keep a frame when one is due.
  record(dt: number, state: Float32Array, others: Float32Array) {
    this.clock += Math.max(0, dt);
    if (this.clock - this.lastAt < 1 / REPLAY_HZ - 1e-6) return;
    this.lastAt = this.clock;
    this.frames.push({ t: this.clock, state: state.slice(), others: others.slice() });
    // Keep the last ten minutes.
    const drop = this.frames.findIndex((f) => f.t >= this.clock - REPLAY_MAX_S);
    if (drop > 0) this.frames.splice(0, drop);
  }

  get start() { return this.frames[0]?.t ?? 0; }
  get end() { return this.frames.at(-1)?.t ?? 0; }
  get duration() { return this.end - this.start; }
}

/// The index of the last frame at or before `t` (0 before the first).
export function frameIndex(frames: Frame[], t: number): number {
  let lo = 0, hi = frames.length - 1;
  if (hi < 0 || t <= frames[0].t) return 0;
  if (t >= frames[hi].t) return hi;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (frames[mid].t <= t) lo = mid; else hi = mid;
  }
  return lo;
}

function nlerpQuat(out: Float32Array, o: number, a: Float32Array, b: Float32Array, f: number) {
  // Take the short way round.
  const dot = a[o] * b[o] + a[o + 1] * b[o + 1] + a[o + 2] * b[o + 2] + a[o + 3] * b[o + 3];
  const s = dot < 0 ? -1 : 1;
  let n = 0;
  for (let i = 0; i < 4; i++) { out[o + i] = a[o + i] * (1 - f) + b[o + i] * s * f; n += out[o + i] ** 2; }
  n = Math.sqrt(n) || 1;
  for (let i = 0; i < 4; i++) out[o + i] /= n;
}

/// The picture at time `t`: the nearest frame's state, with every car's position and rotation blended between
/// the frames either side (so playback is smooth at any frame rate and speed).
export function sample(frames: Frame[], t: number): { state: Float32Array; others: Float32Array } | null {
  if (!frames.length) return null;
  const i = frameIndex(frames, t);
  const a = frames[i];
  const b = frames[Math.min(i + 1, frames.length - 1)];
  const f = b.t > a.t ? Math.min(1, Math.max(0, (t - a.t) / (b.t - a.t))) : 0;
  const state = (f < 0.5 ? a : b).state.slice();
  for (let k = 0; k < 3; k++) state[k] = a.state[k] + (b.state[k] - a.state[k]) * f;
  nlerpQuat(state, 3, a.state, b.state, f);
  // Cars can join or leave between frames: only blend the ones in both.
  const others = (f < 0.5 ? a : b).others.slice();
  if (a.others.length === b.others.length) {
    for (let c = 0; c + 10 <= others.length; c += 10) {
      for (let k = 0; k < 3; k++) others[c + k] = a.others[c + k] + (b.others[c + k] - a.others[c + k]) * f;
      nlerpQuat(others, c + 3, a.others, b.others, f);
    }
  }
  return { state, others };
}

/// How many cars a replay shows at time `t` (the player's and the others).
export const carsAt = (frames: Frame[], t: number) => (frames.length ? 1 + Math.floor(frames[frameIndex(frames, t)].others.length / 10) : 0);

/// Cameras the replay viewer and photo mode cycle through, with the renderer's rig number (Game.set_camera_rig).
export const CAMERAS = [
  { id: 'chase', name: 'CHASE', rig: 1 },
  { id: 'far', name: 'FAR CHASE', rig: 2 },
  { id: 'tv', name: 'TRACKSIDE', rig: 3 },
  { id: 'orbit', name: 'ORBIT', rig: 4 },
] as const;

/// Trackside camera spots along a centreline (`[x, y, ...]` every 2 m): about every `every` metres, `off` metres to
/// the outside of the bend there (or to the left on a straight).
export function tvSpots(centre: number[], every = 140, off = 16): number[] {
  const n = Math.floor(centre.length / 2);
  if (n < 8) return [];
  const step = Math.max(1, Math.round(every / 2));
  const out: number[] = [];
  const p = (i: number) => [centre[2 * ((i + n) % n)], centre[2 * ((i + n) % n) + 1]];
  for (let i = 0; i < n; i += step) {
    const [x0, y0] = p(i - 5), [x1, y1] = p(i), [x2, y2] = p(i + 5);
    const dx = x2 - x0, dy = y2 - y0;
    const len = Math.hypot(dx, dy) || 1;
    // Left of the direction of travel; the outside of a right-hander.
    let nx = -dy / len, ny = dx / len;
    const turn = (x1 - x0) * (y2 - y1) - (y1 - y0) * (x2 - x1);
    if (turn > 0) { nx = -nx; ny = -ny; }
    out.push(x1 + nx * off, y1 + ny * off);
  }
  return out;
}

/// A file name for a photo or clip: `apex-garage-<what>-<date>-<time>.<ext>`.
export function mediaName(what: string, ext: string, d = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `apex-garage-${what}-${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}.${ext}`;
}

/// The best video format this browser can record a clip in.
export function clipFormat(supported: (type: string) => boolean): { mime: string; ext: string } | null {
  for (const [mime, ext] of [['video/webm;codecs=vp9', 'webm'], ['video/webm;codecs=vp8', 'webm'], ['video/webm', 'webm'], ['video/mp4', 'mp4']]) {
    if (supported(mime)) return { mime, ext };
  }
  return null;
}
