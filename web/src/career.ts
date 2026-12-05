// Career: tiers of races, each for cars up to a performance class (classes.ts). Every event pays up to three stars
// for where you finish; stars open the next tier. Progress is kept per event as the most stars won, so it merges
// cleanly between devices (sync.ts) and replaying an event can only ever add stars.

import type { Format, RaceSetup } from './race-ui.ts';
import { CLASSES } from './classes.ts';

export interface CareerEvent {
  id: string;
  name: string;
  /// A built-in track's id (crates/web-sim stock tracks).
  track: string;
  format: Format;
  laps: number;
  opponents: number;
  /// 0 (easy) to 1 (hard), as the race setup's.
  difficulty: number;
}

export interface Tier {
  id: string;
  name: string;
  /// The fastest class allowed.
  maxClass: string;
  /// Stars needed, from all tiers before, to enter.
  needStars: number;
  events: CareerEvent[];
}

const ev = (id: string, name: string, track: string, format: Format, laps: number, opponents: number, difficulty: number): CareerEvent =>
  ({ id, name, track, format, laps, opponents, difficulty });

export const TIERS: Tier[] = [
  {
    id: 'rookie', name: 'ROOKIE CUP', maxClass: 'C', needStars: 0, events: [
      ev('r1', 'FIRST START', 'test-loop', 'sprint', 2, 5, 0.25),
      ev('r2', 'HILL CLIMBERS', 'hill-loop', 'sprint', 2, 5, 0.3),
      ev('r3', 'LAST ONE STANDING', 'test-loop', 'elimination', 5, 5, 0.3),
    ],
  },
  {
    id: 'club', name: 'CLUB SERIES', maxClass: 'B', needStars: 5, events: [
      ev('c1', 'CLUB SPRINT', 'test-loop', 'sprint', 3, 7, 0.45),
      ev('c2', 'FLAT OUT', 'proving-ground', 'sprint', 2, 7, 0.45),
      ev('c3', 'HILL ELIMINATOR', 'hill-loop', 'elimination', 6, 6, 0.5),
      ev('c4', 'CLUB ENDURO', 'test-loop', 'endurance', 8, 5, 0.45),
    ],
  },
  {
    id: 'national', name: 'NATIONAL CHAMPIONSHIP', maxClass: 'A', needStars: 13, events: [
      ev('n1', 'NATIONAL OPENER', 'hill-loop', 'sprint', 3, 7, 0.6),
      ev('n2', 'TOP SPEED', 'proving-ground', 'sprint', 3, 7, 0.65),
      ev('n3', 'KNOCKOUT', 'test-loop', 'elimination', 7, 7, 0.65),
      ev('n4', 'NATIONAL ENDURANCE', 'hill-loop', 'endurance', 10, 7, 0.6),
    ],
  },
  {
    id: 'pro', name: 'PRO TOUR', maxClass: 'S2', needStars: 24, events: [
      ev('p1', 'PRO SPRINT', 'test-loop', 'sprint', 4, 7, 0.8),
      ev('p2', 'PRO HILLS', 'hill-loop', 'sprint', 4, 7, 0.8),
      ev('p3', 'PRO KNOCKOUT', 'proving-ground', 'elimination', 7, 7, 0.85),
      ev('p4', 'TWELVE LAPS', 'test-loop', 'endurance', 12, 7, 0.8),
    ],
  },
  {
    id: 'masters', name: 'MASTERS', maxClass: 'X', needStars: 36, events: [
      ev('m1', 'MASTERS SPRINT', 'proving-ground', 'sprint', 4, 7, 0.95),
      ev('m2', 'MASTERS HILLS', 'hill-loop', 'elimination', 7, 7, 0.95),
      ev('m3', 'THE LONG ONE', 'hill-loop', 'endurance', 15, 7, 1),
    ],
  },
];

export const ALL_EVENTS = TIERS.flatMap((t) => t.events);
export const MAX_STARS = ALL_EVENTS.length * 3;

/// Stars won per event id.
export interface Progress { stars: Record<string, number> }

export const emptyProgress = (): Progress => ({ stars: {} });

/// A stored progress, cleaned: unknown events dropped, stars kept to whole numbers 0 to 3.
export function cleanProgress(v: unknown): Progress {
  const out = emptyProgress();
  const stars = (v as { stars?: unknown } | null)?.stars;
  if (!stars || typeof stars !== 'object') return out;
  for (const e of ALL_EVENTS) {
    const n = Number((stars as Record<string, unknown>)[e.id]);
    if (Number.isFinite(n) && n > 0) out.stars[e.id] = Math.min(3, Math.floor(n));
  }
  return out;
}

/// Stars for a finish: a win 3, a podium 2, any finish 1. Eliminated or not finishing earns none.
export function starsFor(position: number | null, finished: boolean): number {
  if (!finished || position === null || position < 1) return 0;
  return position === 1 ? 3 : position <= 3 ? 2 : 1;
}

export const totalStars = (p: Progress) => Object.values(p.stars).reduce((a, b) => a + b, 0);

export function tierStars(p: Progress, tier: Tier): number {
  return tier.events.reduce((a, e) => a + (p.stars[e.id] ?? 0), 0);
}

/// Stars counted towards entering `tier`: those won in the tiers before it.
export function starsBefore(p: Progress, tier: Tier): number {
  let n = 0;
  for (const t of TIERS) {
    if (t === tier) break;
    n += tierStars(p, t);
  }
  return n;
}

export const tierOpen = (p: Progress, tier: Tier) => starsBefore(p, tier) >= tier.needStars;

/// Keep the better result. Answers whether it was an improvement.
export function record(p: Progress, eventId: string, stars: number): boolean {
  if (!ALL_EVENTS.some((e) => e.id === eventId)) return false;
  const s = Math.max(0, Math.min(3, Math.floor(stars)));
  if (s <= (p.stars[eventId] ?? 0)) return false;
  p.stars[eventId] = s;
  return true;
}

/// Two devices' progress put together: the most stars of each event.
export function mergeProgress(a: Progress, b: Progress): Progress {
  const out = cleanProgress(a);
  for (const [id, n] of Object.entries(cleanProgress(b).stars)) out.stars[id] = Math.max(out.stars[id] ?? 0, n);
  return out;
}

/// Whether a car of class `cls` may enter `tier`.
export function classAllowed(cls: string, tier: Tier): boolean {
  const i = CLASSES.findIndex((c) => c.id === cls);
  const cap = CLASSES.findIndex((c) => c.id === tier.maxClass);
  return i >= 0 && i <= cap;
}

export const tierOf = (eventId: string) => TIERS.find((t) => t.events.some((e) => e.id === eventId)) ?? null;
export const eventById = (eventId: string) => ALL_EVENTS.find((e) => e.id === eventId) ?? null;

/// The race setup an event runs with.
export function eventSetup(e: CareerEvent): RaceSetup {
  return { format: e.format, opponents: e.opponents, difficulty: e.difficulty, laps: e.laps, grid: 'back' };
}

export const starText = (n: number) => '★'.repeat(n) + '☆'.repeat(3 - n);
