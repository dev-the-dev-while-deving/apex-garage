// Endless mode's journey: one night, dusk to dawn. Each new stretch of land brings a sky that suits it
// (cloud on the passes, clear skies over the desert and canyons). Rain and mist are no longer picked here: they
// are places in the world (Endless::weather_at) that drift with the wind, and the page eases into them. The
// clock runs with driving time through five chapters, from golden hour at 19:00 to sunrise at 06:30, about 25
// minutes in all, with midnight the longest.
// Pure functions, so the page and the tests agree.

export type Sky = 'clear' | 'cloudy' | 'rain' | 'fog';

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
  // Sand sea, salt flats: dry and clear. Lava fields: smoke and haze. Tundra: snow cloud and fog.
  [0.85, 0.1, 0, 0.05],
  [0.9, 0.1, 0, 0],
  [0.4, 0.3, 0.05, 0.25],
  [0.4, 0.35, 0.05, 0.2],
  // Wetlands: mist over the water. Wine hills: mostly clear.
  [0.35, 0.2, 0.15, 0.3],
  [0.7, 0.2, 0.1, 0],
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

/// One chapter of the night: its name, the hours after 19:00 it starts at, how many hours it covers and how
/// many minutes of driving it lasts. Midnight, the Night Run look at its best, gets the longest share.
export interface Chapter { readonly name: string; readonly from: number; readonly hours: number; readonly minutes: number }

export const CHAPTERS: readonly Chapter[] = [
  { name: 'DUSK', from: 0, hours: 1.5, minutes: 4 },
  { name: 'EVENING', from: 1.5, hours: 2.5, minutes: 4 },
  { name: 'MIDNIGHT', from: 4, hours: 4.5, minutes: 9 },
  { name: 'SMALL HOURS', from: 8.5, hours: 1.5, minutes: 4 },
  { name: 'DAWN', from: 10, hours: 1.5, minutes: 4 },
];

/// The night starts at 19:00 (golden hour) and ends at 06:30, just after sunrise.
export const NIGHT_START = 19;
export const NIGHT_HOURS = 11.5;
/// Minutes of driving from dusk to dawn.
export const NIGHT_MINUTES = CHAPTERS.reduce((m, c) => m + c.minutes, 0);

/// Hours since 19:00 at clock time `hour` (0 to 24), 0 to 24.
export function nightHours(hour: number): number {
  return (((hour - NIGHT_START) % 24) + 24) % 24;
}

function chapterOf(n: number): Chapter {
  let c = CHAPTERS[0];
  for (const ch of CHAPTERS) if (n >= ch.from) c = ch;
  return c;
}

/// The chapter of the night at clock time `hour`.
export function chapterAt(hour: number): Chapter {
  const n = nightHours(hour);
  return chapterOf(n >= 12 ? 0 : Math.min(n, NIGHT_HOURS));
}

/// Whether the night is over (06:30 reached).
export function nightDone(hour: number): boolean {
  return nightHours(hour) >= NIGHT_HOURS - 1e-6 && nightHours(hour) < 12;
}

/// The clock after `seconds` more of driving from `hour`. It runs on driving time, not distance, so a night lasts
/// about [`NIGHT_MINUTES`] whatever the pace, each chapter at its own rate, and it stops at 06:30.
export function advanceNight(hour: number, seconds: number): number {
  let n = nightHours(hour);
  if (n >= 12) n = 0;
  let left = Math.max(0, seconds);
  while (left > 1e-9 && n < NIGHT_HOURS) {
    const c = chapterOf(n);
    const rate = c.hours / (c.minutes * 60);
    const toEnd = (c.from + c.hours - n) / rate;
    const step = Math.min(left, Math.max(toEnd, 1e-6));
    n = Math.min(NIGHT_HOURS, n + step * rate);
    left -= step;
  }
  return (NIGHT_START + n) % 24;
}

/// A clock time as "HH:MM".
export function clockText(hour: number): string {
  const m = Math.floor((((hour % 24) + 24) % 24) * 60);
  return `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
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
