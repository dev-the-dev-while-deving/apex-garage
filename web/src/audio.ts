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
const WORKLET = String.raw`
const TAU = Math.PI * 2;

class Biquad {
  constructor() { this.b0 = 0; this.b1 = 0; this.b2 = 0; this.a1 = 0; this.a2 = 0; this.z1 = 0; this.z2 = 0; }
  bandpass(f, q, sr) {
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

// Where a value sits on a grid: the index below it and how far towards the next, clamped to the ends.
function place(grid, v, log) {
  const n = grid.length;
  if (v <= grid[0]) return [0, 0];
  if (v >= grid[n - 1]) return [n - 2, 1];
  let i = 0;
  while (grid[i + 1] < v) i++;
  const f = log ? Math.log(v / grid[i]) / Math.log(grid[i + 1] / grid[i]) : (v - grid[i]) / (grid[i + 1] - grid[i]);
  return [i, f];
}

// Leaves normal levels alone and rounds off peaks, so a squeal on top of a loud engine never clips harshly.
function soft(x) {
  const a = Math.abs(x);
  return a < 0.8 ? x : Math.sign(x) * (0.8 + 0.2 * Math.tanh((a - 0.8) / 0.2));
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
    this.pop = 0; this.popTone = new Biquad();
    // A turbo kit: boost builds behind the throttle (as the physics models it), the turbine whistles with it, and
    // the blow-off valve hisses when the throttle snaps shut on boost.
    this.boost = 0; this.whistle = 0; this.bov = 0; this.bovTone = new Biquad(); this.lastThrottle = 0;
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
    this.sqToneL = new Biquad(); this.sqToneR = new Biquad(); this.sqHarmL = new Biquad(); this.sqHarmR = new Biquad();
    this.sqOsc = 0; this.sqWob = 0; this.sqWobRate = 7; this.kerbPhase = 0; this.kerbTone = new Biquad();
    this.dirtTone = new Biquad(); this.dirtCrunch = new Biquad(); this.grain = 0;
    // A gear change: the dog rings engaging (a low thud) and the lever's click.
    this.clunk = 0; this.clunkPhase = 0; this.clunkHz = 70; this.click = 0; this.clickTone = new Biquad();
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
        this.clunk = m.shift > 0 ? 1 : 0.7; this.clunkPhase = 0; this.clunkHz = m.shift > 0 ? 62 : 78;
        this.click = m.shift > 0 ? 0.9 : 0.6;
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
    this.throttle += (this.targetThrottle - this.throttle) * 0.3;
    this.on += (this.targetOn - this.on) * 0.08;
    const rpm = Math.max(this.rpm, 0);
    // The four loops around this speed and throttle, and how much of each.
    const [i, fr] = place(b.rpms, rpm, true);
    const [j, fl] = place(b.loads, this.throttle, false);
    const voices = [
      [b.cells[i * b.nl + j], (1 - fr) * (1 - fl)],
      [b.cells[i * b.nl + j + 1], (1 - fr) * fl],
      [b.cells[(i + 1) * b.nl + j], fr * (1 - fl)],
      [b.cells[(i + 1) * b.nl + j + 1], fr * fl],
    ].filter((v) => v[1] > 1e-4);
    const step = rpm / 60 * 360 / b.cycleDeg / sr;
    // Crossfade over 3 ms, or a third of a cycle at high revs.
    const fadeLen = Math.max(8, Math.min(0.003 * sr, 0.33 / Math.max(step, 1e-6)));
    const p = this.profile;
    const redline = p ? p.redline_rpm : 7000;
    const popRate = (p ? p.crackle : 0) * 25 * (this.throttle < 0.08 && rpm > Math.max(3000, 0.45 * redline) ? 1 : 0);
    this.popTone.bandpass(900, 0.8, sr);
    const turbo = p ? (p.turbo || 0) : 0;
    if (turbo > 0) {
      const dt = n / sr;
      const tau = Math.max(0.02, (p.spool_s || 0.5) * Math.min(3, Math.max(0.5, 0.55 * redline / Math.max(rpm, 1))));
      const k = this.throttle < this.boost ? 3.3 : 1;
      this.boost += (this.throttle - this.boost) * Math.min(1, dt * k / tau);
      if (this.lastThrottle - this.throttle > 0.25 && this.boost > 0.45) this.bov = Math.max(this.bov, this.boost);
      this.lastThrottle = this.throttle;
      this.bovTone.bandpass(2800, 0.7, sr);
    }
    // The turbine's pitch rises with its speed, which follows engine speed and boost.
    const whistleHz = 1800 + 6500 * Math.min(1, rpm / redline) * (0.4 + 0.6 * this.boost);
    const whistleAmp = turbo * 0.09 * this.boost * this.boost;
    const gain = this.volume * this.on * (p ? p.loudness : 1) * 1.6;
    this.speed += (this.targetSpeed - this.speed) * 0.2;
    const spd = Math.max(0, this.speed);
    const windHz = 300 + 18 * spd;
    this.windL.bandpass(windHz, 0.45, sr); this.windR.bandpass(windHz * 1.07, 0.45, sr);
    this.roadL.bandpass(110 + 1.5 * spd, 0.8, sr); this.roadR.bandpass(120 + 1.5 * spd, 0.8, sr);
    // A new gust every second or two, eased towards: wind is never perfectly steady.
    const blockS = n / sr;
    this.gustAt -= blockS;
    if (this.gustAt <= 0) { this.gustAt = 0.6 + 1.6 * this.rand(); this.gustTarget = 0.78 + 0.44 * this.rand(); }
    this.gust += (this.gustTarget - this.gust) * Math.min(1, blockS * 1.5);
    const windAmp = Math.min(0.55, 0.32 * (spd / 55) * (spd / 55)) * this.volume * this.on * this.gust;
    const roadAmp = Math.min(0.35, 0.3 * spd / 50) * this.volume * this.on;
    const whistleHz2 = 1300 + 9 * spd;
    this.whistleL.bandpass(whistleHz2, 9, sr); this.whistleR.bandpass(whistleHz2 * 1.11, 9, sr);
    const whistleAmp2 = Math.max(0, Math.min(0.12, 0.12 * (spd - 35) / 40)) * this.volume * this.on * this.gust;
    // Tyres. Loudness and pitch ease towards the targets so a flicker in grip does not click.
    const ty = this.tyre;
    const ease = Math.min(1, blockS * 18);
    this.sqL += (ty.squealL - this.sqL) * ease; this.sqR += (ty.squealR - this.sqR) * ease;
    this.sqPitch += (ty.pitch - this.sqPitch) * ease; this.rough += (ty.rough - this.rough) * ease;
    this.kerb += (ty.kerb - this.kerb) * ease; this.dirt += (ty.dirt - this.dirt) * Math.min(1, blockS * 8);
    const tyreGain = this.volume * this.on;
    const sqAmpL = 0.9 * this.sqL * tyreGain, sqAmpR = 0.9 * this.sqR * tyreGain;
    // The note wavers a few percent, a few times a second, as the rubber sticks and lets go.
    this.sqWob += this.sqWobRate * blockS;
    if (this.rand() < blockS * 3) this.sqWobRate = 5 + 6 * this.rand();
    const sqHz = this.sqPitch * (1 + 0.035 * Math.sin(this.sqWob * TAU));
    // Narrow (a clear note) near the limit, wider (a ragged tearing) in a big slide.
    const q = 16 - 11 * this.rough;
    this.sqToneL.bandpass(sqHz, q, sr); this.sqToneR.bandpass(sqHz * 1.015, q, sr);
    this.sqHarmL.bandpass(sqHz * 2.02, q, sr); this.sqHarmR.bandpass(sqHz * 2.05, q, sr);
    const kerbAmp = 0.3 * this.kerb * tyreGain;
    this.kerbTone.bandpass(95, 1.2, sr);
    const kerbStep = (ty.kerbHz || 0) / sr;
    const dirtAmp = 0.28 * this.dirt * tyreGain;
    this.dirtTone.bandpass(160 + 2 * spd, 0.7, sr); this.dirtCrunch.bandpass(2400, 1.5, sr);
    const crunchRate = 40 + 6 * spd;
    this.clickTone.bandpass(2600, 2, sr);
    const tyreOn = sqAmpL + sqAmpR + kerbAmp + dirtAmp + this.clunk + this.click > 1e-4;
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
      for (let v = 0; v < voices.length; v++) {
        const c = voices[v][0], w = voices[v][1];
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
      if (popRate > 0 && this.rand() < popRate / sr) this.pop = 0.6 + 0.8 * this.rand();
      const pop = this.pop > 0.001 ? this.popTone.run((this.rand() * 2 - 1) * this.pop) * 0.6 : 0;
      this.pop *= 0.996;
      let tb = 0;
      if (turbo > 0) {
        this.whistle += whistleHz / sr;
        if (this.whistle >= 1) this.whistle -= 1;
        tb = whistleAmp * Math.sin(this.whistle * 6.283185307);
        if (this.bov > 0.001) {
          tb += this.bovTone.run((this.rand() * 2 - 1) * this.bov) * turbo * 0.9;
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
        // Squeal: a resonant note (noise rung through a narrow filter, so it is never a pure beep) with a
        // fainter second harmonic, and more raw noise mixed in as the slide grows.
        if (sqAmpL + sqAmpR > 1e-4) {
          const nl = this.rand() * 2 - 1, nr = this.rand() * 2 - 1;
          const raw = 0.08 * this.rough;
          tl += sqAmpL * (this.sqToneL.run(nl) * 3 + this.sqHarmL.run(nl) * 1.2 + raw * nl);
          tr += sqAmpR * (this.sqToneR.run(nr) * 3 + this.sqHarmR.run(nr) * 1.2 + raw * nr);
        }
        if (kerbAmp > 1e-4) {
          // Each stripe is a thump: a pulse train at the stripe rate, rung through a low filter.
          this.kerbPhase += kerbStep;
          if (this.kerbPhase >= 1) this.kerbPhase -= 1;
          const pulse = this.kerbPhase < 0.5 ? 1 : -1;
          const k = this.kerbTone.run(pulse * 0.6 + (this.rand() * 2 - 1) * 0.3) * kerbAmp;
          tl += k; tr += k;
        }
        if (dirtAmp > 1e-4) {
          // A low rumble, and stones: random sharp ticks.
          if (this.rand() < crunchRate / sr) this.grain = 0.5 + 0.5 * this.rand();
          const g = this.dirtCrunch.run((this.rand() * 2 - 1) * this.grain) * 0.6;
          this.grain *= 0.993;
          const d = this.dirtTone.run(this.rand() * 2 - 1) * dirtAmp;
          tl += d + g * dirtAmp; tr += d * 0.9 + g * dirtAmp * 1.1;
        }
        if (this.clunk > 1e-3) {
          this.clunkPhase += this.clunkHz / sr;
          const c = Math.sin(this.clunkPhase * TAU) * this.clunk * 0.32 * tyreGain;
          this.clunk *= 0.9988; // dies away in about a tenth of a second
          tl += c; tr += c;
        }
        if (this.click > 1e-3) {
          const c = this.clickTone.run((this.rand() * 2 - 1) * this.click) * 0.25 * tyreGain;
          this.click *= 0.996; // a few milliseconds
          tl += c; tr += c;
        }
      }
      left[s] = soft(Math.tanh((l + pop + tb) * gain) + wl + tl);
      right[s] = soft(Math.tanh((r + pop + tb) * gain) + wr + tr);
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
