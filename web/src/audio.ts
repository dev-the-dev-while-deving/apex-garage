// Engine sound, synthesised live from the engine itself. The physics worker hands over a sound profile
// (crates/web-sim/src/sound.rs): when each cylinder's exhaust pulse fires in the cycle, which pipe it goes down,
// and how the exhaust shapes it. An AudioWorklet turns that plus the engine speed and throttle into sound, so
// an inline-4, a cross-plane V8, a V10 and a rotary each come out with their own beat.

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
}

// The worklet runs on the audio thread. Kept as a string and loaded from a Blob, so it needs no extra build step.
const WORKLET = String.raw`
const TAU = Math.PI * 2;

// RBJ band-pass (constant 0 dB peak gain) and low-pass biquads, transposed direct form II.
class Biquad {
  constructor() { this.b0 = 0; this.b1 = 0; this.b2 = 0; this.a1 = 0; this.a2 = 0; this.z1 = 0; this.z2 = 0; }
  bandpass(f, q, sr) {
    const w = TAU * Math.min(f, sr * 0.45) / sr, a = Math.sin(w) / (2 * q), c = Math.cos(w), n = 1 + a;
    this.b0 = a / n; this.b1 = 0; this.b2 = -a / n; this.a1 = -2 * c / n; this.a2 = (1 - a) / n;
  }
  lowpass(f, q, sr) {
    const w = TAU * Math.min(f, sr * 0.45) / sr, a = Math.sin(w) / (2 * q), c = Math.cos(w), n = 1 + a;
    this.b0 = (1 - c) / 2 / n; this.b1 = (1 - c) / n; this.b2 = this.b0; this.a1 = -2 * c / n; this.a2 = (1 - a) / n;
  }
  run(x) {
    const y = this.b0 * x + this.z1;
    this.z1 = this.b1 * x - this.a1 * y + this.z2;
    this.z2 = this.b2 * x - this.a2 * y;
    return y;
  }
}

// One exhaust pipe: pulses excite it, a body resonance and the pipe resonance colour it, the silencer low-passes it.
class Pipe {
  constructor() { this.env = 0; this.noiseMix = 0.3; this.body = new Biquad(); this.pipe = new Biquad(); this.muff = new Biquad(); }
}

class EngineProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.profile = null;
    this.rpm = 0; this.throttle = 0; this.on = 0;
    this.targetRpm = 0; this.targetThrottle = 0; this.targetOn = 0; this.volume = 0.8;
    this.theta = 0;
    this.pipes = [new Pipe(), new Pipe(), new Pipe()]; // left bank, collector, right bank
    this.trim = [];
    this.pop = 0; this.popTone = new Biquad();
    this.intake = new Biquad();
    this.seed = 12345;
    this.port.onmessage = (e) => {
      const m = e.data;
      if (m.profile) {
        this.profile = m.profile;
        // Each cylinder breathes a little differently: a fixed few-percent trim gives an engine its character.
        this.trim = m.profile.pulses.map((p, i) => 1 + 0.05 * Math.sin(i * 2.399 + p.cylinder));
        this.pulses = m.profile.pulses.slice().sort((a, b) => a.angle - b.angle);
      }
      if (m.rpm !== undefined) this.targetRpm = m.rpm;
      if (m.throttle !== undefined) this.targetThrottle = m.throttle;
      if (m.on !== undefined) this.targetOn = m.on ? 1 : 0;
      if (m.volume !== undefined) this.volume = m.volume;
    };
  }
  rand() {
    this.seed = (this.seed * 1664525 + 1013904223) >>> 0;
    return this.seed / 4294967296;
  }
  process(_inputs, outputs) {
    const out = outputs[0];
    const left = out[0], right = out[1] || out[0];
    const n = left.length;
    const p = this.profile;
    if (!p) { left.fill(0); if (right !== left) right.fill(0); return true; }
    const sr = sampleRate;
    // Smooth the control values once per block.
    this.rpm += (this.targetRpm - this.rpm) * 0.35;
    this.throttle += (this.targetThrottle - this.throttle) * 0.3;
    this.on += (this.targetOn - this.on) * 0.08;
    const rpm = Math.max(this.rpm, 0);
    const load = this.throttle;
    const rev = Math.min(rpm / p.redline_rpm, 1.2);
    // Bigger cylinders: slower, deeper pulses.
    const size = Math.sqrt(p.cylinder_litres / 0.5);
    const tau = (0.0006 + 0.0024 * (1 - p.sharpness)) * size;
    const decay = Math.exp(-1 / (tau * sr));
    const bodyHz = 260 / size;
    const cutoff = (500 + 6500 * Math.pow(1 - p.muffling, 1.5)) * (0.6 + 0.6 * rev) * (0.7 + 0.3 * load);
    for (const pipe of this.pipes) {
      pipe.body.bandpass(bodyHz, 1.2, sr);
      pipe.pipe.bandpass(p.resonance_hz * (0.9 + 0.2 * rev), 4, sr);
      pipe.muff.lowpass(cutoff, 0.7, sr);
    }
    this.popTone.bandpass(900, 0.8, sr);
    this.intake.bandpass(1800 + 2500 * rev, 0.9, sr);
    const degPerSample = rpm / 60 * 360 / sr;
    const roughness = p.roughness * Math.max(0.15, 1 - (rpm - p.idle_rpm) / 2500);
    const pulseAmp = 0.25 + 0.75 * load;
    const popRate = p.crackle * 25 * (load < 0.08 && rpm > Math.max(3000, 0.45 * p.redline_rpm) ? 1 : 0);
    const gain = this.volume * this.on * p.loudness * 0.6;
    const cycle = p.cycle_deg;
    for (let i = 0; i < n; i++) {
      const before = this.theta;
      this.theta += degPerSample;
      const wrapped = this.theta >= cycle;
      if (wrapped) this.theta -= cycle;
      // Fire every pulse whose angle the crank passed this sample.
      for (let k = 0; k < this.pulses.length; k++) {
        const a = this.pulses[k].angle;
        const crossed = wrapped ? (a > before || a <= this.theta) : (a > before && a <= this.theta);
        if (crossed) {
          const pipe = this.pipes[this.pulses[k].bank + 1];
          pipe.env += pulseAmp * this.trim[k] * (1 + roughness * (this.rand() * 2 - 1));
        }
      }
      let l = 0, r = 0;
      for (let b = 0; b < 3; b++) {
        const pipe = this.pipes[b];
        const noise = this.rand() * 2 - 1;
        const x = pipe.env * (1 - pipe.noiseMix + pipe.noiseMix * noise);
        pipe.env *= decay;
        const s = pipe.muff.run(x * 0.6 + pipe.body.run(x) * 1.6 + pipe.pipe.run(x) * 1.2);
        if (b === 0) { l += 0.8 * s; r += 0.35 * s; }
        else if (b === 2) { l += 0.35 * s; r += 0.8 * s; }
        else { l += s; r += s; }
      }
      // Intake roar under load, and overrun pops from unburnt fuel in the exhaust.
      const hiss = this.intake.run(this.rand() * 2 - 1) * 0.08 * load * rev;
      if (popRate > 0 && this.rand() < popRate / sr) this.pop = 0.6 + 0.8 * this.rand();
      const pop = this.pop > 0.001 ? this.popTone.run((this.rand() * 2 - 1) * this.pop) * 2.5 : 0;
      this.pop *= 0.996;
      left[i] = Math.tanh((l + hiss + pop) * gain);
      right[i] = Math.tanh((r + hiss + pop) * gain);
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
      node.port.postMessage({ volume: this.volume });
      await ctx.resume();
    })().catch((e) => console.warn('engine sound unavailable:', e));
    return this.starting;
  }

  setProfile(p: SoundProfile) {
    this.profile = p;
    this.node?.port.postMessage({ profile: p });
  }

  setVolume(v: number) {
    this.volume = v;
    this.node?.port.postMessage({ volume: v });
  }

  /// Once per frame. `on` fades the engine in and out (menus, pause).
  update(rpm: number, throttle: number, on: boolean) {
    this.node?.port.postMessage({ rpm, throttle, on });
  }
}
