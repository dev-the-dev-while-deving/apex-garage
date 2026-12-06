// Menu sound: short synthesised UI blips and a generative music loop for the menus, all made with Web Audio
// oscillators so nothing is downloaded. The music fades out when driving starts, so the engine has the stage.

import { safeOut } from './limiter.ts';

const BPM = 92;
const STEP = 60 / BPM / 4; // a sixteenth note, s
const STEPS_PER_BAR = 16;

/// A minor, four bars: Am, F, C, G. Each chord as MIDI notes, root first.
const CHORDS: readonly number[][] = [
  [57, 60, 64],
  [53, 57, 60],
  [48, 52, 55],
  [55, 59, 62],
];
/// The arpeggio's order through the chord (index into the chord, +12 for the octave above), per sixteenth.
const ARP = [0, 1, 2, 13, 2, 1, 0, 1, 12, 1, 2, 13, 14, 2, 1, 2];

export interface Note {
  voice: 'pad' | 'bass' | 'arp';
  midi: number;
  /// Length, in sixteenths.
  len: number;
}

/// What plays on sixteenth `step` of the loop (it repeats every 4 bars). Pure, for tests.
export function notesAt(step: number): Note[] {
  const s = ((step % (STEPS_PER_BAR * 4)) + STEPS_PER_BAR * 4) % (STEPS_PER_BAR * 4);
  const bar = Math.floor(s / STEPS_PER_BAR);
  const inBar = s % STEPS_PER_BAR;
  const chord = CHORDS[bar];
  const out: Note[] = [];
  if (inBar === 0) for (const m of chord) out.push({ voice: 'pad', midi: m, len: STEPS_PER_BAR });
  if (inBar % 4 === 0 || inBar === 6 || inBar === 14) out.push({ voice: 'bass', midi: chord[0] - 24, len: 2 });
  // The arpeggio sits out the first bar of each loop, then plays eighths and a few sixteenths.
  if (bar > 0 && (inBar % 2 === 0 || inBar === 11 || inBar === 15)) {
    const a = ARP[inBar];
    out.push({ voice: 'arp', midi: chord[a % 12] + (a >= 12 ? 12 : 0) + 12, len: 1 });
  }
  return out;
}

const hz = (midi: number) => 440 * 2 ** ((midi - 69) / 12);

export class MenuAudio {
  private ctx: AudioContext | null = null;
  private sfx: GainNode | null = null;
  private music: GainNode | null = null;
  private filter: BiquadFilterNode | null = null;
  private timer = 0;
  private step = 0;
  private nextAt = 0;
  private playing = false;
  private musicVolume = 0.4;
  private sfxOn = true;

