// Engine sound. A physical model of the engine's breathing (crates/web-sim/src/bake.rs) is baked once per engine
// and exhaust, in the sound worker, into short seamless loops over a grid of engine speeds and throttle positions.
// While driving, an AudioWorklet just crossfades the four nearest loops. Every loop holds the same number of
// engine cycles and they are all read at the same point in the cycle, so they stay in step and the crossfade is
// clean, and playing them faster or slower follows the engine speed exactly.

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
    this.port.onmessage = (e) => {
      const m = e.data;
      if (m.bank) this.bank = this.unpack(m.bank);
      if (m.profile) this.profile = m.profile;
      if (m.rpm !== undefined) this.targetRpm = m.rpm;
      if (m.throttle !== undefined) this.targetThrottle = m.throttle;
      if (m.on !== undefined) this.targetOn = m.on ? 1 : 0;
      if (m.volume !== undefined) this.volume = m.volume;
      if (m.speed !== undefined) this.targetSpeed = m.speed;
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
    const windAmp = Math.min(0.55, 0.32 * (spd / 55) * (spd / 55)) * this.volume * this.on;
    const roadAmp = Math.min(0.35, 0.3 * spd / 50) * this.volume * this.on;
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
      left[s] = Math.tanh((l + pop + tb) * gain) + wl;
      right[s] = Math.tanh((r + pop + tb) * gain) + wr;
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
  update(rpm: number, throttle: number, on: boolean, speed = 0) {
    this.node?.port.postMessage({ rpm, throttle, on, speed });
  }
}
