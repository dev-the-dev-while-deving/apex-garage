// Rare moments on the night road: a meteor shower, the northern lights over the cold lands, fireworks over a city,
// lightning in a storm. Each 3 km stretch of a world may hold one, drawn from the world's seed, the land and the
// sky, so the same world has its moments in the same places. Drawn on a small canvas over the sky and scaled up
// with hard pixels, like the speed lines. Only the picture.

export type MomentKind = 'meteors' | 'aurora' | 'fireworks' | 'lightning';

/// How long a stretch is, m, and how long a moment plays once it starts, s.
export const STRETCH_M = 3000;
export const LASTS_S = 28;

/// Biome indices (crates/spec Biome::ALL).
const CITY = 7;
const COLD = new Set([3, 5, 9, 11]); // alpine valley, mountain pass, salt flats, tundra

export const MOMENT_NAMES: Record<MomentKind, string> = {
  meteors: 'METEOR SHOWER',
  aurora: 'NORTHERN LIGHTS',
  fireworks: 'FIREWORKS OVER THE CITY',
  lightning: 'LIGHTNING STORM',
};

function rand(seed: number, a: number, b = 0): number {
  let h = (seed ^ Math.imul(a + 1, 0x9e3779b1) ^ Math.imul(b + 7, 0x85ebca6b)) >>> 0;
  h = Math.imul(h ^ (h >>> 16), 0x7feb352d);
  h = Math.imul(h ^ (h >>> 15), 0x846ca68b);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

/// The moment of stretch `n` of world `seed`, in land `biome` under sky `sky`, if any. The first stretch has none.
export function momentAt(seed: number, n: number, biome: number, sky: string): MomentKind | null {
  if (n < 1) return null;
  const r = rand(seed ^ 0x4d0e, n);
  if (sky === 'rain') return r < 0.3 ? 'lightning' : null;
  if (sky !== 'clear') return null;
  if (biome === CITY) return r < 0.18 ? 'fireworks' : null;
  if (COLD.has(biome) && r < 0.3) return 'aurora';
  return r > 0.9 ? 'meteors' : null;
}

/// Draws the moment playing, if any, on its canvas.
export class Moments {
  private ctx: CanvasRenderingContext2D | null;
  private kind: MomentKind | null = null;
  private seed = 0;
  private t = 0;
  private shown = false;

  private canvas: HTMLCanvasElement;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d');
    canvas.width = 320;
    canvas.height = 180;
  }

  /// Start `kind` (`seed` varies its details).
  start(kind: MomentKind, seed: number) {
    this.kind = kind;
    this.seed = seed;
    this.t = 0;
  }

  get playing(): MomentKind | null {
    return this.kind;
  }

  /// Once per frame; `on` false clears it (menus, pause).
  update(dt: number, on: boolean) {
    const ctx = this.ctx;
    if (!ctx) return;
    if (!on || !this.kind) {
      if (this.shown) ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
      this.shown = false;
      return;
    }
    this.t += dt;
    if (this.t > LASTS_S) {
      this.kind = null;
      return;
    }
    // Fade in and out over the first and last three seconds.
    const fade = Math.min(1, this.t / 3, (LASTS_S - this.t) / 3);
    ctx.clearRect(0, 0, 320, 180);
    this.shown = true;
    draw(ctx, this.kind, this.t, this.seed, fade);
  }
}

