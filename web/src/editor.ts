// The track editor: a top-down canvas where you drag corner points, add them by grabbing the track between two
// points, and remove them. The smooth centreline is the same Catmull-Rom curve the physics and renderer use.

import type { Corner, TrackFile } from './tracks';

type Pt = [number, number];

/// Highest and lowest a corner may be raised or lowered, m (the physics also limits the slope to 30%).
export const MAX_HEIGHT = 40;

/// The smoothed centreline through the control points, about every `step` metres along each span.
export function smooth(cp: readonly (readonly number[])[], step = 3): Pt[] {
  const n = cp.length;
  const out: Pt[] = [];
  if (n < 3) return out;
  const at = (i: number) => cp[((i % n) + n) % n];
  for (let i = 0; i < n; i++) {
    const [p0, p1, p2, p3] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
    const seg = Math.max(1, Math.ceil(Math.hypot(p2[0] - p1[0], p2[1] - p1[1]) / step));
    for (let k = 0; k < seg; k++) {
      const t = k / seg, t2 = t * t, t3 = t2 * t;
      const f = (a: number, b: number, c: number, d: number) =>
        0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t2 + (3 * b - a - 3 * c + d) * t3);
      out.push([f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]);
    }
  }
  return out;
}

const HIT_PX = 14;

export class TrackEditor {
  track: TrackFile | null = null;
  selected = -1;
  /// Called after every edit (drag finished, point added or removed).
  onChange: () => void = () => {};
  /// Called when the selected corner changes (-1 for none).
  onSelect: (i: number) => void = () => {};
  private scale = 1;
  private cx = 0;
  private cy = 0;
  private drag: { kind: 'point'; i: number } | { kind: 'pan'; x: number; y: number; cx: number; cy: number } | null = null;
  private moved = false;

  constructor(private canvas: HTMLCanvasElement) {
    canvas.addEventListener('pointerdown', (e) => this.down(e));
    canvas.addEventListener('pointermove', (e) => this.move(e));
    canvas.addEventListener('pointerup', (e) => this.up(e));
    canvas.addEventListener('pointercancel', (e) => this.up(e));
    canvas.addEventListener('wheel', (e) => {
      e.preventDefault();
      const [wx, wy] = this.toWorld(e.offsetX, e.offsetY);
      this.scale = Math.min(20, Math.max(0.05, this.scale * Math.exp(-e.deltaY * 0.0015)));
      // Keep the point under the cursor still while zooming.
      const [sx, sy] = this.toScreen(wx, wy);
      this.cx += (sx - e.offsetX) / this.scale;
      this.cy -= (sy - e.offsetY) / this.scale;
      this.draw();
    }, { passive: false });
    new ResizeObserver(() => this.draw()).observe(canvas);
  }

  /// Edit a track (a copy is not made: edits change it in place). Frames the whole track.
  open(t: TrackFile) {
    this.track = t;
    this.select(-1);
    this.fit();
  }

  fit() {
    const t = this.track;
    if (!t) return;
    const xs = t.control_points.map((p) => p[0]), ys = t.control_points.map((p) => p[1]);
    const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
    const { w, h } = this.size();
    this.cx = (x0 + x1) / 2;
    this.cy = (y0 + y1) / 2;
    this.scale = Math.min(w / (x1 - x0 + 120), h / (y1 - y0 + 120));
    this.draw();
  }

  /// Height of the selected corner, m (0 when none is selected).
  selectedHeight(): number {
    const p = this.track?.control_points[this.selected];
    return p?.[2] ?? 0;
  }

  /// Raise or lower the selected corner.
  setHeight(h: number) {
    const t = this.track;
    if (!t || this.selected < 0) return;
    const [x, y] = t.control_points[this.selected];
    const z = Math.max(-MAX_HEIGHT, Math.min(MAX_HEIGHT, Math.round(h * 10) / 10));
    t.control_points[this.selected] = z ? [x, y, z] : [x, y];
    this.draw();
    this.onChange();
  }

  private select(i: number) {
    this.selected = i;
    this.onSelect(i);
  }

  /// Remove the selected corner (a circuit keeps at least 4).
  removeSelected() {
    const t = this.track;
    if (!t || this.selected < 0 || t.control_points.length <= 4) return;
    t.control_points.splice(this.selected, 1);
    this.select(-1);
    this.draw();
    this.onChange();
  }

  /// Make the selected corner the start line.
  startHere() {
    const t = this.track;
    if (!t || this.selected <= 0) return;
    t.control_points = [...t.control_points.slice(this.selected), ...t.control_points.slice(0, this.selected)];
    this.select(0);
    this.draw();
    this.onChange();
  }

