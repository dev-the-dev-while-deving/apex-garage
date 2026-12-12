// Endless mode's journey: the sky changes as you drive. Each new stretch of land brings weather that suits it
// (monsoon rain and mist on the ghats, cloud on the passes, clear skies over the desert and canyons), and the
// clock runs with the distance, so a long run drives on through sunset and night into the next morning. The
// clock lingers over sunset and sunrise and hurries through the dead of night, so night is a stretch of the
// drive rather than most of it.
// Pure functions, so the page and the tests agree.

export type Sky = 'clear' | 'cloudy' | 'rain' | 'fog';

/// Hours of in-game time per kilometre driven at the clock's normal pace.
export const HOURS_PER_KM = 0.3;

/// Chance of clear, cloudy, rain and fog, per biome (meadow, forest, desert, alpine, ghat, pass, canyon, city).
const ODDS: readonly (readonly [number, number, number, number])[] = [
  [0.6, 0.25, 0.1, 0.05],
  [0.45, 0.25, 0.15, 0.15],
  [0.9, 0.1, 0, 0],
  [0.5, 0.25, 0.1, 0.15],
  [0.25, 0.2, 0.35, 0.2],
  [0.35, 0.3, 0.05, 0.3],
  [0.85, 0.15, 0, 0],
  // The city: often wet, for the reflections.
  [0.4, 0.2, 0.35, 0.05],
];
const SKIES: readonly Sky[] = ['clear', 'cloudy', 'rain', 'fog'];

function rand(seed: number, a: number): number {
  let h = (seed ^ Math.imul(a + 1, 0x9e3779b1)) >>> 0;
  h = Math.imul(h ^ (h >>> 16), 0x7feb352d);
  h = Math.imul(h ^ (h >>> 15), 0x846ca68b);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

/// Weather for the `n`th stretch of land of a run (0 is the start, which keeps the weather the player chose).
export function skyFor(seed: number, n: number, biome: number, start: Sky): Sky {
  if (n === 0) return start;
  const odds = ODDS[biome] ?? ODDS[0];
  let r = rand(seed, n);
  for (let i = 0; i < 4; i++) {
    if (r < odds[i]) return SKIES[i];
    r -= odds[i];
  }
  return 'clear';
}

/// The sun's height above the horizon at `hour`, degrees: the same curve as `sun_elevation` in
/// crates/render/src/atmosphere.rs (rising at 6, highest at 13, setting at 20).
export function sunElevation(hour: number): number {
  const h = ((hour % 24) + 24) % 24;
  const day = (h - 6) / 14;
  if (day >= 0 && day <= 1) return 62 * Math.sin(day * Math.PI);
  const night = (((h - 20) % 24) + 24) % 24 / 10;
  return -30 * Math.sin(night * Math.PI);
}

function smoothstep(a: number, b: number, x: number): number {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
}

/// How fast the clock runs at `hour`, relative to [`HOURS_PER_KM`]: a little slower while the sun is low (golden
/// hour, sunset, dusk and dawn), three times as fast in the dead of night.
export function clockPace(hour: number): number {
  const e = sunElevation(hour);
  const linger = 1 - smoothstep(8, 16, Math.abs(e - 2));
  const deep = smoothstep(-10, -20, e);
  return (1 - 0.35 * linger) * (1 + 2 * deep);
}

/// The clock after driving `km` more kilometres from `hour` (0 to 24).
export function advanceClock(hour: number, km: number): number {
  let h = hour;
  let left = Math.max(0, km);
  while (left > 0) {
    const step = Math.min(left, 0.05);
    h += step * HOURS_PER_KM * clockPace(h);
    left -= step;
  }
  return ((h % 24) + 24) % 24;
}

/// How much of the old weather still shows `ms` after the sky started to change (1 all, 0 none): a new sky
/// takes about 20 s to roll in, as long as the road takes to soak or dry.
export function weatherFade(ms: number): number {
  return 1 - smoothstep(0, 20000, ms);
}

/// Moves wetness towards its target at a pace a road really dries or soaks (about 20 s for a full change).
export function stepWetness(wet: number, target: number, dt: number): number {
  const rate = dt / 20;
  return target > wet ? Math.min(target, wet + rate) : Math.max(target, wet - rate);
}
