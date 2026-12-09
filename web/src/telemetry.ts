// Lap telemetry: speed, throttle, brake and gear against distance round the lap, recorded as you drive, and
// drawn as small SVG charts comparing your last lap with your best.

export interface Sample {
  /// Distance into the lap, m.
  d: number;
  /// km/h.
  v: number;
  thr: number;
  brk: number;
  gear: number;
}

export interface Trace {
  lap: number;
  time: number;
  samples: Sample[];
}

/// Keep a sample every this many metres.
const STEP_M = 4;

export class LapTraces {
  private cur: Sample[] = [];
  private dist = 0;
  private lastT = -1;
  private lastRec = -Infinity;
  last: Trace | null = null;
  best: Trace | null = null;

  /// Forget the lap under way (a reset, a new session). Keeps the last and best laps.
  restart() {
    this.cur = [];
    this.dist = 0;
    this.lastT = -1;
    this.lastRec = -Infinity;
  }

  /// Forget everything (a new car or track).
  clear() {
    this.restart();
    this.last = this.best = null;
  }

  /// One physics state: the simulation clock (s), speed (km/h), pedals (0 to 1) and gear.
  push(simT: number, kmh: number, thr: number, brk: number, gear: number) {
    if (this.lastT >= 0 && simT > this.lastT && simT - this.lastT < 1) this.dist += (Math.abs(kmh) / 3.6) * (simT - this.lastT);
    this.lastT = simT;
    if (this.dist - this.lastRec >= STEP_M) {
      this.lastRec = this.dist;
      this.cur.push({ d: this.dist, v: Math.abs(kmh), thr, brk, gear });
    }
  }

  /// The lap just ended in `time` s. Counts towards the best only if `valid` (no cutting).
  endLap(lap: number, time: number, valid: boolean) {
    if (this.cur.length > 10 && time > 0) {
      const t: Trace = { lap, time, samples: this.cur };
      this.last = t;
      if (valid && (!this.best || time < this.best.time)) this.best = t;
    }
    this.restart();
  }
}

/// Where the last lap gained or lost time on the best, as time lost (s, positive slower) over distance.
export function deltaTrace(last: Trace, best: Trace): { d: number; dt: number }[] {
  const time = (s: Sample[]) => {
    const out = [0];
    for (let i = 1; i < s.length; i++) {
      const v = Math.max(1, (s[i].v + s[i - 1].v) / 2) / 3.6;
      out.push(out[i - 1] + (s[i].d - s[i - 1].d) / v);
    }
    return out;
  };
  const tl = time(last.samples);
  const tb = time(best.samples);
  const out: { d: number; dt: number }[] = [];
  let j = 0;
  for (let i = 0; i < last.samples.length; i++) {
    const d = last.samples[i].d;
    while (j < best.samples.length - 2 && best.samples[j + 1].d < d) j++;
    const a = best.samples[j];
    const b = best.samples[Math.min(j + 1, best.samples.length - 1)];
    const f = b.d > a.d ? Math.min(1, Math.max(0, (d - a.d) / (b.d - a.d))) : 0;
    const t = tb[j] + (tb[Math.min(j + 1, tb.length - 1)] - tb[j]) * f;
    out.push({ d, dt: tl[i] - t });
  }
  return out;
}

export interface Line {
  points: { x: number; y: number }[];
  color: string;
  label: string;
  dash?: boolean;
}

function escapeXml(s: string): string {
  return String(s).replace(/[&<>"']/g, (c) => (
    c === '&' ? '&amp;' : c === '<' ? '&lt;' : c === '>' ? '&gt;' : c === '"' ? '&quot;' : '&#39;'
  ));
}

/// An SVG line chart: x from 0 to `xMax`, y from `yMin` to `yMax`, with a zero line when the range spans 0.
export function chartSvg(lines: Line[], opt: { w: number; h: number; xMax: number; yMin: number; yMax: number; unit: string }): string {
  const { w, h, xMax, yMin, yMax } = opt;
  const sx = (x: number) => (x / Math.max(1, xMax)) * w;
  const sy = (y: number) => h - ((y - yMin) / Math.max(1e-6, yMax - yMin)) * h;
  const paths = lines.map((l) => {
    const pts = l.points.map((p) => `${sx(p.x).toFixed(1)},${sy(p.y).toFixed(1)}`).join(' ');
    const dash = l.dash ? ' stroke-dasharray="6 4"' : '';
    return `<polyline fill="none" stroke="${escapeXml(l.color)}" stroke-width="2"${dash} points="${pts}"><title>${escapeXml(l.label)}</title></polyline>`;
  });
  const zero = yMin < 0 && yMax > 0 ? `<line x1="0" x2="${w}" y1="${sy(0)}" y2="${sy(0)}" stroke="#3a4150" stroke-dasharray="4 4"/>` : '';
  const grid = [0.25, 0.5, 0.75].map((f) => `<line x1="${f * w}" x2="${f * w}" y1="0" y2="${h}" stroke="#262b36"/>`).join('');
  return `<svg viewBox="0 0 ${w} ${h}" width="100%" height="${h}" preserveAspectRatio="none" role="img" aria-label="${escapeXml(opt.unit)}">${grid}${zero}${paths.join('')}</svg>`;
}
