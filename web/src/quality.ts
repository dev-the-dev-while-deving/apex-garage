// Frame-rate governor. The world is drawn low-res and scaled up, so the cheapest way to hold 60 fps on a slow
// device is to draw fewer lines (a coarser pixel floor) and fewer particles. AUTO watches the frame rate while
// driving and steps down when it falls, then back up when there is room. It only keeps a lower level when that
// level measurably helped: on a 30 Hz screen, or when the physics rather than the drawing is the limit, a coarser
// picture buys nothing, so it goes back to full quality and stops adjusting.

export type Quality = 'auto' | 'high' | 'low';

export interface Level {
  /// How many pixel sizes coarser than the look's own the world is drawn. Each step always draws fewer pixels,
  /// on any screen and with any look (a fixed line count did nothing on most screens, where the look's pixel is
  /// already coarser, and AUTO then gave up thinking lowering didn't help).
  step: number;
  /// Highest particle level allowed: 0 off, 1 low, 2 high. Screen-space tracing follows it.
  effects: number;
  /// Draw the shadow map.
  shadows: boolean;
}

// The picture is the game, so every cheaper effect goes before the pixels grow: first particles and half the
// tracing, then all tracing, then shadows, and only last one size coarser (never more: coarser pixels are what
// made the world look blocky).
export const LEVELS: readonly Level[] = [
  { step: 0, effects: 2, shadows: true },
  { step: 0, effects: 1, shadows: true },
  { step: 0, effects: 0, shadows: true },
  { step: 0, effects: 0, shadows: false },
  { step: 1, effects: 0, shadows: false },
];
export const LOW_LEVEL = 3;

export function shadowsAt(level: number): boolean {
  return LEVELS[level]?.shadows ?? true;
}

/// How many pixel sizes coarser than the look the world is drawn at a level.
export function pixelStep(level: number): number {
  return LEVELS[level]?.step ?? 0;
}

export function effectsFor(level: number, chosen: number): number {
  return Math.min(chosen, LEVELS[level]?.effects ?? 2);
}

const WINDOW_S = 2;
/// Below this a window counts as slow; above `GOOD` as having room to spare.
const SLOW = 48;
const GOOD = 57;
/// Good windows in a row before trying the next level up.
const GOOD_STREAK = 4;
/// A step down has to buy at least this much frame rate to be worth keeping.
const MUST_HELP = 1.1;

export class Governor {
  mode: Quality;
  level: number;
  /// No more adjusting this session: lowering didn't help, or raising was tried and failed.
  frozen = false;
  private frames = 0;
  private time = 0;
  private good = 0;
  private probing = false;
  private fpsAt: number[] = [];

  constructor(mode: Quality, saved = 0) {
    this.mode = mode;
    this.level = mode === 'high' ? 0 : mode === 'low' ? LOW_LEVEL : clampLevel(saved);
  }

  setMode(mode: Quality) {
    this.mode = mode;
    this.level = mode === 'high' ? 0 : mode === 'low' ? LOW_LEVEL : this.level;
    this.reset();
  }

  /// Start watching afresh, for a new drive.
  reset() {
    this.frozen = false;
    this.frames = 0;
    this.time = 0;
    this.good = 0;
    this.probing = false;
    this.fpsAt = [];
  }

  /// One drawn frame `dt` seconds after the last, while driving. Answers whether the level changed.
  frame(dt: number): boolean {
    if (this.mode !== 'auto' || this.frozen) return false;
    // A long gap is the tab in the background or a load hitch, not the frame rate: start the window again.
    if (!(dt > 0) || dt > 0.25) {
      this.frames = 0;
      this.time = 0;
      return false;
    }
    this.frames++;
    this.time += dt;
    if (this.time < WINDOW_S) return false;
    const fps = this.frames / this.time;
    this.frames = 0;
    this.time = 0;
    return this.judge(fps);
  }

  private judge(fps: number): boolean {
    const was = this.level;
    this.fpsAt[this.level] = fps;
    if (fps < SLOW) {
      this.good = 0;
      if (this.probing) {
        // Raising was too much: back down, and stay.
        this.level++;
        this.frozen = true;
      } else if (this.level > 1 && this.fpsAt[this.level - 1] !== undefined && fps < this.fpsAt[this.level - 1] * MUST_HELP) {
        // (The first step, fewer particles, isn't judged: it often buys little, and the next steps, no tracing
        // or no shadows, may still be what the device needs.)
        // The last step down bought nothing: the limit is elsewhere. Keep the best-looking level that is about as
        // fast as the fastest seen, and stop.
        const best = Math.max(...this.fpsAt.filter((f) => f !== undefined));
        this.level = this.fpsAt.findIndex((f) => f !== undefined && f >= best / MUST_HELP);
        this.frozen = true;
      } else if (this.level < LEVELS.length - 1) {
        this.level++;
      }
    } else if (fps > GOOD && this.level > 0) {
      if (++this.good >= GOOD_STREAK) {
        this.good = 0;
        this.level--;
        this.fpsAt = [];
        this.probing = true;
        return true;
      }
    } else {
      this.good = 0;
    }
    if (fps >= SLOW) this.probing = false;
    return this.level !== was;
  }
}

function clampLevel(n: unknown): number {
  return typeof n === 'number' && Number.isInteger(n) ? Math.max(0, Math.min(LEVELS.length - 1, n)) : 0;
}
