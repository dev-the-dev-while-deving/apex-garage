// Online racing's timing, the browser side: one shared race clock, and other players' cars drawn where they are now.
//
// Clock: every browser measures how far its own clock is from the server's with a few pings (the reply with the
// shortest round trip is the most accurate, since the network delay is then the smallest and most even). The server
// says when the race starts by its own clock, so every browser starts its car at the same moment and tick N
// happens at the same time everywhere, whatever each player's ping.
//
// Other cars: each player's browser sends, with its inputs, where its car is at its latest tick and how fast it is
// moving, and the server passes that straight on (it doesn't wait for anyone). We draw each car where it should be
// at the race clock's tick now, carried forward from its latest pose by its speed and rate of turn, and when a newer
// pose shows the guess was a little off, the difference fades out over a tenth of a second instead of jumping.

/// Milliseconds on a clock shared by the page and its workers (each has its own `performance.now()` zero).
export const localEpoch = () => performance.timeOrigin + performance.now();

/// The physics tick, in seconds (the server's referee uses the same).
export const TICK_S = 0.01;

export class ClockSync {
  private samples: { rtt: number; offset: number }[] = [];

  /// A ping sent at local time `sent`, stamped `server` by the server and back at local time `back` (all ms).
  add(sent: number, server: number, back: number) {
    const rtt = back - sent;
    if (!(rtt >= 0 && rtt < 5000) || !Number.isFinite(server)) return;
    this.samples.push({ rtt, offset: server - (sent + rtt / 2) });
    if (this.samples.length > 16) this.samples.shift();
  }

  get ready() { return this.samples.length > 0; }

  private best() {
    return this.samples.reduce((a, b) => (b.rtt < a.rtt ? b : a));
  }

  /// Server time minus local time, ms, from the cleanest recent ping (0 until there is one).
  get offset() { return this.ready ? this.best().offset : 0; }

  /// The round trip to the server, ms: the median of the recent pings, to show players.
  get ping() {
    if (!this.ready) return 0;
    const r = this.samples.slice(-5).map((s) => s.rtt).sort((a, b) => a - b);
    return r[Math.floor(r.length / 2)];
  }

  /// A local time as the server's clock reads it.
  toServer(local: number) { return local + this.offset; }
  /// A server time on our local clock.
  toLocal(server: number) { return server - this.offset; }
}

// ---------- Quaternions (x, y, z, w), z up ----------

type Quat = [number, number, number, number];

function mul(a: Quat, b: Quat): Quat {
  return [
    a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
    a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
    a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
    a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
  ];
}
const conj = (q: Quat): Quat => [-q[0], -q[1], -q[2], q[3]];
function norm(q: Quat): Quat {
  const l = Math.hypot(q[0], q[1], q[2], q[3]) || 1;
  return [q[0] / l, q[1] / l, q[2] / l, q[3] / l];
}
/// From `a` toward `b` by `k` (0 to 1), the short way round.
function nlerp(a: Quat, b: Quat, k: number): Quat {
  const s = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3] < 0 ? -1 : 1;
  return norm([a[0] + (s * b[0] - a[0]) * k, a[1] + (s * b[1] - a[1]) * k, a[2] + (s * b[2] - a[2]) * k, a[3] + (s * b[3] - a[3]) * k]);
}

/// Heading (rotation about z), radians.
export function yawOf(q: ArrayLike<number>): number {
  const [x, y, z, w] = [q[0], q[1], q[2], q[3]];
  return Math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z));
}

/// What a browser sends about its car: position (3), rotation (4), velocity m/s (3), rate of turn rad/s (1).
export const POSE_LEN = 11;

/// The pose message for the car at `now` (position + rotation, 7 numbers), given where it was `ticks` ticks before.
export function poseOf(now: ArrayLike<number>, before: ArrayLike<number> | undefined, ticks: number): number[] {
  const out = Array.from({ length: 7 }, (_, i) => now[i]);
  if (!before || ticks <= 0) return [...out, 0, 0, 0, 0];
  const dt = ticks * TICK_S;
  let turn = yawOf([now[3], now[4], now[5], now[6]]) - yawOf([before[3], before[4], before[5], before[6]]);
  turn = Math.atan2(Math.sin(turn), Math.cos(turn));
  return [...out, (now[0] - before[0]) / dt, (now[1] - before[1]) / dt, (now[2] - before[2]) / dt, turn / dt];
}