/// One frame of moment `kind` at time `t` s, on a 320 by 180 canvas, at strength `fade` (0 to 1).
export function draw(ctx: CanvasRenderingContext2D, kind: MomentKind, t: number, seed: number, fade: number) {
  if (kind === 'meteors') {
    // A streak every half second or so, each lasting 0.7 s, across the top of the sky.
    for (let i = Math.floor(t / 0.45) - 2; i <= Math.floor(t / 0.45); i++) {
      if (i < 0) continue;
      const age = t - i * 0.45;
      if (age < 0 || age > 0.7) continue;
      const x0 = 20 + rand(seed, i, 1) * 280;
      const y0 = 4 + rand(seed, i, 2) * 40;
      const dir = rand(seed, i, 3) < 0.5 ? -1 : 1;
      const k = age / 0.7;
      const hx = x0 + dir * 60 * k;
      const hy = y0 + 22 * k;
      const a = fade * (1 - k);
      ctx.strokeStyle = `rgba(220,235,255,${a.toFixed(3)})`;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(hx - dir * 14, hy - 5);
      ctx.lineTo(hx, hy);
      ctx.stroke();
      ctx.fillStyle = `rgba(255,255,255,${a.toFixed(3)})`;
      ctx.fillRect(Math.round(hx), Math.round(hy), 1, 1);
    }
  } else if (kind === 'aurora') {
    // Three slow curtains of green and teal hanging from the top of the sky.
    for (let c = 0; c < 3; c++) {
      const base = 30 + c * 12;
      for (let x = 0; x < 320; x += 2) {
        const wave = Math.sin(x / 37 + t * 0.35 + c * 2.1) * 8 + Math.sin(x / 13 + t * 0.8 + c) * 3;
        const top = base + wave - 22;
        const h = 26 + Math.sin(x / 21 + t * 0.5 + c * 1.3) * 8;
        const a = fade * (0.10 + 0.07 * Math.sin(x / 9 + t * 1.3 + c));
        const g = ctx.createLinearGradient(0, top, 0, top + h);
        g.addColorStop(0, `rgba(120,80,200,0)`);
        g.addColorStop(0.6, `rgba(${c === 1 ? 90 : 60},255,${c === 2 ? 210 : 150},${a.toFixed(3)})`);
        g.addColorStop(1, `rgba(60,255,150,0)`);
        ctx.fillStyle = g;
        ctx.fillRect(x, top, 2, h);
      }
    }
  } else if (kind === 'fireworks') {
    // A burst every second, sparks flying out, falling and fading over 1.6 s.
    const colours = ['255,80,80', '255,210,90', '120,200,255', '200,120,255', '120,255,160'];
    for (let i = Math.floor(t / 0.9) - 2; i <= Math.floor(t / 0.9); i++) {
      if (i < 0) continue;
      const age = t - i * 0.9;
      if (age < 0 || age > 1.6) continue;
      const cx = 40 + rand(seed, i, 4) * 240;
      const cy = 18 + rand(seed, i, 5) * 40;
      const col = colours[Math.floor(rand(seed, i, 6) * colours.length)];
      const a = fade * (1 - age / 1.6);
      ctx.fillStyle = `rgba(${col},${a.toFixed(3)})`;
      for (let p = 0; p < 24; p++) {
        const ang = (p / 24) * Math.PI * 2;
        const r = 22 * Math.min(1, age * 2.2);
        ctx.fillRect(Math.round(cx + Math.cos(ang) * r), Math.round(cy + Math.sin(ang) * r + 8 * age * age), 1, 1);
      }
    }
  } else {
    // Lightning: now and then a white flash and a jagged bolt.
    const i = Math.floor(t / 3.1);
    const age = t - i * 3.1;
    if (rand(seed, i, 7) < 0.6 && age < 0.25) {
      const a = fade * (1 - age / 0.25);
      ctx.fillStyle = `rgba(220,225,255,${(a * 0.35).toFixed(3)})`;
      ctx.fillRect(0, 0, 320, 180);
      ctx.strokeStyle = `rgba(255,255,255,${a.toFixed(3)})`;
      ctx.beginPath();
      let x = 40 + rand(seed, i, 8) * 240;
      let y = 0;
      ctx.moveTo(x, y);
      for (let k = 0; k < 7; k++) {
        x += (rand(seed, i, 10 + k) - 0.5) * 18;
        y += 9;
        ctx.lineTo(x, y);
      }
      ctx.stroke();
    }
  }
}
