// The racing line's live colours, like the classic driving assist: the stretch ahead is coloured from how fast you
// are going now against the target speed at each point. Green: you can carry this speed there. Amber: get ready,
// braking is about a second away. Red: brake now (you can no longer reach that point's target speed without it).
// Beyond the stretch ahead, the line keeps its planned colours.

/// How far ahead the colours follow your speed, m.
const AHEAD = 320;
/// Amber shows this many seconds before the braking point.
const WARN_S = 1.0;

export class LiveLine {
  private plan: Float32Array; // [x, y, target speed m/s, phase] per point
  private live: Float32Array;
  private gap: Float32Array; // distance from each point to the next, m
  private braking = 9;
  private index = -1;
  private key = '';

  constructor(points: Float32Array) {
    this.plan = points;
    this.live = points.slice();
    const n = points.length / 4;
    this.gap = new Float32Array(n);
    const decels: number[] = [];
    for (let i = 0; i < n; i++) {
      const j = (i + 1) % n;
      const d = Math.hypot(points[j * 4] - points[i * 4], points[j * 4 + 1] - points[i * 4 + 1]);
      this.gap[i] = d;
      // The plan's own braking zones tell us how hard this car can brake (its straight-line stops, not the trail braking).
      const v0 = points[i * 4 + 2];
      const v1 = points[j * 4 + 2];
      if (points[i * 4 + 3] < -0.5 && d > 0) decels.push((v0 * v0 - v1 * v1) / (2 * d));
    }
    if (decels.length) {
      decels.sort((a, b) => a - b);
      this.braking = Math.max(3, decels[Math.floor(decels.length * 0.85)]);
    }
  }

  get points(): Float32Array {
    return this.live;
  }

  /// Recolour for a car at (x, y) going `speed` m/s. Returns the new points when any colour changed, else null.
  update(x: number, y: number, speed: number): Float32Array | null {
    const p = this.plan;
    const n = p.length / 4;
    if (n < 3) return null;
    // Find the nearest point: near the last one when we know it, else everywhere.
    const d2 = (i: number) => (p[i * 4] - x) ** 2 + (p[i * 4 + 1] - y) ** 2;
    let best = 0;
    if (this.index < 0) {
      for (let i = 1; i < n; i++) if (d2(i) < d2(best)) best = i;
    } else {
      best = this.index;
      for (let k = -30; k <= 60; k++) {
        const i = (this.index + k + n) % n;
        if (d2(i) < d2(best)) best = i;
      }
      if (d2(best) > 40 * 40) {
        this.index = -1;
        return this.update(x, y, speed);
      }
    }
    this.index = best;

    const out = this.live;
    out.set(p);
    let key = '';
    let dist = 0;
    for (let k = 0; dist < AHEAD && k < n; k++) {
      const i = (best + k) % n;
      const target = p[i * 4 + 2];
      let phase = 1;
      if (speed > target + 0.5) {
        const needed = (speed * speed - target * target) / (2 * this.braking);
        if (dist <= needed) phase = -1;
        else if (dist <= needed + speed * WARN_S) phase = 0;
      }
      out[i * 4 + 3] = phase;
      if (phase !== 1) key += `${k}${phase},`;
      dist += this.gap[i];
    }
    // Only rebuild the line's mesh when the colours actually changed.
    key = `${best}|${key}`;
    if (key === this.key) return null;
    this.key = key;
    return out;
  }
}
