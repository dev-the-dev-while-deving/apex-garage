// The best-lap ghost: records the car's pose through each lap and replays the best valid lap alongside you.
// Ghosts are kept per car build and mode in this browser's storage.

/// One pose sample: lap time, then position x y z and rotation quaternion x y z w.
type Sample = number[];

interface Stored {
  time: number;
  samples: Sample[];
}

const KEY = 'apex.ghost.';
/// Record 20 poses a second; the replay interpolates between them.
const STEP = 0.05;

export class Ghost {
  private key = '';
  private best: Stored | null = null;
  private current: Sample[] = [];
  private lastT = -1;

  /// Switch to the ghost for a car build, mode and track layout (loads it from storage). The test loop has no
  /// track key, so ghosts recorded before custom tracks existed still load.
  use(build: string, mode: string, track = '') {
    this.key = `${KEY}${build}.${mode}${track ? `.${track}` : ''}`;
    this.current = [];
    this.lastT = -1;
    try {
      const raw = localStorage.getItem(this.key);
      this.best = raw ? (JSON.parse(raw) as Stored) : null;
    } catch {
      this.best = null;
    }
  }

  get bestTime(): number | null {
    return this.best?.time ?? null;
  }

  /// A new lap started: forget the partial recording.
  lapStarted() {
    this.current = [];
    this.lastT = -1;
  }

  /// Record the car at lap time `t` from the worker's state array.
  record(t: number, s: Float32Array) {
    if (t < this.lastT) this.lapStarted();
    if (this.lastT >= 0 && t - this.lastT < STEP) return;
    this.lastT = t;
    this.current.push([t, s[0], s[1], s[2], s[3], s[4], s[5], s[6]].map((v) => Math.round(v * 1000) / 1000));
  }

  /// A lap just finished in `time` seconds. Keeps it if it counted and beats the stored ghost.
  /// Returns true when it became the new ghost.
  lapFinished(time: number, valid: boolean): boolean {
    const samples = this.current;
    this.lapStarted();
    if (!valid || samples.length < 10) return false;
    if (this.best && this.best.time <= time) return false;
    this.best = { time, samples };
    try {
      localStorage.setItem(this.key, JSON.stringify(this.best));
    } catch {
      /* storage full or private mode: the ghost lasts for this session */
    }
    return true;
  }

  clear() {
    this.best = null;
    try {
      localStorage.removeItem(this.key);
    } catch {
      /* nothing stored */
    }
  }

  /// The ghost's pose `t` seconds after it set off: [x y z qx qy qz qw], or an empty array when there is nothing
  /// to show. It loops, so past the end of its lap it carries straight on into the next one.
  pose(t: number): Float32Array {
    const b = this.best;
    if (!b || t < 0 || b.time <= 0) return new Float32Array(0);
    t %= b.time;
    const s = b.samples;
    // Samples are evenly spaced, so jump close and walk.
    let i = Math.min(s.length - 2, Math.max(0, Math.floor(t / STEP) - 1));
    while (i > 0 && s[i][0] > t) i--;
    while (i < s.length - 2 && s[i + 1][0] < t) i++;
    const a = s[i];
    const c = s[i + 1];
    const k = Math.min(1, Math.max(0, (t - a[0]) / Math.max(1e-6, c[0] - a[0])));
    const out = new Float32Array(7);
    for (let j = 0; j < 3; j++) out[j] = a[j + 1] + (c[j + 1] - a[j + 1]) * k;
    // Quaternions: take the shorter way round, then blend and normalise (fine for 50 ms apart).
    const dot = a[4] * c[4] + a[5] * c[5] + a[6] * c[6] + a[7] * c[7];
    const sign = dot < 0 ? -1 : 1;
    let n = 0;
    for (let j = 0; j < 4; j++) {
      out[3 + j] = a[4 + j] + (sign * c[4 + j] - a[4 + j]) * k;
      n += out[3 + j] * out[3 + j];
    }
    n = Math.sqrt(n) || 1;
    for (let j = 0; j < 4; j++) out[3 + j] /= n;
    return out;
  }
}
