// Endless mode music: an adaptive chiptune / synthwave score made live with Web Audio, so nothing is downloaded and
// it never repeats exactly. It follows the drive:
//
// - **Speed** sets the intensity. Cruising gets a soft pad and bass; push on and drums, then a lead melody, then a
//   fast arpeggio join in, and the filter opens up.
// - **The biome** sets the mood: each has its own key, scale, chords and colour (a tanpura-like drone and tabla-ish
//   drums on the ghats, a twangy pentatonic lead in the canyon, airy Lydian in the alpine valleys...). The mood
//   changes on the next bar line, with a cymbal, so the music turns a corner with the road.
//
// The pattern is a pure function of (step, mood, intensity, seed) so it can be tested without audio.

import { safeOut } from './limiter.ts';

const BPM = 118;
const STEP = 60 / BPM / 4; // a sixteenth, s
const BAR = 16;
const PHRASE = BAR * 4;

export type Voice = 'pad' | 'bass' | 'lead' | 'arp' | 'drone' | 'kick' | 'snare' | 'hat' | 'tom' | 'crash';

export interface Note {
  voice: Voice;
  midi: number;
  /// Length, in sixteenths.
  len: number;
  /// Loudness, 0 to 1.
  vel: number;
}

export interface Mood {
  name: string;
  /// MIDI note of the key's root (around C3).
  root: number;
  /// Scale as semitones above the root.
  scale: number[];
  /// Chord roots for the four bars of a phrase, as scale degrees (0-based).
  chords: number[];
  lead: OscillatorType;
  /// Drums: 'kit' (kick/snare/hats), 'tabla' (pitched toms and light hats), 'brush' (soft, sparse).
  drums: 'kit' | 'tabla' | 'brush';
  /// A held root-and-fifth drone under everything (ghats).
  drone: boolean;
  /// Swing on the off sixteenths, 0 to 0.5.
  swing: number;
}

/// One mood per endless biome, in the order of `Biome::ALL` (meadow, forest, desert, alpine, ghat, pass, canyon).
export const MOODS: readonly Mood[] = [
  { name: 'meadow', root: 48, scale: [0, 2, 4, 5, 7, 9, 11], chords: [0, 4, 5, 3], lead: 'square', drums: 'kit', drone: false, swing: 0 },
  { name: 'forest', root: 50, scale: [0, 2, 3, 5, 7, 9, 10], chords: [0, 3, 0, 6], lead: 'triangle', drums: 'brush', drone: false, swing: 0.12 },
  { name: 'desert', root: 52, scale: [0, 1, 4, 5, 7, 8, 10], chords: [0, 1, 0, 6], lead: 'sawtooth', drums: 'kit', drone: false, swing: 0.08 },
  { name: 'alpine', root: 53, scale: [0, 2, 4, 6, 7, 9, 11], chords: [0, 1, 4, 0], lead: 'triangle', drums: 'brush', drone: false, swing: 0 },
  // Raga Bhairav-like: flat 2nd and 6th, over a sa-pa drone.
  { name: 'ghat', root: 50, scale: [0, 1, 4, 5, 7, 8, 11], chords: [0, 0, 3, 0], lead: 'sawtooth', drums: 'tabla', drone: true, swing: 0.16 },
  { name: 'pass', root: 45, scale: [0, 2, 3, 5, 7, 8, 10], chords: [0, 5, 2, 6], lead: 'square', drums: 'kit', drone: false, swing: 0 },
  // Minor pentatonic with the blue note.
  { name: 'canyon', root: 52, scale: [0, 3, 5, 6, 7, 10], chords: [0, 0, 2, 4], lead: 'triangle', drums: 'brush', drone: false, swing: 0.2 },
];

/// Intensity from speed: 0 crawling, 1 flat out.
export function intensityFor(kmh: number): number {
  return Math.max(0, Math.min(1, (kmh - 25) / 175));
}

