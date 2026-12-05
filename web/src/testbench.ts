// Free roam's test bench: the same tests the garage's robot driver runs, timed live while you drive. Each run
// starts and stops by itself: launch from a standstill for 0-100, 0-200 and the quarter mile; brake from 100 km/h
// or more to a stop for the braking distance; hold a corner for the cornering grip.

export interface BenchResult { id: string; label: string; value: number; unit: string; digits: number; better: -1 | 1 }

export const QUARTER_MILE_M = 402.336;

interface Launch { t0: number; d0: number; t100: number | null; t200: number | null; quarter: number | null; trap: number | null }
interface Stop { d0: number; from: number }

export class TestBench {
  private launch: Launch | null = null;
  private stop: Stop | null = null;
  private stillSince = -1;
  /// The last moment the car was standing still (a launch is timed from there).
  private stillAt = { t: 0, d: 0 };
  private lastV = 0;
  /// Lateral g held over the last second, to tell a held corner from a flick.
  private latWindow: { t: number; g: number }[] = [];
  /// Best result of each test this session.
  best = new Map<string, BenchResult>();
  /// The most recent result, for the HUD's flash.
  last: BenchResult | null = null;
  top = 0;

  /// One moment: time (s), distance driven (m, any start), speed (km/h), pedals 0 to 1, lateral acceleration (g).
  update(t: number, dist: number, kmh: number, throttle: number, brake: number, latG: number) {
    const v = Math.abs(kmh);
    this.top = Math.max(this.top, v);
    // Standing still for a moment arms a launch.
    if (v < 1) {
      if (this.stillSince < 0) this.stillSince = t;
      this.stillAt = { t, d: dist };
      if (t - this.stillSince > 0.3) this.launch = null;
    } else {
      if (this.stillSince >= 0 && t - this.stillSince > 0.3 && !this.launch) {
        this.launch = { t0: this.stillAt.t, d0: this.stillAt.d, t100: null, t200: null, quarter: null, trap: null };
      }
      this.stillSince = -1;
    }
    const L = this.launch;
    if (L) {
      // Lifting or braking ends a launch (whatever it reached counts).
      if (brake > 0.2) this.launch = null;
      else {
        if (L.t100 === null && v >= 100) { L.t100 = t - L.t0; this.put('0-100', '0-100 KM/H', L.t100, 'S', 2, -1); }
        if (L.t200 === null && v >= 200) { L.t200 = t - L.t0; this.put('0-200', '0-200 KM/H', L.t200, 'S', 2, -1); }
        if (L.quarter === null && dist - L.d0 >= QUARTER_MILE_M) {
          L.quarter = t - L.t0;
          L.trap = v;
          this.put('quarter', 'QUARTER MILE', L.quarter, 'S', 2, -1);
          this.put('trap', 'TRAP SPEED', v, 'KM/H', 0, 1);
        }
      }
    }
    // Braking from 100 or more: timed from where the speed drops through 100 with the brake on.
    if (!this.stop && brake > 0.5 && this.lastV >= 100 && v < 100 && v > 90) this.stop = { d0: dist, from: 100 };
    if (this.stop) {
      // The gearbox may hold a little throttle near a standstill (anti-stall) under the brake, and with
      // automatic gears holding the brake at a crawl selects reverse so the pedal turns into throttle: count
      // that as the stop (the last few centimetres don't matter). Lifting off the brake, or more throttle
      // than brake earlier, abandons it.
      const done = v < 1 || (v < 4 && throttle > 0.1 && brake < 0.05);
      if (!done && (brake < 0.05 || (throttle > 0.1 && throttle >= brake))) this.stop = null;
      else if (done) {
        this.put('100-0', '100-0 KM/H', dist - this.stop.d0, 'M', 1, -1);
        this.stop = null;
      }
    }
    this.lastV = v;
    // Cornering: the smallest lateral g held through the last second, above 0.3 g at 40 km/h or more.
    this.latWindow.push({ t, g: v > 40 ? Math.abs(latG) : 0 });
    while (this.latWindow.length && this.latWindow[0].t < t - 1) this.latWindow.shift();
    if (this.latWindow.length > 5 && t - this.latWindow[0].t > 0.9) {
      const held = Math.min(...this.latWindow.map((w) => w.g));
      const prev = this.best.get('lateral')?.value ?? 0;
      if (held > 0.3 && held > prev + 0.005) this.put('lateral', 'CORNERING (HELD 1 S)', held, 'G', 2, 1, false);
    }
  }

  private put(id: string, label: string, value: number, unit: string, digits: number, better: -1 | 1, flash = true) {
    const r: BenchResult = { id, label, value, unit, digits, better };
    if (flash) this.last = r;
    const b = this.best.get(id);
    if (!b || (better < 0 ? value < b.value : value > b.value)) this.best.set(id, r);
  }

  reset() {
    this.launch = this.stop = null;
    this.stillSince = -1;
    this.lastV = 0;
    this.latWindow = [];
    this.best.clear();
    this.last = null;
    this.top = 0;
  }

  /// What the bench is timing right now, for the HUD.
  get status(): string {
    if (this.launch) return 'TIMING A LAUNCH';
    if (this.stop) return 'TIMING A STOP';
    if (this.stillSince >= 0) return 'READY: LAUNCH WHEN YOU LIKE';
    return 'STOP TO TIME A LAUNCH · BRAKE FROM 100 TO TIME A STOP';
  }
}

export const fmtBench = (r: BenchResult) => `${r.value.toFixed(r.digits)} ${r.unit}`;