  /// Drive the other way round.
  reverse() {
    const t = this.track;
    if (!t) return;
    const [first, ...rest] = t.control_points;
    t.control_points = [first, ...rest.reverse()];
    this.select(-1);
    this.draw();
    this.onChange();
  }

  private size() {
    return { w: this.canvas.clientWidth || 1, h: this.canvas.clientHeight || 1 };
  }

  // World y points up (north); screen y points down.
  private toScreen(x: number, y: number): Pt {
    const { w, h } = this.size();
    return [w / 2 + (x - this.cx) * this.scale, h / 2 - (y - this.cy) * this.scale];
  }

  private toWorld(sx: number, sy: number): Pt {
    const { w, h } = this.size();
    return [this.cx + (sx - w / 2) / this.scale, this.cy - (sy - h / 2) / this.scale];
  }

  private down(e: PointerEvent) {
    const t = this.track;
    if (!t) return;
    this.canvas.setPointerCapture(e.pointerId);
    this.moved = false;
    const pts = t.control_points;
    // A corner point?
    let best = -1, bestD = HIT_PX;
    pts.forEach((p, i) => {
      const [sx, sy] = this.toScreen(p[0], p[1]);
      const d = Math.hypot(sx - e.offsetX, sy - e.offsetY);
      if (d < bestD) { best = i; bestD = d; }
    });
    if (best >= 0) {
      this.select(best);
      this.drag = { kind: 'point', i: best };
      this.draw();
      return;
    }
    // The track between two corners: add a corner there.
    const hit = this.segmentAt(e.offsetX, e.offsetY);
    if (hit >= 0) {
      const [x, y] = this.toWorld(e.offsetX, e.offsetY).map((v) => Math.round(v * 2) / 2);
      // A new corner starts at the height between its neighbours.
      const z = Math.round((((pts[hit][2] ?? 0) + (pts[(hit + 1) % pts.length][2] ?? 0)) / 2) * 10) / 10;
      pts.splice(hit + 1, 0, z ? [x, y, z] : [x, y]);
      this.select(hit + 1);
      this.drag = { kind: 'point', i: hit + 1 };
      this.moved = true;
      this.draw();
      return;
    }
    this.select(-1);
    this.drag = { kind: 'pan', x: e.offsetX, y: e.offsetY, cx: this.cx, cy: this.cy };
    this.draw();
  }

  /// Which span (from corner i to i+1) passes under the pointer, or -1.
  private segmentAt(sx: number, sy: number): number {
    const t = this.track!;
    const cp = t.control_points;
    const n = cp.length;
    const reach = Math.max(HIT_PX, (t.width_m / 2) * this.scale);
    let best = -1, bestD = reach;
    for (let i = 0; i < n; i++) {
      // Sample this span of the smooth curve.
      const span = smooth([cp[(i - 1 + n) % n], cp[i], cp[(i + 1) % n], cp[(i + 2) % n]], 2);
      // smooth() of 4 points returns 4 spans; the second is i -> i+1.
      const a = Math.max(1, Math.ceil(Math.hypot(cp[i][0] - cp[(i - 1 + n) % n][0], cp[i][1] - cp[(i - 1 + n) % n][1]) / 2));
      const b = Math.max(1, Math.ceil(Math.hypot(cp[(i + 1) % n][0] - cp[i][0], cp[(i + 1) % n][1] - cp[i][1]) / 2));
      for (const p of span.slice(a, a + b)) {
        const [px, py] = this.toScreen(p[0], p[1]);
        const d = Math.hypot(px - sx, py - sy);
        if (d < bestD) { best = i; bestD = d; }
      }
    }
    return best;
  }

  private move(e: PointerEvent) {
    const d = this.drag;
    const t = this.track;
    if (!d || !t) return;
    this.moved = true;
    if (d.kind === 'point') {
      const [x, y] = this.toWorld(e.offsetX, e.offsetY).map((v) => Math.round(v * 2) / 2);
      const z = t.control_points[d.i][2];
      t.control_points[d.i] = (z ? [x, y, z] : [x, y]) as Corner;
    } else {
      this.cx = d.cx - (e.offsetX - d.x) / this.scale;
      this.cy = d.cy + (e.offsetY - d.y) / this.scale;
    }
    this.draw();
  }

  private up(_e: PointerEvent) {
    const was = this.drag;
    this.drag = null;
    if (was?.kind === 'point' && this.moved) this.onChange();
  }

