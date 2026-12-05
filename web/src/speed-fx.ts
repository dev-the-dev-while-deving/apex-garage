// Speed lines: faint streaks that rush out from the middle of the view towards the edges once the car is going
// properly fast. Drawn on a small canvas over the game and scaled up with hard pixels, so they match the pixel
// art. Only the picture: nothing here touches the physics.

/// Streaks start to show at this speed and are at full strength by FULL, m/s.
const FROM = 22; // about 80 km/h
const FULL = 70; // about 250 km/h
const MAX_STREAKS = 70;

interface Streak { a: number; r: number; len: number; }

export class SpeedLines {
  private ctx: CanvasRenderingContext2D | null;
  private streaks: Streak[] = [];
  private shown = false;

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext('2d');
  }

  /// Once per frame. `speed` in m/s; `on` false clears the overlay (menus, pause, effects off).
  update(speed: number, dt: number, on: boolean) {
    const ctx = this.ctx;
    if (!ctx) return;
    const t = on ? Math.min(1, Math.max(0, (speed - FROM) / (FULL - FROM))) : 0;
    if (t <= 0) {
      if (this.shown) { ctx.clearRect(0, 0, this.canvas.width, this.canvas.height); this.shown = false; }
      this.streaks.length = 0;
      return;
    }
    // A low-resolution canvas the shape of the window.
    const w = 320, h = Math.max(120, Math.round(320 * innerHeight / Math.max(1, innerWidth)));
    if (this.canvas.width !== w || this.canvas.height !== h) { this.canvas.width = w; this.canvas.height = h; }
    ctx.clearRect(0, 0, w, h);
    this.shown = true;
    const want = Math.round(MAX_STREAKS * t);
    while (this.streaks.length < want) this.streaks.push(spawn(true));
    if (this.streaks.length > want) this.streaks.length = want;
    // The vanishing point, a little above the middle (where the road meets the horizon in the chase view).
    const cx = w / 2, cy = h * 0.44, reach = Math.hypot(cx, cy) * 1.1;
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = 1;
    for (let i = 0; i < this.streaks.length; i++) {
      const s = this.streaks[i];
      // Out from the middle faster the further out it is, as scenery does in perspective.
      s.r += s.r * (0.6 + 2.4 * t) * dt * (speed / 30);
      if (s.r > 1.15) { this.streaks[i] = spawn(false); continue; }
      const r0 = s.r * reach, r1 = s.r * (1 + s.len * (0.5 + t)) * reach;
      const dx = Math.cos(s.a), dy = Math.sin(s.a);
      // Stronger towards the edges, where real motion blur is too.
      ctx.globalAlpha = Math.min(1, (s.r - 0.3) * 2) * 0.5 * Math.sqrt(t);
      ctx.beginPath();
      ctx.moveTo(Math.round(cx + dx * r0) + 0.5, Math.round(cy + dy * r0) + 0.5);
      ctx.lineTo(Math.round(cx + dx * r1) + 0.5, Math.round(cy + dy * r1) + 0.5);
      ctx.stroke();
    }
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
