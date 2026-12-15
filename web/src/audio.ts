// Engine sound. A physical model of the engine's breathing (crates/web-sim/src/bake.rs) is baked once per engine
// and exhaust, in the sound worker, into short seamless loops over a grid of engine speeds and throttle positions.
// While driving, an AudioWorklet just crossfades the four nearest loops. Every loop holds the same number of
// engine cycles and they are all read at the same point in the cycle, so they stay in step and the crossfade is
// clean, and playing them faster or slower follows the engine speed exactly.

import type { TyreVoice } from './drive-feel.ts';

export interface SoundProfile {
  layout: string;
  cylinders: number;
  cycle_deg: number;
  pulses: { angle: number; bank: number; cylinder: number }[];
  idle_rpm: number;
  redline_rpm: number;
  cylinder_litres: number;
  sharpness: number;
  roughness: number;
  header: string;
  loudness: number;
  muffling: number;
  resonance_hz: number;
  crackle: number;
  turbo?: number;
  spool_s?: number;
}

// The worklet runs on the audio thread. Kept as a string and loaded from a Blob, so it needs no extra build step.
export const WORKLET = String.raw`
const TAU = Math.PI * 2;

class Biquad {
  constructor() { this.b0 = 0; this.b1 = 0; this.b2 = 0; this.a1 = 0; this.a2 = 0; this.z1 = 0; this.z2 = 0; this.lf = -1; this.lq = -1; }
  bandpass(f, q, sr) {
    if (this.lf === f && this.lq === q) return;
    this.lf = f; this.lq = q;
    const w = TAU * Math.min(f, sr * 0.45) / sr, a = Math.sin(w) / (2 * q), c = Math.cos(w), n = 1 + a;
    this.b0 = a / n; this.b1 = 0; this.b2 = -a / n; this.a1 = -2 * c / n; this.a2 = (1 - a) / n;
  }
  run(x) {
    const y = this.b0 * x + this.z1;
    this.z1 = this.b1 * x - this.a1 * y + this.z2;
    this.z2 = this.b2 * x - this.a2 * y;
    return y;
  }
}

// Where a value sits on a grid: writes [index below, fraction towards next] into out, clamped to the ends.
function place(grid, v, log, out) {
  const n = grid.length;
  if (v <= grid[0]) { out[0] = 0; out[1] = 0; return; }
  if (v >= grid[n - 1]) { out[0] = n - 2; out[1] = 1; return; }
  let i = 0;
  while (grid[i + 1] < v) i++;
  out[0] = i;
  out[1] = log ? Math.log(v / grid[i]) / Math.log(grid[i + 1] / grid[i]) : (v - grid[i]) / (grid[i + 1] - grid[i]);
}

// Overall level, and the most the output may ever reach (about -10 dBFS): loud enough over the speakers of a
// laptop, safe in headphones. The limiter below holds everything under CEILING.
const MASTER = 0.36;
const CEILING = 0.32;
const LOOKAHEAD = 120; // samples (2.5 ms at 48 kHz)

// The low end: the baked loops carry little below 150 Hz, so the engine sounded thin. It is rebuilt from the
// engine's own sound, so it moves with it and never sounds like a synth: the slow rise and fall of each
// combustion pulse's strength (rectified and low-passed), plus a soft, uneven push at every crank turn, both rung
// through a low body resonance. LOW sets how much; it grows with throttle.
const LOW = 2.2, LOW_HZ = 150, LOW_RES_HZ = 85;

function clip(x) {
  const a = Math.abs(x), knee = CEILING * 0.85;
  return a < knee ? x : Math.sign(x) * (knee + (CEILING - knee) * Math.tanh((a - knee) / (CEILING - knee)));
}

class EngineProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.bank = null;
    this.profile = null;
    this.rpm = 0; this.throttle = 0; this.on = 0;
    this.targetRpm = 0; this.targetThrottle = 0; this.targetOn = 0; this.volume = 0.8;
    // Playback shuffles whole engine cycles: each loop holds several different cycles (combustion varies), and at
    // every cycle boundary the next one is picked at random, crossfading from the natural continuation, so the
    // sound never repeats exactly.
    this.phase = 0; // 0 to 1 through the current cycle
    this.cur = 0; this.prev = 0; this.fade = 0; this.fadeLen = 1;
    this.pop = 0; this.popTarget = 0; this.popTone = new Biquad();
    this.popTone.bandpass(900, 0.8, sampleRate);
    // A turbo kit: boost builds behind the throttle (as the physics models it), the turbine whistles with it, and
    // the blow-off valve hisses when the throttle snaps shut on boost.
    this.boost = 0; this.whistle = 0; this.bov = 0; this.bovA = 0; this.bovTone = new Biquad(); this.lastThrottle = 0;
    this.bovTone.bandpass(2800, 0.7, sampleRate);
    this.seed = 12345;
    // Wind and tyre roar from the car's speed: shaped noise that rises with the square of speed (wind) and with
    // speed (the road), so pace is heard as well as seen. Separate noise each side, for width.
    this.speed = 0; this.targetSpeed = 0;
    this.windL = new Biquad(); this.windR = new Biquad(); this.roadL = new Biquad(); this.roadR = new Biquad();
    // Gusts: a slow random wander in the wind's strength, and a thin whistle round the mirrors at high speed.
    this.gust = 1; this.gustTarget = 1; this.gustAt = 0; this.whistleL = new Biquad(); this.whistleR = new Biquad();
    // Tyres (see drive-feel.ts): a squeal per side whose note wavers like a real one, kerb rumble and dirt crunch.
    this.tyre = { squealL: 0, squealR: 0, pitch: 1100, rough: 0, kerb: 0, kerbHz: 20, dirt: 0 };
    this.sqL = 0; this.sqR = 0; this.sqPitch = 1100; this.rough = 0; this.kerb = 0; this.dirt = 0;
    this.sqAL = 0; this.sqAR = 0; this.kerbA = 0; this.dirtA = 0;
    this.sqToneL = new Biquad(); this.sqToneR = new Biquad(); this.sqHarmL = new Biquad(); this.sqHarmR = new Biquad();
    this.sqOsc = 0; this.sqWob = 0; this.sqWobRate = 7; this.kerbPhase = 0; this.kerbTone = new Biquad();
    this.kerbTone.bandpass(95, 1.2, sampleRate);
    this.dirtTone = new Biquad();
    // A gear change: the dog rings engaging (a low thud) and the lever's click.
    this.clunkPeak = 0; this.clunkAge = 1e9; this.clunkPhase = 0; this.clunkHz = 70;
    // The master limiter (see limit()): a short look-ahead delay so it turns down a peak before it is heard.
    this.lim = 1; this.limEnv = 0; this.dl = new Float32Array(256); this.dr = new Float32Array(256); this.dAt = 0;
    this.limRel = 1 - Math.exp(-1 / (0.25 * sampleRate));
    this.limAtt = 1 - Math.exp(-1 / (0.0008 * sampleRate));
    this.tyreUp = 1 - Math.exp(-1 / (0.12 * sampleRate));
    this.tyreDown = 1 - Math.exp(-1 / (0.3 * sampleRate));
    // The low end (see LOW).
    this.lowK = 1 - Math.exp(-TAU * LOW_HZ / sampleRate); this.dcK = 1 - Math.exp(-TAU * 25 / sampleRate);
    this.rect1 = 0; this.rect2 = 0; this.rectDc = 0; this.envE = 0;
    this.crankPh = 0; this.kick = 0; this.kick1 = 0; this.kick2 = 0;
    this.lowRes = new Biquad(); this.lowRes.bandpass(LOW_RES_HZ, 0.8, sampleRate);
    // Pre-allocated scratch buffers so process() performs zero per-quantum heap allocations.
    this.pRpm = [0, 0];
    this.pLoad = [0, 0];
    this.vCell = [null, null, null, null];
    this.vWeight = new Float64Array(4);
    this.port.onmessage = (e) => {
      const m = e.data;
      if (m.bank) this.bank = this.unpack(m.bank);
      if (m.profile) this.profile = m.profile;
      if (m.rpm !== undefined) this.targetRpm = m.rpm;
      if (m.throttle !== undefined) this.targetThrottle = m.throttle;
      if (m.on !== undefined) this.targetOn = m.on ? 1 : 0;
      if (m.volume !== undefined) this.volume = m.volume;
      if (m.speed !== undefined) this.targetSpeed = m.speed;
      if (m.tyre) this.tyre = m.tyre;
      if (m.shift) {
        // Upshifts are firmer than downshifts (the clutch is in, the drive is loaded).
        // Both start from silence and fade in over a few milliseconds: never an instant jump.
        this.clunkPeak = m.shift > 0 ? 1 : 0.7; this.clunkAge = 0; this.clunkPhase = 0; this.clunkHz = m.shift > 0 ? 62 : 78;
      }
    };
  }
  // See Bank::to_flat in bake.rs.
  unpack(f) {
    let k = 0;
    const cycles = f[k++], cycleDeg = f[k++], nr = f[k++], nl = f[k++];
    const rpms = Array.from(f.subarray(k, k + nr)); k += nr;
    const loads = Array.from(f.subarray(k, k + nl)); k += nl;
    const cells = [];
    for (let i = 0; i < nr * nl; i++) {
      const len = f[k++];
      cells.push({ len, l: f.subarray(k, k + len), r: f.subarray(k + len, k + 2 * len) });
      k += 2 * len;
    }
    return { cycles, cycleDeg, rpms, loads, cells, nl };
  }
  // The master limiter. The sound is delayed by LOOKAHEAD samples; the gain follows the loudest of what is about
  // to play, coming down within the look-ahead (so a peak is already turned down when it arrives) and recovering
  // over a quarter of a second, so turning down is smooth rather than pumping. A soft clip at the ceiling catches
  // anything left over. Nothing louder than CEILING ever leaves here.
  limit(left, right, s, xl, xr) {
    const dl = this.dl, dr = this.dr, size = dl.length;
    dl[this.dAt] = xl; dr[this.dAt] = xr;
    const read = (this.dAt - LOOKAHEAD + size) % size;
    this.dAt = (this.dAt + 1) % size;
    const peak = Math.max(Math.abs(xl), Math.abs(xr));
    const rel = this.limRel;
    this.limEnv = peak > this.limEnv ? peak : this.limEnv + (peak - this.limEnv) * rel;
    const want = this.limEnv > CEILING * 0.85 ? CEILING * 0.85 / this.limEnv : 1;
    this.lim += (want - this.lim) * (want < this.lim ? this.limAtt : rel);
    left[s] = clip(dl[read] * this.lim);
    right[s] = clip(dr[read] * this.lim);
  }
  rand() {
    this.seed = (this.seed * 1664525 + 1013904223) >>> 0;
    return this.seed / 4294967296;
  }
  process(_inputs, outputs) {
    const out = outputs[0];
    const left = out[0], right = out[1] || out[0];
    const n = left.length;
    const b = this.bank;
    if (!b) { left.fill(0); if (right !== left) right.fill(0); return true; }
    const sr = sampleRate;
    this.rpm += (this.targetRpm - this.rpm) * 0.35;
    // About 40 ms: a stab of throttle swells the sound rather than switching it.
    this.throttle += (this.targetThrottle - this.throttle) * 0.06;
    this.on += (this.targetOn - this.on) * 0.08;
    const rpm = Math.max(this.rpm, 0);
    // The four loops around this speed and throttle, and how much of each.
    place(b.rpms, rpm, true, this.pRpm);
    place(b.loads, this.throttle, false, this.pLoad);
    const i = this.pRpm[0], fr = this.pRpm[1];
    const j = this.pLoad[0], fl = this.pLoad[1];
    const vCell = this.vCell, vWeight = this.vWeight;
    let nv = 0;
    const w00 = (1 - fr) * (1 - fl);
    if (w00 > 1e-4) { vCell[nv] = b.cells[i * b.nl + j]; vWeight[nv++] = w00; }
    const w01 = (1 - fr) * fl;
    if (w01 > 1e-4) { vCell[nv] = b.cells[i * b.nl + j + 1]; vWeight[nv++] = w01; }
    const w10 = fr * (1 - fl);
    if (w10 > 1e-4) { vCell[nv] = b.cells[(i + 1) * b.nl + j]; vWeight[nv++] = w10; }
    const w11 = fr * fl;
    if (w11 > 1e-4) { vCell[nv] = b.cells[(i + 1) * b.nl + j + 1]; vWeight[nv++] = w11; }
    const step = rpm / 60 * 360 / b.cycleDeg / sr;
    // Crossfade over 3 ms, or a third of a cycle at high revs.
    const fadeLen = Math.max(8, Math.min(0.003 * sr, 0.33 / Math.max(step, 1e-6)));
    const p = this.profile;
    const redline = p ? p.redline_rpm : 7000;
    const popRate = (p ? p.crackle : 0) * 25 * (this.throttle < 0.08 && rpm > Math.max(3000, 0.45 * redline) ? 1 : 0);
    const turbo = p ? (p.turbo || 0) : 0;
    if (turbo > 0) {
      const dt = n / sr;
      const tau = Math.max(0.02, (p.spool_s || 0.5) * Math.min(3, Math.max(0.5, 0.55 * redline / Math.max(rpm, 1))));
      const k = this.throttle < this.boost ? 3.3 : 1;
      this.boost += (this.throttle - this.boost) * Math.min(1, dt * k / tau);
      if (this.lastThrottle - this.throttle > 0.25 && this.boost > 0.45) this.bov = Math.max(this.bov, this.boost);
      this.lastThrottle = this.throttle;
    }
    // The turbine's pitch rises with its speed, which follows engine speed and boost.
    const whistleHz = 1800 + 6500 * Math.min(1, rpm / redline) * (0.4 + 0.6 * this.boost);
    const whistleAmp = turbo * 0.09 * this.boost * this.boost;
    const gain = this.volume * this.on * (p ? p.loudness : 1) * 1.6;
    this.speed += (this.targetSpeed - this.speed) * 0.2;
    const spd = Math.max(0, this.speed);
    // A new gust every second or two, eased towards: wind is never perfectly steady.
    const blockS = n / sr;
    this.gustAt -= blockS;
    if (this.gustAt <= 0) { this.gustAt = 0.6 + 1.6 * this.rand(); this.gustTarget = 0.78 + 0.44 * this.rand(); }
    this.gust += (this.gustTarget - this.gust) * Math.min(1, blockS * 1.5);
    const windAmp = Math.min(0.32, 0.2 * (spd / 55) * (spd / 55)) * this.volume * this.on * this.gust;
    const roadAmp = Math.min(0.2, 0.17 * spd / 50) * this.volume * this.on;
    if (windAmp + roadAmp > 1e-4) {
      const windHz = 300 + 18 * spd;
      this.windL.bandpass(windHz, 0.45, sr); this.windR.bandpass(windHz * 1.07, 0.45, sr);
      this.roadL.bandpass(110 + 1.5 * spd, 0.8, sr); this.roadR.bandpass(120 + 1.5 * spd, 0.8, sr);
    }
    const whistleAmp2 = Math.max(0, Math.min(0.03, 0.03 * (spd - 35) / 40)) * this.volume * this.on * this.gust;
    if (whistleAmp2 > 1e-4) {
      const whistleHz2 = 1300 + 9 * spd;
      this.whistleL.bandpass(whistleHz2, 9, sr); this.whistleR.bandpass(whistleHz2 * 1.11, 9, sr);
    }
    // Tyres. Pitch and roughness ease per block; loudness eases per sample (below), slowly in and out, so a
    // flicker in grip, or the squeal starting, is a swell and never a jump.
    const ty = this.tyre;
    const ease = Math.min(1, blockS * 6);
    this.sqPitch += (ty.pitch - this.sqPitch) * ease; this.rough += (ty.rough - this.rough) * ease;
    const tyreGain = this.volume * this.on;
    const sqTL = 1.0 * (ty.squealL || 0) * tyreGain, sqTR = 1.0 * (ty.squealR || 0) * tyreGain;
    const kerbT = 1.2 * (ty.kerb || 0) * tyreGain, dirtT = 0.7 * (ty.dirt || 0) * tyreGain;
    const up = this.tyreUp, down = this.tyreDown;
    const kerbStep = (ty.kerbHz || 0) / sr;
    const tyreOn = sqTL + sqTR + kerbT + dirtT + this.sqAL + this.sqAR + this.kerbA + this.dirtA > 1e-4 || this.clunkAge < 0.2 * sr;
    if (tyreOn) {
      // The note wavers a few percent, a few times a second, as the rubber sticks and lets go.
      this.sqWob += this.sqWobRate * blockS;
      if (this.rand() < blockS * 3) this.sqWobRate = 5 + 6 * this.rand();
      const sqHz = this.sqPitch * (1 + 0.03 * Math.sin(this.sqWob * TAU));
      // Narrower (a clear note) near the limit, wider (a ragged tearing) in a big slide.
      const q = 8 - 5 * this.rough;
      this.sqToneL.bandpass(sqHz, q, sr); this.sqToneR.bandpass(sqHz * 1.015, q, sr);
      this.sqHarmL.bandpass(sqHz * 2.02, q, sr); this.sqHarmR.bandpass(sqHz * 2.05, q, sr);
      this.dirtTone.bandpass(160 + 2 * spd, 0.7, sr);
    }
    const cycles = b.cycles;
    const crankStep = rpm / 60 / sr;
    const lowAmt = LOW * (0.4 + 0.6 * this.throttle);
    for (let s = 0; s < n; s++) {
      this.phase += step;
      if (this.phase >= 1) {
        this.phase -= 1;
        this.prev = (this.cur + 1) % cycles;
        let next = (this.rand() * cycles) | 0;
        if (next === this.prev) next = (next + 1 + ((this.rand() * (cycles - 1)) | 0)) % cycles;
        this.cur = next;
        this.fade = this.fadeLen = fadeLen;
      }
      const at = (this.cur + this.phase) / cycles;
      const mix = this.fade > 0 ? this.fade / this.fadeLen : 0;
      const atPrev = (this.prev + this.phase) / cycles;
      if (this.fade > 0) this.fade--;
      let l = 0, r = 0;
      for (let v = 0; v < nv; v++) {
        const c = vCell[v], w = vWeight[v];
        let x = at * c.len, k = x | 0, f = x - k, k1 = k + 1 < c.len ? k + 1 : 0;
        let sl = c.l[k] + (c.l[k1] - c.l[k]) * f, sr2 = c.r[k] + (c.r[k1] - c.r[k]) * f;
        if (mix > 0) {
          x = atPrev * c.len; k = x | 0; f = x - k; k1 = k + 1 < c.len ? k + 1 : 0;
          sl += mix * (c.l[k] + (c.l[k1] - c.l[k]) * f - sl);
          sr2 += mix * (c.r[k] + (c.r[k1] - c.r[k]) * f - sr2);
        }
        l += w * sl;
        r += w * sr2;
      }
      // Overrun pops from unburnt fuel in the exhaust: random, so not baked.
      // Each pop swells in over about 2 ms rather than starting at full strength.
      if (popRate > 0 && this.popTarget < 0.001 && this.rand() < popRate / sr) this.popTarget = 0.4 + 0.4 * this.rand();
      this.pop += (this.popTarget - this.pop) * 0.01;
      this.popTarget *= 0.996;
      const pop = this.pop > 0.001 ? this.popTone.run((this.rand() * 2 - 1) * this.pop) * 0.35 : 0;
      let tb = 0;
      if (turbo > 0) {
        this.whistle += whistleHz / sr;
        if (this.whistle >= 1) this.whistle -= 1;
        tb = whistleAmp * Math.sin(this.whistle * 6.283185307);
        if (this.bov > 0.001) {
          this.bovA += (this.bov - this.bovA) * 0.003; // swells in over about 10 ms
          tb += this.bovTone.run((this.rand() * 2 - 1) * this.bovA) * turbo * 0.5;
          this.bov *= 0.99985;
        }
      }
      let wl = 0, wr = 0;
      if (windAmp + roadAmp > 1e-4) {
        wl = this.windL.run(this.rand() * 2 - 1) * windAmp + this.roadL.run(this.rand() * 2 - 1) * roadAmp;
        wr = this.windR.run(this.rand() * 2 - 1) * windAmp + this.roadR.run(this.rand() * 2 - 1) * roadAmp;
      }
      if (whistleAmp2 > 1e-4) {
        wl += this.whistleL.run(this.rand() * 2 - 1) * whistleAmp2;
        wr += this.whistleR.run(this.rand() * 2 - 1) * whistleAmp2;
      }
      let tl = 0, tr = 0;
      if (tyreOn) {
        this.sqAL += (sqTL - this.sqAL) * (sqTL > this.sqAL ? up : down);
        this.sqAR += (sqTR - this.sqAR) * (sqTR > this.sqAR ? up : down);
        this.kerbA += (kerbT - this.kerbA) * (kerbT > this.kerbA ? up : down);
        this.dirtA += (dirtT - this.dirtA) * (dirtT > this.dirtA ? up : down);
        // Squeal: a resonant note (noise rung through a narrow filter, so it is never a pure beep) with a
        // fainter second harmonic, and a little raw noise as the slide grows.
        if (this.sqAL + this.sqAR > 1e-5) {
          const nl = this.rand() * 2 - 1, nr = this.rand() * 2 - 1;
          const raw = 0.05 * this.rough;
          tl += this.sqAL * (this.sqToneL.run(nl) * 1.6 + this.sqHarmL.run(nl) * 0.5 + raw * nl);
          tr += this.sqAR * (this.sqToneR.run(nr) * 1.6 + this.sqHarmR.run(nr) * 0.5 + raw * nr);
        }
        if (this.kerbA > 1e-5) {
          // A soft throb at the stripe rate: low noise, its level rising and falling smoothly with each stripe.
          this.kerbPhase += kerbStep;
          if (this.kerbPhase >= 1) this.kerbPhase -= 1;
          const throb = 0.5 - 0.5 * Math.cos(this.kerbPhase * TAU);
          const k = this.kerbTone.run(this.rand() * 2 - 1) * this.kerbA * (0.55 + 0.45 * throb) * 1.6;
          tl += k; tr += k;
        }
        if (this.dirtA > 1e-5) {
          // A low, steady rumble.
          const d = this.dirtTone.run(this.rand() * 2 - 1) * this.dirtA * 1.5;
          tl += d; tr += d * 0.9;
        }
        if (this.clunkAge < 0.2 * sr) {
          // The gear change: a soft, low thunk that rises over 15 ms and dies away over about 0.1 s.
          const age = this.clunkAge++ / sr;
          const env = Math.min(1, age / 0.015) * Math.exp(-Math.max(0, age - 0.015) / 0.035);
          this.clunkPhase += this.clunkHz / sr;
          const c = Math.sin(this.clunkPhase * TAU) * env * this.clunkPeak * 0.1 * tyreGain;
          tl += c; tr += c;
        }
      }
      const el = (l + pop + tb) * gain, er = (r + pop + tb) * gain;
      // The low end, from the engine's own pulses (see LOW).
      const a = Math.abs(el + er) * 0.5;
      this.envE += (a - this.envE) * (a > this.envE ? 0.25 : 0.004);
      this.rect1 += (a - this.rect1) * this.lowK; this.rect2 += (this.rect1 - this.rect2) * this.lowK;
      this.rectDc += (this.rect2 - this.rectDc) * this.dcK;
      this.crankPh += crankStep;
      if (this.crankPh >= 1) { this.crankPh -= 1; this.kick += 0.5 + this.rand(); }
      this.kick1 += (this.kick - this.kick1) * 0.05; this.kick2 += (this.kick1 - this.kick2) * 0.05; this.kick *= 0.9;
      const low = this.lowRes.run((this.rect2 - this.rectDc) * 3 + this.kick2 * this.envE * 2) * lowAmt;
      this.limit(left, right, s, MASTER * (Math.tanh(el + low) + wl + tl), MASTER * (Math.tanh(er + low) + wr + tr));
    }
    return true;
  }
}
registerProcessor('apex-engine', EngineProcessor);
`;

