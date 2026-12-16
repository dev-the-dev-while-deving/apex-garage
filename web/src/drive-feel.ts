// What the tyres and the road should sound like, and how strongly to show the grip limit on screen, worked out
// from what the physics reports each frame. Pure functions, so they can be tested without a browser; the sound
// itself is made in the engine worklet (audio.ts) and the picture in speed-fx.ts.
//
// The physics gives, per wheel (FL, FR, RL, RR): the share of the tyre's peak grip in use (1 = at the limit,
// above 1 = past it), how fast the tyre slides over the ground (m/s), and the ground under it (0 road, 1 kerb,
// 2 grass, 3 sand or gravel).

/// Tyres start to "sing" at this share of their grip: the early warning a driver hears before the slide.
export const EDGE_FROM = 0.82;
/// Slide speed (m/s) at which a squeal is at full voice.
const SLIDE_FULL = 5;

export interface TyreVoice {
  /// Squeal loudness for the left and right of the car, 0 to 1.
  squealL: number;
  squealR: number;
  /// Squeal pitch, Hz: a tight, high note at the limit that drops and roughens as the slide grows.
  pitch: number;
  /// How rough the squeal is, 0 (a clean note, near the limit) to 1 (a torn, noisy slide).
  rough: number;
  /// Rumble from wheels on a kerb, 0 to 1, and the rate its stripes pass under the tyres, Hz.
  kerb: number;
  kerbHz: number;
  /// Crunch from wheels on grass, sand or gravel, 0 to 1.
  dirt: number;
}

const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
/// 0 below a, 1 above b, smooth between.
export function smooth(a: number, b: number, x: number): number {
  const t = clamp01((x - a) / (b - a));
  return t * t * (3 - 2 * t);
}

/// The squeal of one tyre, 0 to 1. Near the limit a quiet note (the warning); a real slide is loud. Tyres only
/// squeal on a hard surface, and need to be rolling or spinning for either.
export function squealOf(grip: number, slide: number, surface: number, speed: number): number {
  if (surface >= 2 || !Number.isFinite(grip) || !Number.isFinite(slide)) return 0;
  const edge = 0.2 * smooth(EDGE_FROM, 1.02, grip) * smooth(2, 6, speed);
  const sliding = smooth(0.6, SLIDE_FULL, slide) * (grip > 0.6 ? 1 : 0.4);
  const v = Math.max(edge, sliding);
  return surface === 1 ? v * 0.6 : v;
}

export function tyreVoice(grip: ArrayLike<number>, slide: ArrayLike<number>, surface: ArrayLike<number>, speed: number): TyreVoice {
  const sq = [0, 1, 2, 3].map((i) => squealOf(grip[i], slide[i], surface[i], speed));
  // Each side hears its own tyres most, and a little of the other side's.
  const left = Math.max(sq[0], sq[2]), right = Math.max(sq[1], sq[3]);
  const squealL = clamp01(left + 0.35 * right), squealR = clamp01(right + 0.35 * left);
  let worst = 0;
  for (let i = 0; i < 4; i++) if (surface[i] < 2) worst = Math.max(worst, slide[i] || 0);
  const rough = smooth(1, 9, worst);
  let onKerb = 0, onDirt = 0;
  for (let i = 0; i < 4; i++) {
    if (surface[i] === 1) onKerb++;
    else if (surface[i] >= 2) onDirt++;
  }
  const moving = smooth(1, 8, speed);
  return {
    squealL, squealR,
    pitch: 1150 - 380 * rough,
    rough,
    kerb: clamp01(onKerb / 2) * moving,
    // Painted kerb stripes are about a metre long.
    kerbHz: Math.min(60, speed / 1.0),
    dirt: clamp01(onDirt / 2) * moving,
  };
}

/// The road surface under the car, heard through the tyres: cobbles drum like a long kerb (setts about half a
/// metre apart along the wheel's path, felt as a throb), gravel crunches. `kind` indexes `RoadKind::ALL`
/// (0 asphalt, 1 highway, 2 lane, 3 gravel, 4 cobbles); the car's own kerbs and run-offs still win where louder.
export function roadVoice(v: TyreVoice, kind: number, speed: number): TyreVoice {
  const moving = smooth(1, 8, speed);
  if (kind === 4) return { ...v, kerb: Math.max(v.kerb, 0.5 * moving), kerbHz: v.kerb > 0.5 * moving ? v.kerbHz : Math.min(45, speed / 0.5) };
  if (kind === 3) return { ...v, dirt: Math.max(v.dirt, 0.6 * moving) };
  if (kind === 2) return { ...v, dirt: Math.max(v.dirt, 0.12 * moving) };
  return v;
}

/// How strongly to show the grip limit on screen, 0 to 1: a faint edge as the tyres near their limit, stronger
/// once the car is sliding. Only while the car is moving.
export function limitCue(grip: ArrayLike<number>, slide: ArrayLike<number>, surface: ArrayLike<number>, speed: number): number {
  let most = 0;
  for (let i = 0; i < 4; i++) {
    if (surface[i] >= 2) continue;
    const near = 0.45 * smooth(0.9, 1.05, grip[i] || 0);
    const over = smooth(1.5, 7, slide[i] || 0);
    most = Math.max(most, near, over);
  }
  return most * smooth(4, 10, speed);
}

/// Which way the gear changed: 1 up, -1 down, 0 none. Neutral and reverse do not count as a shift, nor does a
/// jump of several gears at once (a restart puts the car back in first).
export function shiftOf(from: number, to: number): number {
  if (from === to || from <= 0 || to <= 0 || Math.abs(to - from) > 2) return 0;
  return to > from ? 1 : -1;
}
