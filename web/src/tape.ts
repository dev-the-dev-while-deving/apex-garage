// The endless road's tape deck: a small pixel-art cassette in the HUD's top-right that plays, pauses, skips and
// stops the music.
//
// A tape holds two kinds of track:
//
// - **Generated** tracks are endless mode's live Web Audio score (drive-music.ts). "Road mix" follows the biome;
//   the others hold one mood whatever the road does. They cost no download.
// - **File** tracks are recorded songs, streamed only when they are first played (`preload = 'none'`), so they add
//   nothing to the page load or the WASM bundle. Every one needs a licence that allows use in a game, and a credit
//   line, shown on the tape's label while it plays.
//
// The deck logic (`Tape`) is plain state, tested without audio; `TapeDeck` wires it to the players and the widget.

import { DriveMusic, MOODS } from './drive-music.ts';
import { SWELL, swellAt } from './cinema.ts';

export type Track =
  | { kind: 'gen'; title: string; mood: number }
  | { kind: 'file'; title: string; artist: string; url: string; credit: string; plays: number };

const ABSTRACTION = 'Abstraction';
const CC0 = 'CC0';
/// Recorded songs, played first: all CC0 (public domain), credits in web/music/CREDITS.md. They are short loops, so
/// each plays `plays` times (about two minutes) before the tape moves on. 96 kbps MP3, about 1 MB a song.
export const FILE_TRACKS: readonly Track[] = [
  { kind: 'file', title: 'Ludum Dare 28 08', artist: ABSTRACTION, url: 'music/ld28-08.mp3', credit: CC0, plays: 1 },
  { kind: 'file', title: 'Sketchbook 2024-02-07', artist: ABSTRACTION, url: 'music/sketch-2024-02-07.mp3', credit: CC0, plays: 2 },
  { kind: 'file', title: 'Challenge Accepted', artist: 'DJ CrisP', url: 'music/challenge-accepted.mp3', credit: CC0, plays: 2 },
  { kind: 'file', title: 'Ludum Dare 28 03', artist: ABSTRACTION, url: 'music/ld28-03.mp3', credit: CC0, plays: 1 },
  { kind: 'file', title: 'Sketchbook 2024-08-07', artist: ABSTRACTION, url: 'music/sketch-2024-08-07.mp3', credit: CC0, plays: 2 },
  { kind: 'file', title: 'Ludum Dare 30 08', artist: ABSTRACTION, url: 'music/ld30-08.mp3', credit: CC0, plays: 2 },
  { kind: 'file', title: 'Ludum Dare 28 07', artist: ABSTRACTION, url: 'music/ld28-07.mp3', credit: CC0, plays: 1 },
];

const MOOD_TITLES: Record<string, string> = {
  meadow: 'Meadow Run', forest: 'Under the Pines', desert: 'Heat Haze', alpine: 'Thin Air',
  ghat: 'Ghat Road', pass: 'High Pass', canyon: 'Red Rock',
};

export const GEN_TRACKS: readonly Track[] = [
  { kind: 'gen', title: 'Road Mix', mood: -1 },
  ...MOODS.map((m, i): Track => ({ kind: 'gen', title: MOOD_TITLES[m.name] ?? m.name, mood: i })),
];

export type TapeState = 'play' | 'pause' | 'stop';

/// The deck's buttons, as state. The player follows `state` and `index`.
export class Tape {
  index = 0;
  state: TapeState = 'play';
  readonly tracks: readonly Track[];
  constructor(tracks: readonly Track[]) { this.tracks = tracks; }

  get track(): Track { return this.tracks[this.index]; }

  /// Play/pause. From stop it starts the current track from the top.
  toggle() { this.state = this.state === 'play' ? 'pause' : 'play'; }

  /// Next track (wrapping), and play it.
  next() {
    this.index = (this.index + 1) % this.tracks.length;
    this.state = 'play';
  }

  stop() { this.state = 'stop'; }

  /// Restore a saved deck, ignoring an index past the end (the playlist changed).
  load(saved: { index?: number; stopped?: boolean } | null) {
    if (!saved) return;
    if (typeof saved.index === 'number' && saved.index >= 0 && saved.index < this.tracks.length) this.index = saved.index;
    if (saved.stopped) this.state = 'stop';
  }

  save() { return { index: this.index, stopped: this.state === 'stop' }; }
}

/// The tape plus its players and widget. `music` is endless mode's generated score.
export class TapeDeck {
  readonly tape = new Tape([...FILE_TRACKS, ...GEN_TRACKS]);
  private audio: HTMLAudioElement | null = null;
  private running = false;
  private volume = 0.4;
  private ducked = false;
  private seed = 1;
  private biome = 0;
  /// Plays of the current song still to go after this one.
  private repeats = 0;

  private music: DriveMusic;
  private root: HTMLElement;
  private persist: (s: object) => void;