function rand(seed: number, a: number, b = 0): number {
  let h = (seed ^ Math.imul(a, 0x9e3779b1) ^ Math.imul(b, 0x85ebca6b)) >>> 0;
  h = Math.imul(h ^ (h >>> 16), 0x7feb352d);
  h = Math.imul(h ^ (h >>> 15), 0x846ca68b);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

/// MIDI note of scale degree `d` (any integer: wraps into octaves) in `m`.
export function degree(m: Mood, d: number): number {
  const n = m.scale.length;
  const oct = Math.floor(d / n);
  return m.root + m.scale[((d % n) + n) % n] + 12 * oct;
}

/// What plays on sixteenth `step` for a mood and intensity. Pure, for tests.
export function notesAt(step: number, m: Mood, intensity: number, seed: number): Note[] {
  const out: Note[] = [];
  const inBar = ((step % BAR) + BAR) % BAR;
  const bar = Math.floor(step / BAR);
  const inPhrase = ((bar % 4) + 4) % 4;
  const phrase = Math.floor(step / PHRASE);
  const chord = m.chords[inPhrase];
  const triad = [chord, chord + 2, chord + 4].map((d) => degree(m, d));

  // Pad: the chord, held for the bar, softer as the band gets busier.
  if (inBar === 0) for (const n of triad) out.push({ voice: 'pad', midi: n + 12, len: BAR, vel: 0.9 - 0.4 * intensity });
  if (m.drone && inBar === 0 && inPhrase === 0) {
    out.push({ voice: 'drone', midi: m.root - 12, len: PHRASE, vel: 0.8 });
    out.push({ voice: 'drone', midi: m.root - 5, len: PHRASE, vel: 0.6 });
  }

  // Bass: root on the beat, busier and octave-jumping as intensity rises.
  if (intensity > 0.12) {
    const busy = intensity > 0.5;
    if (inBar % 4 === 0 || (busy && inBar % 4 === 2) || inBar === 14) {
      const up = busy && inBar % 8 === 6 ? 12 : 0;
      out.push({ voice: 'bass', midi: triad[0] - 24 + up, len: busy ? 1 : 2, vel: 0.8 });
    }
  }

  // Drums.
  if (intensity > 0.3) {
    if (m.drums === 'kit') {
      if (inBar % 4 === 0 || (intensity > 0.7 && inBar === 10)) out.push({ voice: 'kick', midi: 0, len: 1, vel: 1 });
      if (intensity > 0.5 && inBar % 8 === 4) out.push({ voice: 'snare', midi: 0, len: 1, vel: 0.9 });
      if (inBar % 2 === 0 || intensity > 0.75) out.push({ voice: 'hat', midi: 0, len: 1, vel: inBar % 4 === 2 ? 0.8 : 0.45 });
    } else if (m.drums === 'tabla') {
      // Keherwa-like: dha ge na ti na ka dhi na, as low and high toms.
      const bols = [1, 0, 2, 0, 2, 2, 0, 2, 1, 0, 2, 0, 2, 1, 2, 0];
      const b = bols[inBar];
      if (b === 1) out.push({ voice: 'tom', midi: m.root - 12, len: 2, vel: 0.9 });
      if (b === 2 && (intensity > 0.5 || inBar % 4 === 2)) out.push({ voice: 'tom', midi: m.root + 12, len: 1, vel: 0.55 });
      if (intensity > 0.7 && inBar % 2 === 1) out.push({ voice: 'hat', midi: 0, len: 1, vel: 0.3 });
    } else {
      if (inBar === 0 || inBar === 8 || (intensity > 0.6 && inBar === 11)) out.push({ voice: 'kick', midi: 0, len: 1, vel: 0.7 });
      if (intensity > 0.55 && (inBar === 4 || inBar === 12)) out.push({ voice: 'snare', midi: 0, len: 1, vel: 0.45 });
      if (inBar % 4 === 2) out.push({ voice: 'hat', midi: 0, len: 1, vel: 0.35 });
    }
  }

  // Lead: a melody made up fresh every phrase, chord tones on the strong beats, scale steps between.
  if (intensity > 0.55) {
    const r = rand(seed, phrase * 64 + inPhrase * 16 + inBar, 1);
    const strong = inBar % 4 === 0;
    const plays = strong ? r < 0.85 : inBar % 2 === 0 ? r < 0.45 : r < 0.12;
    // The last bar of the phrase breathes.
    if (plays && !(inPhrase === 3 && inBar > 8)) {
      const contour = Math.round(3 * Math.sin((phrase * 7 + bar * 2 + inBar / 4) * 0.9));
      const d = strong ? chord + 2 * Math.floor(rand(seed, phrase, bar * 16 + inBar) * 3) : chord + contour + 7;
      const len = strong ? 3 : inBar % 2 === 0 ? 2 : 1;
      out.push({ voice: 'lead', midi: degree(m, d) + (strong ? 12 : 0), len, vel: strong ? 0.85 : 0.6 });
    }
  }

  // Arpeggio: flat out only, up and down the chord in sixteenths.
  if (intensity > 0.8) {
    const order = [0, 1, 2, 3, 2, 1];
    const i = order[inBar % order.length];
    out.push({ voice: 'arp', midi: (i === 3 ? triad[0] + 12 : triad[i]) + 24, len: 1, vel: 0.5 });
  }
  return out;
}

const hz = (midi: number) => 440 * 2 ** ((midi - 69) / 12);

export class DriveMusic {
  private ctx: AudioContext | null = null;
  private out: GainNode | null = null;
  private filter: BiquadFilterNode | null = null;
  private noise: AudioBuffer | null = null;
  private timer = 0;
  private step = 0;
  private nextAt = 0;
  private playing = false;
  private volume = 0.4;
  private mood = 0;
  /// Mood waiting for the next bar line.
  private pendingMood = -1;
  private intensity = 0;
  private targetIntensity = 0;
  private seed = 1;
  private ducked = false;
  /// A mood picked on the tape deck, held whatever the biome; -1 follows the road.
  private locked = -1;

  /// Use `ctx` (shared with the menu sounds). Safe to call more than once.
  attach(ctx: AudioContext | null) {
    if (!ctx || this.ctx) return;
    this.ctx = ctx;
    this.filter = ctx.createBiquadFilter();
    this.filter.type = 'lowpass';
    this.filter.frequency.value = 1200;
    this.filter.Q.value = 0.7;
    this.out = ctx.createGain();
    this.out.gain.value = 0;
    this.filter.connect(this.out);
    this.out.connect(safeOut(ctx));
    const len = Math.floor(ctx.sampleRate * 0.5);
    this.noise = ctx.createBuffer(1, len, ctx.sampleRate);
    const d = this.noise.getChannelData(0);
    for (let i = 0; i < len; i++) d[i] = Math.random() * 2 - 1;
    if (this.playing) this.startLoop();
  }

  setVolume(v: number) {
    this.volume = Math.max(0, Math.min(1, v));
    if (this.playing) this.fade(this.level(), 0.3);
  }

  /// Start a run's music (fresh melodies from `seed`), in the mood of `biome`.
  start(seed: number, biome: number) {
    this.seed = seed >>> 0 || 1;
    this.mood = this.locked >= 0 ? this.locked : this.clampMood(biome);
    this.pendingMood = -1;
    this.step = 0;
    this.intensity = this.targetIntensity = 0;
    this.playing = true;
    this.ducked = false;
    if (this.ctx) this.startLoop();
  }

  /// Hold one mood whatever the biome (a tape track), or -1 to follow the road again.
  lockMood(m: number) {
    this.locked = m >= 0 && m < MOODS.length ? m : -1;
    if (this.locked >= 0 && this.locked !== this.mood) this.pendingMood = this.locked;
  }

  /// Carry on from where `stop` left off (the tape's play after pause).
  resume() {
    if (this.playing) return;
    this.playing = true;
    if (this.ctx) this.startLoop();
  }

  get isPlaying() { return this.playing; }

  stop() {
    if (!this.playing) return;
    this.playing = false;
    this.fade(0, 0.8);
    clearInterval(this.timer);
    this.timer = 0;
  }

  /// Quieter while paused or in a menu over the road.
  duck(on: boolean) {
    if (on === this.ducked) return;
    this.ducked = on;
    if (this.playing) this.fade(this.level(), 0.4);
  }

  /// Feed the drive: speed in km/h and the biome index the car is in.
  update(kmh: number, biome: number) {
    this.targetIntensity = intensityFor(kmh);
    const b = this.locked >= 0 ? this.locked : this.clampMood(biome);
    if (b !== this.mood) this.pendingMood = b;
  }

  get moodIndex() { return this.mood; }

  /// A title moment: louder by `gain` over `rise` s, held, then back to the usual level, all on ramps (never a
  /// jump). The filter opens a little with it. Skipped while ducked or stopped.
  swell(gain: number, rise: number, hold: number, fall: number) {
    const ctx = this.ctx;
    if (!ctx || !this.out || !this.playing || this.ducked) return;
    const g = this.out.gain, now = ctx.currentTime, base = this.level();
    g.cancelScheduledValues(now);
    g.setValueAtTime(g.value, now);
    g.linearRampToValueAtTime(base * Math.min(gain, 1.6), now + rise);
    g.setValueAtTime(base * Math.min(gain, 1.6), now + rise + hold);
    g.linearRampToValueAtTime(base, now + rise + hold + fall);
    this.targetIntensity = Math.max(this.targetIntensity, 0.55);
  }

  private clampMood(b: number) { return b >= 0 && b < MOODS.length ? b : 0; }

  private level() { return (this.ducked ? 0.05 : 0.2) * this.volume; }

  private fade(to: number, s: number) {
    const ctx = this.ctx;
    if (!ctx || !this.out) return;
    const g = this.out.gain;
    g.cancelScheduledValues(ctx.currentTime);
    g.setValueAtTime(g.value, ctx.currentTime);
    g.linearRampToValueAtTime(to, ctx.currentTime + s);
  }

  private startLoop() {
    const ctx = this.ctx!;
    this.fade(this.level(), 2.0);
    if (this.timer) return;
    this.nextAt = ctx.currentTime + 0.1;
    this.timer = window.setInterval(() => {
      if (ctx.state !== 'running' || this.volume === 0) { this.nextAt = ctx.currentTime + 0.05; return; }
      while (this.nextAt < ctx.currentTime + 0.25) this.tick();
    }, 60);
  }

  private tick() {
    // Intensity eases towards the speed's (about a bar to catch up), so a lift never makes the music stutter.
    this.intensity += (this.targetIntensity - this.intensity) * 0.06;
    const inBar = this.step % BAR;
    if (inBar === 0 && this.pendingMood >= 0) {
      this.mood = this.pendingMood;
      this.pendingMood = -1;
      // Restart the phrase so the new key starts on its home chord.
      this.step = 0;
      this.play({ voice: 'crash', midi: 0, len: 8, vel: 0.7 }, this.nextAt);
    }
    const m = MOODS[this.mood];
    const t = this.nextAt + (this.step % 2 === 1 ? m.swing * STEP : 0);
    for (const n of notesAt(this.step, m, this.intensity, this.seed)) this.play(n, t);
    if (this.filter && this.ctx) {
      this.filter.frequency.setTargetAtTime(900 + 5200 * this.intensity ** 1.5, this.nextAt, 0.4);
    }
    this.step++;
    this.nextAt += STEP;
  }

  private play(n: Note, t: number) {
    const ctx = this.ctx!;
    const len = n.len * STEP;
    const g = ctx.createGain();
    g.connect(this.filter!);
    const osc = (type: OscillatorType, freq: number, detune = 0) => {
      const o = ctx.createOscillator();
      o.type = type;
      o.frequency.value = freq;
      o.detune.value = detune;
      o.connect(g);
      o.start(t);
      o.stop(t + len + 0.1);
      return o;
    };
    const noise = (filterType: BiquadFilterType, freq: number, dur: number) => {
      const src = ctx.createBufferSource();
      src.buffer = this.noise;
      const f = ctx.createBiquadFilter();
      f.type = filterType;
      f.frequency.value = freq;
      src.connect(f).connect(g);
      src.start(t);
      src.stop(t + dur);
    };
    const env = (peak: number, attack: number, dur: number) => {
      g.gain.setValueAtTime(0.0001, t);
      g.gain.linearRampToValueAtTime(peak, t + attack);
      g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
    };
    const v = n.vel;
    switch (n.voice) {
      case 'pad':
        osc('sawtooth', hz(n.midi), -8);
        osc('sawtooth', hz(n.midi), 8);
        g.gain.setValueAtTime(0, t);
        g.gain.linearRampToValueAtTime(0.035 * v, t + 0.5);
        g.gain.setValueAtTime(0.035 * v, t + len - 0.3);
        g.gain.linearRampToValueAtTime(0, t + len);
        break;
      case 'drone':
        osc('sawtooth', hz(n.midi), -4);
        osc('triangle', hz(n.midi + 12), 3);
        g.gain.setValueAtTime(0, t);
        g.gain.linearRampToValueAtTime(0.03 * v, t + 1.5);
        g.gain.setValueAtTime(0.03 * v, t + len - 1);
        g.gain.linearRampToValueAtTime(0, t + len);
        break;
      case 'bass':
        osc('square', hz(n.midi));
        osc('triangle', hz(n.midi));
        env(0.13 * v, 0.005, len + 0.05);
        break;
      case 'lead': {
        const o = osc(MOODS[this.mood].lead, hz(n.midi));
        // A little vibrato on held notes.
        if (n.len >= 2) {
          const lfo = ctx.createOscillator();
          const depth = ctx.createGain();
          lfo.frequency.value = 5.5;
          depth.gain.value = 6;
          lfo.connect(depth).connect(o.detune);
          lfo.start(t + 0.12);
          lfo.stop(t + len + 0.1);
        }
        env(0.075 * v, 0.01, len * 0.95 + 0.05);
        break;
      }
      case 'arp':
        osc('square', hz(n.midi));
        env(0.04 * v, 0.003, len * 0.8);
        break;
      case 'kick': {
        const o = osc('sine', 150);
        o.frequency.setValueAtTime(150, t);
        o.frequency.exponentialRampToValueAtTime(42, t + 0.12);
        env(0.5 * v, 0.002, 0.22);
        break;
      }
      case 'tom': {
        const f = hz(n.midi);
        const o = osc('sine', f * 1.5);
        o.frequency.setValueAtTime(f * 1.5, t);
        o.frequency.exponentialRampToValueAtTime(f, t + 0.06);
        env(0.32 * v, 0.002, n.len > 1 ? 0.35 : 0.12);
        break;
      }
      case 'snare':
        noise('bandpass', 1800, 0.18);
        osc('triangle', 190);
        env(0.22 * v, 0.002, 0.16);
        break;
      case 'hat':
        noise('highpass', 7500, 0.05);
        env(0.09 * v, 0.001, 0.045);
        break;
      case 'crash':
        noise('highpass', 4500, 1.4);
        env(0.12 * v, 0.003, 1.3);
        break;
    }
  }
}
