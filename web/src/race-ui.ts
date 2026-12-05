// Races against computer drivers, on the page's side: the setup choices, the assists, what the field learnt about
// each track (kept so practice runs once), and reading the race numbers the physics worker sends for the HUD.
// The race itself runs in the worker (crates/web-sim/src/race.rs).

export type Format = 'time_trial' | 'sprint' | 'elimination' | 'drift' | 'endurance';
export type Grid = 'back' | 'random' | 'pole';

export interface RaceSetup {
  format: Format;
  opponents: number;
  /** 0 (easy) to 1 (hard). */
  difficulty: number;
  laps: number;
  grid: Grid;
}

export const DEFAULT_SETUP: RaceSetup = { format: 'sprint', opponents: 7, difficulty: 0.5, laps: 3, grid: 'back' };

export const FORMATS: Record<Format, { name: string; line: string }> = {
  time_trial: { name: 'TIME TRIAL', line: 'Just you, the clock and your ghost. Three laps; your best lap counts.' },
  sprint: { name: 'SPRINT', line: 'A standing start against the field. First across the line after the last lap wins.' },
  elimination: { name: 'ELIMINATION', line: 'The last car is out each time the leader starts a lap. Be the one left.' },
  drift: { name: 'DRIFT', line: 'Score for angle and speed while sliding. Chains multiply; a spin or a wall loses the chain.' },
  endurance: { name: 'ENDURANCE', line: 'Limited fuel and fast tyre wear. Stop in the box just past the line for fuel, tyres and repairs.' },
};

/** Driver aids over the mode's own (the same fields as crates/web-sim/src/race.rs `Assists`). */
export interface Assists {
  abs: boolean;
  traction_control: boolean;
  stability_control: boolean;
  auto_shift: boolean;
  steering_aid: boolean;
}

const ALL_ON: Assists = { abs: true, traction_control: true, stability_control: true, auto_shift: true, steering_aid: true };
const ALL_OFF: Assists = { abs: false, traction_control: false, stability_control: false, auto_shift: false, steering_aid: false };

/** What each mode gives you before you change anything (crates/sim/src/mode.rs). */
export function modeAssists(mode: string): Assists {
  return { ...(mode === 'fun' ? ALL_ON : ALL_OFF) };
}

export function sameAssists(a: Assists, b: Assists): boolean {
  return (Object.keys(a) as (keyof Assists)[]).every((k) => a[k] === b[k]);
}

export function difficultyName(d: number): string {
  return d < 0.2 ? 'ROOKIE' : d < 0.45 ? 'AMATEUR' : d < 0.7 ? 'PRO' : d < 0.9 ? 'EXPERT' : 'ALIEN';
}

/** The field's size and the laps a setup really runs (elimination races until one car is left). */
export function plannedLaps(s: RaceSetup): number {
  return s.format === 'elimination' ? Math.max(1, s.opponents) : s.laps;
}

export function hasField(f: Format): boolean {
  return f !== 'time_trial' && f !== 'drift';
}

/** The RaceConfig JSON the worker takes. */
export function raceConfig(s: RaceSetup, seed: number, learned: string | null): string {
  const field = hasField(s.format) ? s.opponents : 0;
  const slot = s.grid === 'pole' ? 0 : s.grid === 'random' ? seed % (field + 1) : null;
  const cfg: Record<string, unknown> = {
    format: s.format,
    laps: s.format === 'drift' ? Math.min(s.laps, 5) : s.laps,
    opponents: field,
    difficulty: s.difficulty,
    grid_slot: slot,
    seed,
  };
  if (learned) {
    try { cfg.learned = JSON.parse(learned); } catch { /* relearn */ }
  }
  return JSON.stringify(cfg);
}

/**
 * What the field learnt about a track (where it must go slower than the ideal line says, and its fuel use), per car
 * build, track and mode. A few KB each; the oldest go first past `MAX`.
 */
export class LearnedCache {
  private static readonly KEY = 'apex.learned';
  private static readonly MAX = 24;

  get(key: string): string | null {
    const all = this.load();
    const hit = all.find((e) => e.key === key);
    return hit ? hit.json : null;
  }

  put(key: string, json: string) {
    if (!json) return;
    const all = this.load().filter((e) => e.key !== key);
    all.unshift({ key, json });
    try {
      localStorage.setItem(LearnedCache.KEY, JSON.stringify(all.slice(0, LearnedCache.MAX)));
    } catch {
      /* full or private: the field just practises again next time */
    }
  }

  private load(): { key: string; json: string }[] {
    try {
      const v = JSON.parse(localStorage.getItem(LearnedCache.KEY) ?? '[]');
      return Array.isArray(v) ? v : [];
    } catch {
      return [];
    }
  }
}

/** Where each number sits in the race state (see `Race::state` in crates/web-sim/src/race.rs). */
export const R = {
  phase: 0, countdown: 1, position: 2, inRace: 3, ahead: 4, behind: 5, time: 6,
  driftScore: 7, chain: 8, multiplier: 9, angle: 10,
  fuel: 11, fuelLap: 12, service: 13, laps: 14, format: 15, driftLost: 16, stops: 17, box: 18, boxSide: 19,
  tyres: 20, damage: 32, heat: 36, cars: 39, first: 40, stride: 12,
} as const;

export const PHASE = { countdown: 1, green: 2, finished: 3 } as const;

/**
 * The other cars for the renderer, 10 numbers each (position, rotation, paint), the paint dulled and darkened by
 * damage so a battered car looks it.
 */
export function othersFrom(race: Float32Array): Float32Array {
  const k = race[R.cars] | 0;
  const out = new Float32Array(k * 10);
  for (let j = 0; j < k; j++) {
    const o = R.first + j * R.stride;
    out.set(race.subarray(o, o + 7), j * 10);
    const dmg = Math.min(1, race[o + 10]);
    const dull = 1 - 0.55 * dmg;
    const grey = (race[o + 7] + race[o + 8] + race[o + 9]) / 3;
    for (let c = 0; c < 3; c++) out[j * 10 + 7 + c] = (race[o + 7 + c] * (1 - 0.4 * dmg) + grey * 0.4 * dmg) * dull;
  }
  return out;
}

export interface Standing {
  name: string;
  player: boolean;
  position: number;
  laps: number;
  best: number | null;
  finish: number | null;
  projected: number | null;
  out: number | null;
  stops: number;
}

export interface Standings {
  format: Format;
  laps: number;
  finished: boolean;
  message: string | null;
  drift: { score: number; best_chain: number };
  cars: Standing[];
}

/** A tyre's state for the HUD: too cold, in its window, too hot, or worn. */
export function tyreClass(tempC: number, wear: number, heat: boolean): string {
  if (wear > 0.6) return 'worn';
  if (!heat) return 'ok';
  return tempC < 60 ? 'cold' : tempC > 110 ? 'hot' : 'ok';
}

export function ordinal(n: number): string {
  const s = ['TH', 'ST', 'ND', 'RD'];
  const v = n % 100;
  return `${n}${s[(v - 20) % 10] || s[v] || s[0]}`;
}
