// Great roads (apex_spec::endless::GreatRoad): the island's best stretches, named, with lit start and finish gates.
// The HUD line counts down to the start, times the run, and scores how well the car flowed through it; the result
// and the best for that road stay in the line for a while after the finish. No pop-ups.

/// The great road a getter reported: where it starts and ends along the current road, and who it is.
export interface GreatRoad {
  s0: number;
  s1: number;
  key: string;
  name: string;
}

/// One saved best: the road's key, its best time (s) and best flow score.
export type Best = [string, number, number];

/// Read `Game.endless_great_road`'s numbers and name.
export function readGreatRoad(v: ArrayLike<number>, name: string): GreatRoad | null {
  if (v.length < 4 || !name) return null;
  return { s0: v[0], s1: v[1], key: `${v[2]}:${v[3]}`, name: `THE ${name.toUpperCase()}` };
}

/// A run must start within this many metres of the gate to be timed.
export const START_SLACK_M = 120;
/// How long the result stays in the line, ms.
export const RESULT_MS = 12000;

export function clock(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = sec - m * 60;
  return `${m}:${s < 10 ? '0' : ''}${s.toFixed(1)}`;
}

function km(m: number): string {
  return (m / 1000).toFixed(1);
}

/// What a finished run scored: the average flow level over the run (0-1) as 0-1000, plus 50 a near miss.
export function flowScore(levelSum: number, time: number, near: number): number {
  return Math.round((time > 0 ? levelSum / time : 0) * 1000) + near * 50;
}

/// Follows the car along the great roads and says what the HUD line should show.
export class GreatRuns {
  private run: { key: string; t: number; level: number; near: number; timed: boolean } | null = null;
  private result: { text: string; until: number } | null = null;
  bests: Best[];
  /// The best list after a run finished, until taken.
  finished: Best[] | null = null;
  constructor(bests: Best[] = []) {
    this.bests = bests;
  }

  /// The car is `s` m along its road at `now` (ms), `dt` s since the last call, with flow level `level` (0-1) and
  /// `near` new near misses; `road` is the great road it is on or nearing. Returns the line to show, or null, and
  /// sets `finished` to the new best list when a run ends.
  update(now: number, dt: number, s: number, road: GreatRoad | null, level: number, near: number): string | null {
    const run = this.run;
    if (run && (!road || road.key !== run.key || s < road.s0 - 30)) this.run = null;
    if (this.run && road) {
      this.run.level += level * dt;
      this.run.near += near;
      if (s >= road.s1) {
        const r = this.run;
        this.run = null;
        if (r.timed) {
          const time = (now - r.t) / 1000;
          const score = flowScore(r.level, time, r.near);
          const old = this.bests.find((b) => b[0] === r.key);
          const best: Best = old ? [r.key, Math.min(old[1], time), Math.max(old[2], score)] : [r.key, time, score];
          this.bests = this.bests.filter((b) => b[0] !== r.key).concat([best]);
          const tag = !old ? 'FIRST RUN' : time <= old[1] ? 'NEW BEST' : `BEST ${clock(old[1])}`;
          this.result = { text: `${road.name} · ${clock(time)} · FLOW ${score} · ${tag}`, until: now + RESULT_MS };
          this.finished = this.bests;
        } else {
          this.result = { text: `${road.name} · DONE · START AT THE GATE TO BE TIMED`, until: now + RESULT_MS / 2 };
        }
      } else {
        const t = this.run.timed ? ` · ${clock((now - this.run.t) / 1000)}` : '';
        return `${road.name} · ${km(s - road.s0)} / ${km(road.s1 - road.s0)} KM${t}`;
      }
    }
    if (this.result && now < this.result.until) return this.result.text;
    this.result = null;
    if (!road) return null;
    if (s < road.s0) {
      const d = road.s0 - s;
      const best = this.bests.find((b) => b[0] === road.key);
      const tag = best ? ` · BEST ${clock(best[1])}` : '';
      return `GREAT ROAD AHEAD · ${road.name} · ${Math.round(d / 50) * 50} M${tag}`;
    }
    if (s < road.s1) {
      this.run = { key: road.key, t: now, level: 0, near: 0, timed: s - road.s0 <= START_SLACK_M };
      return `${road.name} · ${km(s - road.s0)} / ${km(road.s1 - road.s0)} KM`;
    }
    return null;
  }

  /// The best list after a run finished, once; null otherwise.
  takeFinished(): Best[] | null {
    const f = this.finished;
    this.finished = null;
    return f;
  }
}