  constructor(music: DriveMusic, root: HTMLElement, persist: (s: object) => void) {
    this.music = music;
    this.root = root;
    this.persist = persist;
    root.querySelector('[data-tape="toggle"]')?.addEventListener('click', () => this.press('toggle'));
    root.querySelector('[data-tape="next"]')?.addEventListener('click', () => this.press('next'));
    root.querySelector('[data-tape="stop"]')?.addEventListener('click', () => this.press('stop'));
  }

  /// An endless run starts: put the tape in.
  start(seed: number, biome: number, sound: boolean) {
    this.seed = seed;
    this.biome = biome;
    this.running = true;
    this.root.hidden = false;
    if (!sound && this.tape.state === 'play') this.tape.state = 'pause';
    this.apply(true);
  }

  /// The run ends: everything stops, the tape keeps its place.
  eject() {
    this.running = false;
    clearInterval(this.swellTimer);
    this.swellBy = 1;
    this.root.hidden = true;
    this.music.stop();
    this.audio?.pause();
  }

  press(b: 'toggle' | 'next' | 'stop') {
    const before = this.tape.index;
    if (b === 'toggle') this.tape.toggle();
    else if (b === 'next') this.tape.next();
    else this.tape.stop();
    this.persist(this.tape.save());
    if (this.running) this.apply(this.tape.index !== before || b === 'stop');
  }

  setVolume(v: number) {
    this.volume = v;
    this.music.setVolume(v);
    this.level();
  }

  duck(on: boolean) {
    this.ducked = on;
    this.music.duck(on);
    this.level();
  }

  /// Sound switched off in settings.
  mute() {
    if (this.tape.state === 'play') this.tape.state = 'pause';
    if (this.running) this.apply(false);
  }

  /// Feed the drive (speed and biome) to the generated score.
  update(kmh: number, biome: number) {
    this.biome = biome;
    this.music.update(kmh, biome);
  }

  /// A title moment: the music swells for a few seconds (both the generated score and a song).
  swell() {
    if (!this.running || this.ducked) return;
    this.music.swell(SWELL.gain, SWELL.rise, SWELL.hold, SWELL.fall);
    if (!this.audio || this.audio.paused) return;
    // A song's element has no ramps: step its volume along the same curve, 20 times a second.
    const t0 = performance.now();
    clearInterval(this.swellTimer);
    this.swellTimer = window.setInterval(() => {
      const t = (performance.now() - t0) / 1000;
      this.swellBy = swellAt(t);
      this.level();
      if (this.swellBy === 1) clearInterval(this.swellTimer);
    }, 50);
  }

  private swellTimer = 0;
  private swellBy = 1;

  private level() {
    const by = this.ducked ? 1 : this.swellBy;
    if (this.audio) this.audio.volume = Math.min(1, (this.ducked ? 0.15 : 0.7) * this.volume * by);
  }

  /// Make the players match the tape. `fresh`: the track changed or was stopped, so start it from the top.
  private apply(fresh: boolean) {
    const { state, track } = this.tape;
    if (track.kind === 'gen') {
      this.audio?.pause();
      this.music.lockMood(track.mood);
      if (state === 'play') {
        if (fresh || !this.music.isPlaying) {
          if (fresh) this.music.start(this.seed, this.biome);
          else this.music.resume();
        }
      } else this.music.stop();
    } else {
      this.music.stop();
      if (!this.audio) {
        this.audio = new Audio();
        this.audio.preload = 'none';
        // Loop a short song its `plays` times, then on to the next track, like a mixtape.
        this.audio.addEventListener('ended', () => {
          if (this.repeats > 0) { this.repeats--; this.audio!.currentTime = 0; void this.audio!.play().catch(() => {}); }
          else this.press('next');
        });
      }
      if (fresh || this.audio.src !== new URL(track.url, location.href).href) {
        this.audio.src = track.url;
        this.audio.currentTime = 0;
        this.repeats = track.plays - 1;
      }
      this.level();
      if (state === 'play') void this.audio.play().catch(() => {});
      else {
        this.audio.pause();
        // Stop rewinds; pause keeps the place.
        if (state === 'stop') { this.audio.currentTime = 0; this.repeats = track.plays - 1; }
      }
    }
    this.render();
  }

  private render() {
    const { state, track } = this.tape;
    this.root.dataset.state = state;
    const label = this.root.querySelector<HTMLElement>('.tape-title');
    if (label) label.textContent = track.title;
    const credit = this.root.querySelector<HTMLElement>('.tape-credit');
    if (credit) credit.textContent = track.kind === 'file' ? `${track.artist} · ${track.credit}` : 'Live score · follows the road';
    const toggle = this.root.querySelector<HTMLElement>('[data-tape="toggle"]');
    toggle?.setAttribute('aria-label', state === 'play' ? 'Pause music' : 'Play music');
    this.root.setAttribute('aria-label', `Music: ${track.title}, ${state === 'play' ? 'playing' : state === 'pause' ? 'paused' : 'stopped'}`);
  }
}
