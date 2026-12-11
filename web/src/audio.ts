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

// The engine's character after the baked loops (see process()): how much extra low end (body), how much
// combustion rasp rides on each pulse, and the drive into the saturator. These turn a clean, buzzy tone into
// something that feels mechanical: weight you feel in the chest, grit, and a kick when the throttle opens.
const BODY = 1.4;          // low end below about 170 Hz, added on top of the engine
const BODY_HZ = 170;
const RASP = 0.22;         // pulse-synced noise at full throttle
const DRIVE = 1.5;         // into the saturator; its bias makes it uneven, like a real exhaust's harmonics
const BIAS = 0.3;
const MAKEUP = 1.9;        // level into the chain: the engine sat about 13 dB under the design level
// Engine-order rumble: what you feel through the seat. A thump each crank turn and a weaker one each half turn,
// every one a different strength (combustion never repeats), rung through a low resonance with some rough noise:
// mechanical, never a pure tone. It follows the engine's loudness.
const RUMBLE = 0.9;
// The howl: the singing note a high-revving racing engine screams with. A tone on the firing frequency and its
// harmonics, shaped by resonances like an open "aah" (the exhaust and the air box ring like a voice), and dark at
// low revs, opening as the revs climb. So every gear sweeps "waaah" and drops back on the upshift.
const WAIL = 1.1;
const WAIL_HARM = [1, 0.85, 0.7, 0.5, 0.45, 0.34, 0.26, 0.2, 0.14, 0.1];
const WAIL_FORMANTS = [[800, 2.2, 1], [1250, 3, 0.8], [2700, 4, 1.1], [3900, 5, 0.85]];
// Near the redline the engine pushes harder: more level and more howl as the revs reach the top.
const TOP_PUSH = 0.35, TOP_HOWL = 0.5;
const PUNCH = 0.5;         // extra gain (and body) on a quick stab of throttle, dying away over a quarter second
// The ignition cut on an upshift: the engine dips for about 40 ms, then the exhaust cracks.
const CUT_DEPTH = 0.7, CUT_S = 0.04, CRACK = 0.32, CRACK_RISE_S = 0.009, CRACK_DECAY_S = 0.05;