export class EngineAudio {
  private ctx: AudioContext | null = null;
  private node: AudioWorkletNode | null = null;
  private starting: Promise<void> | null = null;
  private profile: SoundProfile | null = null;
  private bank: Float32Array | null = null;
  private volume = 0.8;
  /// Everything heard goes through `bus`: straight out, and into the two rooms (tunnel and city) by how much of
  /// each the car is in. See `setSpace`.
  private bus: GainNode | null = null;
  private tunnelWet: GainNode | null = null;
  private cityWet: GainNode | null = null;
  private passBys: PassBys | null = null;

  get started(): boolean { return this.starting !== null; }

  /// Must be called from a user gesture (a click or key press) the first time, as browsers require.
  start(): Promise<void> {
    if (this.starting) {
      void this.ctx?.resume();
      return this.starting;
    }
    this.starting = (async () => {
      const Ctx = window.AudioContext ?? (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
      if (!Ctx) return;
      const ctx = new Ctx({ latencyHint: 'interactive' });
      this.ctx = ctx;
      if (!ctx.audioWorklet) return;
      const url = URL.createObjectURL(new Blob([WORKLET], { type: 'application/javascript' }));
      await ctx.audioWorklet.addModule(url);
      URL.revokeObjectURL(url);
      const node = new AudioWorkletNode(ctx, 'apex-engine', { numberOfInputs: 0, outputChannelCount: [2] });
      node.connect(this.space(ctx));
      this.node = node;
      if (this.profile) node.port.postMessage({ profile: this.profile });
      if (this.bank) node.port.postMessage({ bank: this.bank });
      node.port.postMessage({ volume: this.volume });
      await ctx.resume();
    })().catch((e) => console.warn('engine sound unavailable:', e));
    return this.starting;
  }

  setProfile(p: SoundProfile) {
    this.profile = p;
    this.node?.port.postMessage({ profile: p });
  }

  /// The baked loops from the sound worker (see `bake_engine_sound`).
  setBank(b: Float32Array) {
    this.bank = b;
    this.node?.port.postMessage({ bank: b });
  }

  setVolume(v: number) {
    this.volume = v;
    this.node?.port.postMessage({ volume: v });
  }

  /// Once per frame. `on` fades the engine in and out (menus, pause); `speed` (m/s) sets the wind and road noise.
  update(rpm: number, throttle: number, on: boolean, speed = 0, tyre?: TyreVoice) {
    this.node?.port.postMessage(tyre ? { rpm, throttle, on, speed, tyre } : { rpm, throttle, on, speed });
  }

  /// The space round the car, each 0 to 1: how far into a tunnel and how deep into a city it is. A tunnel is a
  /// long hard tube, so it rings for well over a second; a city street throws back short slaps off the buildings.
  setSpace(tunnel: number, city: number) {
    const ctx = this.ctx;
    if (!ctx || !this.tunnelWet || !this.cityWet) return;
    const t = ctx.currentTime;
    this.tunnelWet.gain.setTargetAtTime(0.5 * tunnel, t, 0.12);
    this.cityWet.gain.setTargetAtTime(0.2 * city * (1 - tunnel), t, 0.4);
  }

  /// The traffic round the car, as sent to the renderer (8 numbers a vehicle, see `SimCore::traffic_state`),
  /// heard as it goes by. `x`, `y` and `heading` are the car's. An empty list silences it.
  traffic(cars: ArrayLike<number>, x: number, y: number, heading: number) {
    if (this.ctx && this.passBys) this.passBys.update(this.ctx, cars, x, y, heading, this.volume);
  }

  private space(ctx: AudioContext): AudioNode {
    const bus = ctx.createGain();
    bus.connect(ctx.destination);
    const room = (ir: AudioBuffer) => {
      const verb = ctx.createConvolver();
      verb.buffer = ir;
      const wet = ctx.createGain();
      wet.gain.value = 0;
      bus.connect(verb).connect(wet).connect(ctx.destination);
      return wet;
    };
    // Tunnel: walls about 5 m off each side, so dense flutter every ~30 ms, then a long dark tail.
    this.tunnelWet = room(impulse(ctx, 2.2, 2.6, [0.017, 0.031, 0.046, 0.06, 0.075, 0.092], 0.75, 0.9));
    // City: a few distinct slaps off facades 10 to 30 m away, and a short tail.
    this.cityWet = room(impulse(ctx, 0.9, 5.5, [0.06, 0.11, 0.17], 0.6, 0.5));
    this.bus = bus;
    this.passBys = new PassBys(ctx, bus);
    return bus;
  }

  /// A gear change: 1 up, -1 down.
  shift(dir: number) {
    if (dir) this.node?.port.postMessage({ shift: dir });
  }
}

/// A room's echo, made up rather than recorded: decaying noise, a little different each side for width, with
/// `early` reflections (s) at the front. `decay` is how fast it dies (per second, e-folds); `dark` how much the
/// tail loses its top as it goes (hard surfaces still soak up highs over time).
function impulse(ctx: BaseAudioContext, seconds: number, decay: number, early: number[], earlyGain: number, dark: number): AudioBuffer {
  const sr = ctx.sampleRate, n = Math.floor(seconds * sr);
  const buf = ctx.createBuffer(2, n, sr);
  let seed = 0x9e3779b9;
  const rand = () => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) / 4294967296 * 2 - 1; };
  for (let ch = 0; ch < 2; ch++) {
    const d = buf.getChannelData(ch);
    let lp = 0;
    for (let i = 0; i < n; i++) {
      const t = i / sr;
      // Builds up over the first 10 ms rather than starting at full strength.
      const env = Math.exp(-decay * t) * Math.min(1, t / 0.01);
      const k = 1 - Math.min(0.92, dark * t * 1.5);
      lp += (rand() - lp) * k;
      d[i] = lp * env * 0.35;
    }
    early.forEach((at, j) => {
      const i = Math.floor((at * (1 + (ch ? 0.07 : 0) * (j % 2 ? 1 : -1))) * sr);
      if (i < n) d[i] += earlyGain * Math.pow(0.8, j) * (ch === j % 2 ? 1 : 0.6);
    });
  }
  return buf;
}