/// Furthest a remote car is carried forward past its latest pose, s. Past that it waits for news.
const MAX_AHEAD_S = 0.3;
/// How fast a correction fades, s.
const FADE_POS_S = 0.1;
const FADE_ROT_S = 0.07;
/// A correction bigger than this (a reset, a big crash) is shown at once rather than slid into, m.
const SNAP_M = 8;

/// One other player's car: their latest pose, and the drawn pose that follows it smoothly.
export class RemoteCarView {
  private tick = -1;
  private pose: number[] = [];
  private errPos = [0, 0, 0];
  private errRot: Quat = [0, 0, 0, 1];
  private shown: number[] | null = null;
  /// Local time the latest pose came (ms).
  heardAt = 0;

  /// Where the car would be at race tick `at` (may be fractional), from its latest pose: 7 numbers.
  predict(at: number): number[] {
    const p = this.pose;
    const dt = Math.min(MAX_AHEAD_S, Math.max(0, (at - this.tick) * TICK_S));
    const half = (p[10] * dt) / 2;
    // Turned about the world's up axis by the rate of turn.
    const q = norm(mul([0, 0, Math.sin(half), Math.cos(half)], [p[3], p[4], p[5], p[6]]));
    return [p[0] + p[7] * dt, p[1] + p[8] * dt, p[2] + p[9] * dt, ...q];
  }

  get known() { return this.tick >= 0; }
  get latestTick() { return this.tick; }

  /// A pose for race tick `tick` arrived (at local time `now`, with the race clock at tick `at`).
  update(tick: number, pose: number[], at: number, now: number) {
    if (tick <= this.tick || pose.length < POSE_LEN || !pose.every(Number.isFinite)) return;
    this.tick = tick;
    this.pose = pose.slice(0, POSE_LEN);
    this.heardAt = now;
    if (!this.shown) return;
    // Keep drawing the car where it was, and let the gap to the new guess fade.
    const raw = this.predict(at);
    const err = [0, 1, 2].map((i) => this.shown![i] - raw[i]);
    if (Math.hypot(err[0], err[1], err[2]) > SNAP_M) {
      this.errPos = [0, 0, 0];
      this.errRot = [0, 0, 0, 1];
    } else {
      this.errPos = err;
      this.errRot = norm(mul(this.shown.slice(3, 7) as Quat, conj(raw.slice(3, 7) as Quat)));
    }
  }

  /// The pose to draw at race tick `at`, `dt` seconds after the last frame: 7 numbers.
  frame(at: number, dt: number): number[] {
    const raw = this.predict(at);
    const kp = Math.exp(-Math.max(0, dt) / FADE_POS_S);
    this.errPos = this.errPos.map((e) => e * kp);
    this.errRot = nlerp(this.errRot, [0, 0, 0, 1], 1 - Math.exp(-Math.max(0, dt) / FADE_ROT_S));
    const q = norm(mul(this.errRot, raw.slice(3, 7) as Quat));
    this.shown = [raw[0] + this.errPos[0], raw[1] + this.errPos[1], raw[2] + this.errPos[2], ...q];
    return this.shown;
  }
}

/// Our own car's jump when the server pushes it after a contact (the physics winds back and replays), faded out
/// over a moment so the picture slides instead of teleporting. The physics itself takes the push at once.
export class Nudge {
  private d = [0, 0, 0];

  /// The car moved from `before` to `after` (positions) in one go.
  add(before: ArrayLike<number>, after: ArrayLike<number>) {
    const d = [0, 1, 2].map((i) => this.d[i] + before[i] - after[i]);
    this.d = Math.hypot(d[0], d[1], d[2]) > SNAP_M ? [0, 0, 0] : d;
  }

  get active() { return Math.hypot(this.d[0], this.d[1], this.d[2]) > 0.002; }

  /// Fade by `dt` seconds and answer the offset to draw the car with.
  step(dt: number): number[] {
    const k = Math.exp(-Math.max(0, dt) / 0.15);
    this.d = this.d.map((v) => v * k);
    return this.d;
  }
}