  draw() {
    const c = this.canvas;
    const dpr = window.devicePixelRatio || 1;
    const { w, h } = this.size();
    if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
      c.width = Math.round(w * dpr);
      c.height = Math.round(h * dpr);
    }
    const g = c.getContext('2d')!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.fillStyle = '#3f6b35';
    g.fillRect(0, 0, w, h);
    // A 50 m grid, so sizes are easy to judge.
    g.strokeStyle = 'rgba(255,255,255,0.08)';
    g.lineWidth = 1;
    const [wx0, wy1] = this.toWorld(0, 0), [wx1, wy0] = this.toWorld(w, h);
    const grid = this.scale < 0.3 ? 250 : 50;
    g.beginPath();
    for (let x = Math.floor(wx0 / grid) * grid; x < wx1; x += grid) { const [sx] = this.toScreen(x, 0); g.moveTo(sx, 0); g.lineTo(sx, h); }
    for (let y = Math.floor(wy0 / grid) * grid; y < wy1; y += grid) { const [, sy] = this.toScreen(0, y); g.moveTo(0, sy); g.lineTo(w, sy); }
    g.stroke();
    g.fillStyle = 'rgba(255,255,255,0.5)';
    g.font = '11px Inter, sans-serif';
    g.fillText(`grid ${grid} m`, 8, h - 8);
    const t = this.track;
    if (!t) return;
    const line = smooth(t.control_points);
    const path = () => {
      g.beginPath();
      line.forEach(([x, y], i) => { const [sx, sy] = this.toScreen(x, y); if (i) g.lineTo(sx, sy); else g.moveTo(sx, sy); });
      g.closePath();
    };
    g.lineJoin = 'round';
    // Kerbs, asphalt, then the centre.
    path();
    g.strokeStyle = '#c4302a';
    g.lineWidth = Math.max(3, (t.width_m + 2 * (t.kerb_width_m ?? 0.9)) * this.scale);
    g.stroke();
    path();
    g.strokeStyle = '#4e5057';
    g.lineWidth = Math.max(2, t.width_m * this.scale);
    g.stroke();
    path();
    g.strokeStyle = 'rgba(255,255,255,0.35)';
    g.setLineDash([6, 6]);
    g.lineWidth = 1;
    g.stroke();
    g.setLineDash([]);
    // Start line across the track at the first corner, and an arrow for the driving direction.
    const cp = t.control_points;
    if (line.length > 2) {
      const [a, b] = [line[0], line[1]];
      const len = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
      const [dx, dy] = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
      const hw = t.width_m / 2;
      const [s0, s1] = [this.toScreen(a[0] - dy * hw, a[1] + dx * hw), this.toScreen(a[0] + dy * hw, a[1] - dx * hw)];
      g.strokeStyle = '#fff';
      g.lineWidth = 4;
      g.beginPath(); g.moveTo(...s0); g.lineTo(...s1); g.stroke();
      const tip = this.toScreen(a[0] + dx * 30, a[1] + dy * 30);
      const base = this.toScreen(a[0] + dx * 12, a[1] + dy * 12);
      g.strokeStyle = '#ffd23f';
      g.lineWidth = 3;
      g.beginPath(); g.moveTo(...base); g.lineTo(...tip); g.stroke();
    }
    // Corner points, with their height when they are raised or lowered.
    g.font = '600 11px Inter, sans-serif';
    g.textBaseline = 'middle';
    cp.forEach((p, i) => {
      const [sx, sy] = this.toScreen(p[0], p[1]);
      g.fillStyle = i === this.selected ? '#ffd23f' : i === 0 ? '#fff' : '#111';
      g.strokeStyle = i === this.selected ? '#111' : '#fff';
      g.lineWidth = 2;
      g.fillRect(sx - 6, sy - 6, 12, 12);
      g.strokeRect(sx - 6, sy - 6, 12, 12);
      const z = p[2] ?? 0;
      if (z || i === this.selected) {
        const text = `${z > 0 ? '+' : ''}${z} m`;
        const w = g.measureText(text).width + 8;
        g.fillStyle = z > 0 ? 'rgba(150,80,20,0.85)' : z < 0 ? 'rgba(30,70,150,0.85)' : 'rgba(0,0,0,0.6)';
        g.fillRect(sx + 9, sy - 8, w, 16);
        g.fillStyle = '#fff';
        g.fillText(text, sx + 13, sy);
      }
    });
    g.textBaseline = 'alphabetic';
  }
}