  /// Browsers only allow sound after a gesture: call from the first click or key press.
  unlock() {
    if (this.ctx) { void this.ctx.resume(); return; }
    const Ctx = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctx) return;
    const ctx = new Ctx();
    this.ctx = ctx;
    this.sfx = ctx.createGain();
    this.sfx.gain.value = 0.25;
    this.sfx.connect(safeOut(ctx));
    this.filter = ctx.createBiquadFilter();
    this.filter.type = 'lowpass';
    this.filter.frequency.value = 2400;
    this.music = ctx.createGain();
    this.music.gain.value = 0;
    this.filter.connect(this.music);
    this.music.connect(safeOut(ctx));
    if (this.playing) this.startLoop();
  }

  /// The audio context, once a gesture has unlocked sound (shared with the endless music).
  get context(): AudioContext | null { return this.ctx; }

  setMusicVolume(v: number) {
    this.musicVolume = Math.max(0, Math.min(1, v));
    if (this.playing) this.fade(this.target(), 0.2);
  }

  setSfx(on: boolean) { this.sfxOn = on; }

  /// Menus on (music fades in) or off (driving: fades out and stops scheduling).
  setMusic(on: boolean) {
    if (on === this.playing) return;
    this.playing = on;
    if (!this.ctx) return;
    if (on) this.startLoop();
    else {
      this.fade(0, 0.8);
      clearInterval(this.timer);
      this.timer = 0;
    }
  }

  /// A short tick for hovering or moving focus.
  hover() { this.blip(1320, 0.03, 0.35, 'square'); }

  /// Confirm: two quick rising notes.
  click() {
    this.blip(880, 0.05, 0.6, 'square');
    this.blip(1320, 0.07, 0.5, 'square', 0.045);
  }

  /// Back or cancel: a falling note.
  back() { this.blip(660, 0.08, 0.5, 'triangle', 0, 440); }

  private blip(freq: number, len: number, level: number, type: OscillatorType, delay = 0, to?: number) {
    const ctx = this.ctx;
    if (!ctx || !this.sfx || !this.sfxOn || ctx.state !== 'running') return;
    const t = ctx.currentTime + delay;
    const o = ctx.createOscillator();
    const g = ctx.createGain();
    o.type = type;
    o.frequency.setValueAtTime(freq, t);
    if (to) o.frequency.exponentialRampToValueAtTime(to, t + len);
    // A 5 ms fade-in: a note that starts at full level clicks.
    g.gain.setValueAtTime(0.0001, t);
    g.gain.linearRampToValueAtTime(level, t + 0.005);
    g.gain.exponentialRampToValueAtTime(0.001, t + len);
    o.connect(g).connect(this.sfx);
    o.start(t);
    o.stop(t + len + 0.02);
  }

  private target() { return 0.18 * this.musicVolume; }

  private fade(to: number, s: number) {
    const ctx = this.ctx;
    if (!ctx || !this.music) return;
    const g = this.music.gain;
    g.cancelScheduledValues(ctx.currentTime);
    g.setValueAtTime(g.value, ctx.currentTime);
    g.linearRampToValueAtTime(to, ctx.currentTime + s);
  }

  private startLoop() {
    const ctx = this.ctx!;
    this.fade(this.target(), 1.5);
    if (this.timer) return;
    this.nextAt = Math.max(this.nextAt, ctx.currentTime + 0.05);
    // Schedule a little ahead on a coarse timer: the audio clock keeps the beat exact.
    this.timer = window.setInterval(() => {
      if (ctx.state !== 'running' || this.musicVolume === 0) { this.nextAt = ctx.currentTime + 0.05; return; }
      while (this.nextAt < ctx.currentTime + 0.3) {
        for (const n of notesAt(this.step)) this.play(n, this.nextAt);
        this.step++;
        this.nextAt += STEP;
      }
    }, 100);
  }

  private play(n: Note, t: number) {
    const ctx = this.ctx!;
    const len = n.len * STEP;
    const g = ctx.createGain();
    g.connect(this.filter!);
    const oscs: OscillatorNode[] = [];
    const osc = (type: OscillatorType, detune = 0) => {
      const o = ctx.createOscillator();
      o.type = type;
      o.frequency.value = hz(n.midi);
      o.detune.value = detune;
      o.connect(g);
      oscs.push(o);
    };
    if (n.voice === 'pad') {
      osc('sawtooth', -7);
      osc('sawtooth', 7);
      g.gain.setValueAtTime(0, t);
      g.gain.linearRampToValueAtTime(0.06, t + 0.4);
      g.gain.setValueAtTime(0.06, t + len - 0.3);
      g.gain.linearRampToValueAtTime(0, t + len);
    } else if (n.voice === 'bass') {
      osc('square');
      g.gain.setValueAtTime(0.0001, t);
      g.gain.linearRampToValueAtTime(0.16, t + 0.005);
      g.gain.exponentialRampToValueAtTime(0.001, t + len);
    } else {
      osc('triangle');
      g.gain.setValueAtTime(0.0001, t);
      g.gain.linearRampToValueAtTime(0.14, t + 0.005);
      g.gain.exponentialRampToValueAtTime(0.001, t + len * 0.9);
    }
    for (const o of oscs) { o.start(t); o.stop(t + len + 0.05); }
  }
}