function sat(x) { return Math.tanh(DRIVE * x + BIAS) - Math.tanh(BIAS); }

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
    // The engine's character chain (see BODY, RASP, PUNCH): a low-pass for the body, an envelope follower that
    // puts rasp on each pulse, and the ignition cut and crack of an upshift.
    this.bodyL = 0; this.bodyR = 0; this.envE = 0; this.punch = 0; this.punchS = 0; this.punchTh = 0;
    this.bodyK = 1 - Math.exp(-TAU * BODY_HZ / sampleRate);
    this.raspL = new Biquad(); this.raspR = new Biquad();
    this.raspL.bandpass(2300, 0.6, sampleRate); this.raspR.bandpass(2500, 0.6, sampleRate);
    this.ordPh = 0; this.halfPh = 0; this.wander = 0; this.wanderT = 0;
    this.kick = 0; this.thumpA = 0; this.thumpB = 0; this.thumpTone = new Biquad(); this.thumpNz = 0;
    this.thumpTone.bandpass(95, 0.9, sampleRate);
    this.wailPh = 0; this.wailLp1 = 0; this.wailLp2 = 0; this.wailF = WAIL_FORMANTS.map(([f, q]) => { const b = new Biquad(); b.bandpass(f, q, sampleRate); return b; });
    this.dcL = 0; this.dcR = 0; this.dcK = 1 - Math.exp(-TAU * 18 / sampleRate);
    this.cutAge = 1e9; this.crackTone = new Biquad(); this.crackTone.bandpass(1100, 1.1, sampleRate);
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
        // An upshift under load cuts the ignition and cracks; a downshift blips the throttle.
        if (m.shift > 0 && this.throttle > 0.3) this.cutAge = 0;
        if (m.shift < 0) this.punch = Math.max(this.punch, 0.6);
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
    const gain = this.volume * this.on * (p ? p.loudness : 1) * 1.6 * MAKEUP;
    // Punch: how fast the throttle just opened, held and dying away over about a quarter of a second.
    const blockDt = n / sr;
    this.punch = Math.max(this.punch * Math.exp(-blockDt / 0.25), Math.min(1, Math.max(0, (this.throttle - this.punchTh) / blockDt * 0.06)));
    this.punchTh = this.throttle;
    const crankStep = Math.max(rpm, 0) / 60 / sr;
    if (this.rand() < blockDt * 30) this.wanderT = this.rand() * 2 - 1;
    const rumbleAmt = RUMBLE * (0.45 + 0.55 * this.throttle);
    const cyl = p ? (p.cylinders || 4) : 4, cycDeg = p ? (p.cycle_deg || 720) : 720;
    const fireStep = Math.max(rpm, 0) / 60 * 360 / cycDeg * cyl / sr;
    const revs = Math.min(1, Math.max(0, rpm / redline));
    const bright = 0.15 + 0.85 * revs * revs;
    const wailK = 1 - Math.exp(-TAU * (350 + 6500 * bright) / sr);
    const wailAmt = WAIL * (0.35 + 0.65 * this.throttle) * (1 + TOP_HOWL * revs * revs * this.throttle);
    const raspAmt = RASP * (0.25 + 0.75 * this.throttle) * this.on;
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
          // The gear change: a firm, low thunk that rises over 22 ms and dies away over about 0.1 s.
          const age = this.clunkAge++ / sr;
          const env = Math.sin(0.5 * Math.PI * Math.min(1, age / 0.022)) ** 2 * Math.exp(-Math.max(0, age - 0.022) / 0.04);
          this.clunkPhase += this.clunkHz / sr;
          const c = Math.sin(this.clunkPhase * TAU) * env * this.clunkPeak * 0.15 * tyreGain;
          tl += c; tr += c;
        }
      }
      // The engine's character: punch, the ignition cut, body, rasp on each pulse, then the saturator.
      this.punchS += (this.punch - this.punchS) * 0.002;
      let cut = 1, crack = 0;
      if (this.cutAge < 0.3 * sr) {
        const age = this.cutAge++ / sr;
        if (age < CUT_S) { const w = Math.sin(Math.PI * age / CUT_S); cut = 1 - CUT_DEPTH * w * w; }
        const ca = age - CUT_S * 0.6;
        if (ca > 0) {
          const env = (ca < CRACK_RISE_S ? Math.sin(0.5 * Math.PI * ca / CRACK_RISE_S) ** 2 : Math.exp(-(ca - CRACK_RISE_S) / CRACK_DECAY_S));
          crack = this.crackTone.run(this.rand() * 2 - 1) * env * CRACK * this.on * this.volume;
        }
      }
      const g = gain * (1 + PUNCH * this.punchS) * (1 + TOP_PUSH * revs * revs * revs * this.throttle) * cut;
      const el = (l + pop + tb) * g, er = (r + pop + tb) * g;
      this.bodyL += (el - this.bodyL) * this.bodyK; this.bodyR += (er - this.bodyR) * this.bodyK;
      const a = Math.abs(el + er) * 0.5;
      this.envE += (a - this.envE) * (a > this.envE ? 0.25 : 0.004);
      const body = BODY * (1 + PUNCH * this.punchS);
      this.wander += (this.wanderT - this.wander) * 0.0015;
      // A kick at each crank turn (and a softer one at each half turn of the cycle), each a random strength.
      this.ordPh += crankStep;
      if (this.ordPh >= 1) { this.ordPh -= 1; this.kick += 0.6 + 0.8 * this.rand(); }
      this.halfPh += crankStep * 0.5;
      if (this.halfPh >= 1) { this.halfPh -= 1; this.kick += 0.3 + 0.6 * this.rand(); }
      // Smoothed twice (about 2 ms), so each kick is a soft push rather than a click, then rung low with rough noise.
      this.thumpA += (this.kick - this.thumpA) * 0.06; this.thumpB += (this.thumpA - this.thumpB) * 0.06;
      this.kick *= 0.9;
      this.thumpNz += ((this.rand() * 2 - 1) - this.thumpNz) * 0.02;
      const rum = this.thumpTone.run(this.thumpB * 6 + this.thumpNz * 1.5)
        * this.envE * rumbleAmt * 2.2 * (1 + PUNCH * this.punchS);
      this.wailPh += fireStep * (1 + 0.003 * this.wander); if (this.wailPh >= 1) this.wailPh -= 1;
      let tone = 0;
      for (let h = 0; h < WAIL_HARM.length; h++) {
        if ((h + 1) * fireStep > 0.45) break;
        tone += WAIL_HARM[h] * Math.sin((h + 1) * this.wailPh * TAU);
      }
      this.wailLp1 += (tone - this.wailLp1) * wailK; this.wailLp2 += (this.wailLp1 - this.wailLp2) * wailK;
      let wv = this.wailLp2 * 0.3;
      for (let f = 0; f < WAIL_FORMANTS.length; f++) wv += this.wailF[f].run(this.wailLp2) * WAIL_FORMANTS[f][2] * 2.5;
      const wail = wv * this.envE * wailAmt;
      const nz = this.rand() * 2 - 1, nz2 = this.rand() * 2 - 1;
      let ol = sat(el + wail + rum + this.bodyL * body + this.raspL.run(nz) * this.envE * raspAmt * 4) + crack;
      let or = sat(er + wail + rum + this.bodyR * body + this.raspR.run(nz2) * this.envE * raspAmt * 4) + crack * 0.9;
      // The saturator is uneven on purpose, which leaves a slow offset: take it out (below 18 Hz).
      this.dcL += (ol - this.dcL) * this.dcK; this.dcR += (or - this.dcR) * this.dcK;
      ol -= this.dcL; or -= this.dcR;
      this.limit(left, right, s, MASTER * (ol + wl + tl), MASTER * (or + wr + tr));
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
      node.connect(ctx.destination);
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

  /// A gear change: 1 up, -1 down.
  shift(dir: number) {
    if (dir) this.node?.port.postMessage({ shift: dir });
  }
}