const SOUND_MPS = 343;
/// How many passing vehicles are heard at once: the nearest few.
const VOICES = 3;

interface Voice { idx: number; dist: number; gain: GainNode; pan: StereoPannerNode; hiss: BiquadFilterNode; hum: OscillatorNode; doppler: number }

/// The traffic heard going by. Each of the nearest few vehicles gets a voice: tyre and wind hiss (filtered noise)
/// and a low engine hum, louder as it nears, panned to its side, and pitched by the Doppler effect from how fast
/// the gap is closing, so an oncoming truck rises and then drops as it passes.
export class PassBys {
  private voices: Voice[] = [];
  private last = 0;

  constructor(ctx: AudioContext, out: AudioNode) {
    const noise = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate);
    const nd = noise.getChannelData(0);
    for (let i = 0; i < nd.length; i++) nd[i] = Math.random() * 2 - 1;
    for (let v = 0; v < VOICES; v++) {
      const src = ctx.createBufferSource();
      src.buffer = noise;
      src.loop = true;
      src.loopStart = v * 0.3;
      const hiss = ctx.createBiquadFilter();
      hiss.type = 'bandpass';
      hiss.frequency.value = 700;
      hiss.Q.value = 0.6;
      const hum = ctx.createOscillator();
      hum.type = 'sawtooth';
      hum.frequency.value = 80;
      const humTone = ctx.createBiquadFilter();
      humTone.type = 'lowpass';
      humTone.frequency.value = 320;
      const humGain = ctx.createGain();
      humGain.gain.value = 0.35;
      const gain = ctx.createGain();
      gain.gain.value = 0;
      const pan = ctx.createStereoPanner();
      src.connect(hiss).connect(gain);
      hum.connect(humTone).connect(humGain).connect(gain);
      gain.connect(pan).connect(out);
      src.start();
      hum.start();
      this.voices.push({ idx: -1, dist: 0, gain, pan, hiss, hum, doppler: 1 });
    }
  }

  update(ctx: AudioContext, cars: ArrayLike<number>, x: number, y: number, heading: number, volume: number) {
    const now = ctx.currentTime;
    const dt = Math.min(0.25, Math.max(1e-3, now - this.last));
    this.last = now;
    const n = Math.floor(cars.length / 8);
    const distOf = (i: number) => Math.hypot(cars[i * 8] - x, cars[i * 8 + 1] - y);
    // Let go of vehicles that have gone out of earshot or out of the list, then take the nearest unheard ones.
    for (const v of this.voices) if (v.idx >= n || (v.idx >= 0 && distOf(v.idx) > 80)) v.idx = -1;
    const near: [number, number][] = [];
    for (let i = 0; i < n; i++) {
      const d = distOf(i);
      if (d < 70 && !this.voices.some((v) => v.idx === i)) near.push([d, i]);
    }
    near.sort((a, b) => a[0] - b[0]);
    for (const v of this.voices) {
      if (v.idx < 0 && near.length) {
        const [d, i] = near.shift()!;
        v.idx = i;
        v.dist = d;
        v.doppler = 1;
      }
    }
    const rx = Math.sin(heading), ry = -Math.cos(heading);
    for (const v of this.voices) {
      if (v.idx < 0) {
        v.gain.gain.setTargetAtTime(0, now, 0.15);
        continue;
      }
      const i = v.idx * 8;
      const dx = cars[i] - x, dy = cars[i + 1] - y, d = Math.hypot(dx, dy);
      // How fast the gap opens (m/s, positive going away), and the pitch that gives.
      const opening = Math.max(-70, Math.min(70, (d - v.dist) / dt));
      v.dist = d;
      v.doppler += (SOUND_MPS / (SOUND_MPS + opening) - v.doppler) * 0.35;
      const big = cars[i + 4] >= 1 && cars[i + 4] <= 3;
      const level = 0.55 * volume * (big ? 1.4 : 1) * Math.min(1, Math.pow(5 / Math.max(d, 1.5), 1.5));
      v.gain.gain.setTargetAtTime(level, now, 0.05);
      v.pan.pan.setTargetAtTime(Math.max(-0.9, Math.min(0.9, (dx * rx + dy * ry) / Math.max(d, 2))), now, 0.05);
      v.hiss.frequency.setTargetAtTime((big ? 520 : 760) * v.doppler, now, 0.05);
      v.hum.frequency.setTargetAtTime((big ? 46 : 82) * v.doppler, now, 0.05);
    }
  }
}
