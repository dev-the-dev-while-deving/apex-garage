// Speed lines: faint streaks that rush out from the middle of the view towards the edges once the car is going
// properly fast. Also the grip-limit edge (see drawEdge). Drawn on a small canvas over the game and scaled up
// with hard pixels, so they match the pixel art. Only the picture: nothing here touches the physics.

/// Streaks start to show at this speed and are at full strength by FULL, m/s.
const FROM = 22; // about 80 km/h
const FULL = 70; // about 250 km/h
const MAX_STREAKS = 70;

const BANDS = 4;

interface Streak { a: number; r: number; len: number; }

export class SpeedLines {
  private ctx: CanvasRenderingContext2D | null;
  private streaks: Streak[] = [];
  private shown = false;
  private limit = 0;
  private edge: CanvasGradient | null = null;
  private viewW = 320;
  private viewH = 180;
  /// Pre-allocated per-alpha-band line segments ([x0, y0, x1, y1, ...]) to batch strokes with zero GC churn.
  private bandSegs: Float32Array[] = Array.from({ length: BANDS }, () => new Float32Array(MAX_STREAKS * 4));
  private bandLen = new Int32Array(BANDS);

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext('2d');
    const winW = () => (typeof window !== 'undefined' ? window.innerWidth : 320);
    const winH = () => (typeof window !== 'undefined' ? window.innerHeight : 180);
    const setSize = (cw: number, ch: number) => {
      this.viewW = 320;
      this.viewH = Math.max(120, Math.round(320 * Math.max(1, ch) / Math.max(1, cw)));
    };
    setSize(canvas.clientWidth || winW(), canvas.clientHeight || winH());
    if (typeof ResizeObserver !== 'undefined') {
      const ro = new ResizeObserver((entries) => {
        for (const entry of entries) {
          if (entry.target === canvas) setSize(entry.contentRect.width, entry.contentRect.height);
        }
      });
      ro.observe(canvas);
    } else if (typeof window !== 'undefined') {
      window.addEventListener('resize', () => setSize(winW(), winH()));
    }
  }

  /// Once per frame. `speed` in m/s; `on` false clears the overlay (menus, pause, effects off). `limit` (0 to 1,
  /// from drive-feel.ts's limitCue) darkens the edges of the view as the tyres reach their grip limit.
  update(speed: number, dt: number, on: boolean, limit = 0) {
    const ctx = this.ctx;
    if (!ctx) return;
    const t = on ? Math.min(1, Math.max(0, (speed - FROM) / (FULL - FROM))) : 0;
    // Eased, so the edge breathes in and out rather than flickering with each bump.
    const target = on ? limit : 0;
    this.limit += (target - this.limit) * Math.min(1, dt * (target > this.limit ? 10 : 4));
    if (t <= 0) this.streaks.length = 0;
    if (t <= 0 && this.limit < 0.01) {
      if (this.shown) { ctx.clearRect(0, 0, this.canvas.width, this.canvas.height); this.shown = false; }
      return;
    }
    // A low-resolution canvas the shape of the window (dimensions updated by ResizeObserver).
    const w = this.viewW, h = this.viewH;
    if (this.canvas.width !== w || this.canvas.height !== h) { this.canvas.width = w; this.canvas.height = h; this.edge = null; }
    ctx.clearRect(0, 0, w, h);
    this.shown = true;
    if (this.limit >= 0.01) this.drawEdge(ctx, w, h);
    const want = Math.round(MAX_STREAKS * t);
    while (this.streaks.length < want) this.streaks.push(spawn(true));
    if (this.streaks.length > want) this.streaks.length = want;
    if (!this.streaks.length) return;
    // The vanishing point, a little above the middle (where the road meets the horizon in the chase view).
    const cx = w / 2, cy = h * 0.44, reach = Math.hypot(cx, cy) * 1.1;
    const sqrtT = Math.sqrt(t);
    this.bandLen.fill(0);
    for (let i = 0; i < this.streaks.length; i++) {
      const s = this.streaks[i];
      // Out from the middle faster the further out it is, as scenery does in perspective.
      s.r += s.r * (0.6 + 2.4 * t) * dt * (speed / 30);
      if (s.r > 1.15) { this.streaks[i] = spawn(false); continue; }
      const alpha = Math.min(1, Math.max(0, (s.r - 0.3) * 2));
      if (alpha <= 0) continue;
      const band = Math.min(BANDS - 1, Math.floor(alpha * BANDS));
      const r0 = s.r * reach, r1 = s.r * (1 + s.len * (0.5 + t)) * reach;
      const dx = Math.cos(s.a), dy = Math.sin(s.a);
      const buf = this.bandSegs[band];
      const off = this.bandLen[band];
      buf[off] = Math.round(cx + dx * r0) + 0.5;
      buf[off + 1] = Math.round(cy + dy * r0) + 0.5;
      buf[off + 2] = Math.round(cx + dx * r1) + 0.5;
      buf[off + 3] = Math.round(cy + dy * r1) + 0.5;
      this.bandLen[band] = off + 4;
    }
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = 1;
    for (let b = 0; b < BANDS; b++) {
      const len = this.bandLen[b];
      if (!len) continue;
      const buf = this.bandSegs[b];
      // Stronger towards the edges, where real motion blur is too.
      ctx.globalAlpha = ((b + 0.5) / BANDS) * 0.5 * sqrtT;
      ctx.beginPath();
      for (let k = 0; k < len; k += 4) {
        ctx.moveTo(buf[k], buf[k + 1]);
        ctx.lineTo(buf[k + 2], buf[k + 3]);
      }
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
  }

  /// The grip-limit cue: the edges of the view close in a little, warm and dark, like tunnel vision under load.
  /// Faint as the tyres near their limit, firmer in a slide; the middle of the view is never touched.
  private drawEdge(ctx: CanvasRenderingContext2D, w: number, h: number) {
    if (!this.edge) {
      const r = Math.hypot(w, h) / 2;
      const g = ctx.createRadialGradient(w / 2, h * 0.5, r * 0.45, w / 2, h * 0.5, r);
      g.addColorStop(0, 'rgba(40,8,0,0)');
      g.addColorStop(0.6, 'rgba(40,8,0,0.55)');
      g.addColorStop(1, 'rgba(20,0,0,1)');
      this.edge = g;
    }
    ctx.globalAlpha = 0.5 * this.limit;
    ctx.fillStyle = this.edge;
    ctx.fillRect(0, 0, w, h);
    ctx.globalAlpha = 1;
  }
}

/// A new streak somewhere round the edge of the view (`anywhere` spreads the first ones over the whole band).
function spawn(anywhere: boolean): Streak {
  return {
    a: Math.random() * Math.PI * 2,
    r: anywhere ? 0.35 + Math.random() * 0.7 : 0.35 + Math.random() * 0.15,
    len: 0.08 + Math.random() * 0.14,
  };
}
