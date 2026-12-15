// Live radio on the night drive: music streamed from Audius, an open music platform whose API terms and Open Music
// License let apps and games stream its artists' tracks (artists can opt out, and those tracks never come back from
// the API). Each station is an Audius genre's trending chart this week, so it changes as artists post new music.
// Spotify forbids games and SomaFM forbids third-party apps, so neither is used. Every song fades in and plays
// through the menu sound's safety limiter, and its title and artist are shown with a link back to Audius.
// The station and track picking is pure, so the tests can check it without the network or audio.

import { safeOut } from './limiter.ts';
import { upcoming } from './player.ts';

export const RADIO_APP = 'apex-garage';
const API = 'https://api.audius.co/v1';

/// A station: an Audius genre chart, or (with `playlist`) one of your own Audius playlists.
export interface Station { readonly id: string; readonly name: string; readonly genre: string; readonly playlist?: string }

/// The stations in Settings > Sound: Audius genres that suit a night drive.
export const STATIONS: readonly Station[] = [
  { id: 'electronic', name: 'ELECTRONIC', genre: 'Electronic' },
  { id: 'lofi', name: 'LO-FI', genre: 'Lo-Fi' },
  { id: 'house', name: 'HOUSE', genre: 'House' },
  { id: 'techno', name: 'TECHNO', genre: 'Techno' },
  { id: 'dnb', name: 'DRUM & BASS', genre: 'Drum & Bass' },
  { id: 'hiphop', name: 'HIP-HOP', genre: 'Hip-Hop/Rap' },
  { id: 'ambient', name: 'AMBIENT', genre: 'Ambient' },
  { id: 'rock', name: 'ROCK', genre: 'Rock' },
];

// ---------- Your own Audius playlists ----------
// Make playlists at audius.co (free account, browser or phone app), type your Audius name in the game, and each
// public playlist becomes a station that plays in your order.

let mine: Station[] = [];

/// The playlists loaded for your Audius name, as stations ("pl:" + the playlist's id).
export function setPlaylists(list: readonly { id: string; name: string }[]) {
  mine = list
    .filter((p) => typeof p?.id === 'string' && /^[A-Za-z0-9]{1,16}$/.test(p.id) && typeof p.name === 'string')
    .map((p) => ({ id: `pl:${p.id}`, name: p.name.trim().slice(0, 40) || 'PLAYLIST', genre: '', playlist: p.id }));
}
export function playlists(): readonly Station[] {
  return mine;
}

/// An Audius name from what was typed: "@name", "name" or a profile link. '' when it can't be one.
export function handleFrom(input: string): string {
  let t = input.trim();
  const m = t.match(/^(?:https?:\/\/)?(?:www\.)?audius\.co\/([^/?#]+)/i);
  if (m) t = m[1];
  t = t.replace(/^@/, '');
  return /^[A-Za-z0-9_.]{1,40}$/.test(t) ? t : '';
}

/// The public playlists and albums in a `/users/{id}/playlists` answer.
export function parsePlaylists(data: unknown): { id: string; name: string }[] {
  const list = Array.isArray((data as { data?: unknown })?.data) ? (data as { data: Record<string, unknown>[] }).data : [];
  const out: { id: string; name: string }[] = [];
  for (const p of list) {
    if (typeof p?.id !== 'string' || typeof p.playlist_name !== 'string') continue;
    if (p.is_private === true || p.is_delete === true || p.is_stream_gated === true) continue;
    if (typeof p.track_count === 'number' && p.track_count < 1) continue;
    out.push({ id: p.id, name: p.playlist_name });
  }
  return out;
}

/// Find an Audius account by name and read its public playlists.
export async function loadPlaylists(handle: string): Promise<{ id: string; name: string }[]> {
  const who = await fetch(`${API}/users/handle/${encodeURIComponent(handle)}?app_name=${RADIO_APP}`);
  if (who.status === 404) throw new Error('no such Audius name');
  if (!who.ok) throw new Error(`user ${who.status}`);
  const id = ((await who.json()) as { data?: { id?: unknown } })?.data?.id;
  if (typeof id !== 'string') throw new Error('no such Audius name');
  const res = await fetch(`${API}/users/${encodeURIComponent(id)}/playlists?app_name=${RADIO_APP}&limit=50`);
  if (!res.ok) throw new Error(`playlists ${res.status}`);
  return parsePlaylists(await res.json());
}

export function station(id: string): Station | null {
  return STATIONS.find((s) => s.id === id) ?? mine.find((s) => s.id === id) ?? null;
}

/// The songs a station plays: this week's trending tracks in its genre, or your playlist in its order.
export function chartUrl(s: Station): string {
  if (s.playlist) return `${API}/playlists/${encodeURIComponent(s.playlist)}/tracks?app_name=${RADIO_APP}`;
  return `${API}/tracks/trending?app_name=${RADIO_APP}&time=week&genre=${encodeURIComponent(s.genre)}`;
}

/// A track's audio. The API answers with a redirect to one of its content nodes.
export function streamUrl(id: string): string {
  return `${API}/tracks/${encodeURIComponent(id)}/stream?app_name=${RADIO_APP}`;
}

export interface RadioTrack { readonly id: string; readonly title: string; readonly artist: string; readonly link: string }

interface ApiTrack {
  id?: unknown; title?: unknown; duration?: unknown; permalink?: unknown;
  is_streamable?: unknown; is_stream_gated?: unknown; is_delete?: unknown; is_available?: unknown;
  access?: { stream?: unknown } | null; user?: { name?: unknown; handle?: unknown } | null;
}

/// The songs a chart can play: free to stream, not deleted, longer than 30 seconds and under fifteen minutes.
export function playable(data: unknown): RadioTrack[] {
  const list = Array.isArray((data as { data?: unknown })?.data) ? (data as { data: ApiTrack[] }).data : [];
  const out: RadioTrack[] = [];
  for (const t of list) {
    if (typeof t?.id !== 'string' || typeof t.title !== 'string') continue;
    if (t.is_streamable === false || t.is_stream_gated === true || t.is_delete === true || t.is_available === false) continue;
    if (t.access && t.access.stream === false) continue;
    const d = typeof t.duration === 'number' ? t.duration : 0;
    if (d < 30 || d > 900) continue;
    const artist = typeof t.user?.name === 'string' && t.user.name ? t.user.name : typeof t.user?.handle === 'string' ? t.user.handle : 'Unknown artist';
    const link = typeof t.permalink === 'string' && t.permalink.startsWith('/') ? `https://audius.co${t.permalink}` : 'https://audius.co';
    out.push({ id: t.id, title: t.title.trim().slice(0, 64), artist: artist.trim().slice(0, 40), link });
  }
  return out;
}

/// The words on screen when a song starts.
export function credit(t: RadioTrack): string {
  return `${t.title} · ${t.artist}`;
}

/// Seconds a song takes to fade in, and to fade out when skipped or stopped.
export const FADE_IN = 2.5;
export const FADE_OUT = 0.6;

/// The player: one audio element, faded in and limited through the shared audio context when there is one.
export class LiveRadio {
  private st: Station | null = null;
  private list: RadioTrack[] = [];
  private at = -1;
  private audio: HTMLAudioElement | null = null;
  private gain: GainNode | null = null;
  private ctx: AudioContext | null = null;
  private volume = 0.7;
  private paused = false;
  private fails = 0;
  private fadeTimer = 0;
  playing = false;
  now: RadioTrack | null = null;
  /// Called when a new song starts, and with null when nothing can play.
  onSong: (t: RadioTrack | null) => void = () => {};

  /// The audio context to play through (the menu sound's, unlocked by a click).
  attach(ctx: AudioContext | null) {
    if (ctx && ctx !== this.ctx && !this.audio) this.ctx = ctx;
  }

  setVolume(v: number) {
    this.volume = Math.max(0, Math.min(1, v));
    this.apply(0.2);
  }

  setPaused(p: boolean) {
    this.paused = p;
    this.apply(0.3);
  }

  private level(): number {
    return this.volume * (this.paused ? 0.4 : 1);
  }

  /// Move the loudness to where it should be over `secs`, from silence when `fromZero`.
  private apply(secs: number, fromZero = false) {
    const a = this.audio;
    if (!a) return;
    const target = this.level();
    if (this.gain && this.ctx) {
      const g = this.gain.gain;
      const t = this.ctx.currentTime;
      g.cancelScheduledValues(t);
      g.setValueAtTime(fromZero ? 0 : g.value, t);
      g.linearRampToValueAtTime(target, t + secs);
      return;
    }
    // No audio context: fade the element itself.
    clearInterval(this.fadeTimer);
    const from = fromZero ? 0 : a.volume;
    const start = performance.now();
    a.volume = from;
    this.fadeTimer = window.setInterval(() => {
      const k = Math.min(1, (performance.now() - start) / (secs * 1000));
      a.volume = from + (target - from) * k;
      if (k >= 1) clearInterval(this.fadeTimer);
    }, 50);
  }

  private silence() {
    clearInterval(this.fadeTimer);
    if (this.gain && this.ctx) {
      this.gain.gain.cancelScheduledValues(this.ctx.currentTime);
      this.gain.gain.setValueAtTime(0, this.ctx.currentTime);
    } else if (this.audio) this.audio.volume = 0;
  }

  private element(): HTMLAudioElement {
    if (this.audio) return this.audio;
    const a = new Audio();
    a.crossOrigin = 'anonymous';
    a.preload = 'auto';
    a.onended = () => { if (this.playing) void this.next(); };
    a.onerror = () => { if (this.playing) this.skipAfterError(); };
    if (this.ctx) {
      try {
        const src = this.ctx.createMediaElementSource(a);
        this.gain = this.ctx.createGain();
        this.gain.gain.value = 0;
        src.connect(this.gain).connect(safeOut(this.ctx));
      } catch (e) {
        console.warn('radio plays without the limiter:', e);
        this.gain = null;
      }
    }
    this.audio = a;
    return a;
  }

  private skipAfterError() {
    this.fails++;
    if (this.fails >= 4) {
      this.stop();
      this.onSong(null);
      return;
    }
    void this.next();
  }

  /// Tune to a station and start playing, or carry on if it already is.
  async start(id: string): Promise<void> {
    const s = station(id);
    if (!s) return;
    if (this.playing && this.st?.id === s.id) return;
    this.st = s;
    this.playing = true;
    this.fails = 0;
    try {
      const res = await fetch(chartUrl(s), { headers: { Accept: 'application/json' } });
      if (!res.ok) throw new Error(`chart ${res.status}`);
      const list = playable(await res.json());
      if (!this.playing || this.st !== s) return;
      if (!list.length) throw new Error('no playable songs');
      // A chart starts somewhere new each night; your playlist starts at the top, in your order.
      this.list = list;
      this.at = s.playlist ? -1 : Math.floor(Math.random() * list.length) - 1;
      await this.next();
    } catch (e) {
      console.warn('radio could not tune in:', e);
      if (this.st === s) {
        this.playing = false;
        this.onSong(null);
      }
    }
  }

  /// Play the next song on the chart.
  async next(): Promise<void> {
    if (!this.list.length || !this.playing) return;
    this.at = (this.at + 1) % this.list.length;
    const t = this.list[this.at];
    const a = this.element();
    if (!a.paused) {
      this.apply(FADE_OUT);
      await new Promise((ok) => setTimeout(ok, FADE_OUT * 1000));
      if (!this.playing) return;
    }
    a.src = streamUrl(t.id);
    this.silence();
    try {
      if (this.ctx?.state === 'suspended') await this.ctx.resume();
      await a.play();
      this.apply(FADE_IN, true);
      this.fails = 0;
      this.now = t;
      this.onSong(t);
    } catch (e) {
      if (!this.playing) return;
      console.warn('radio could not play a song:', e);
      this.skipAfterError();
    }
  }

  /// Radio on (at `id`) or off. Off keeps the chart and place, so on again carries on with the same song.
  toggle(id: string) {
    if (this.playing) this.stop();
    else if (this.audio?.src && this.list.length && this.st?.id === id) {
      this.playing = true;
      this.fails = 0;
      void this.audio.play().then(() => this.apply(FADE_IN, true), () => this.skipAfterError());
    } else void this.start(id);
  }

  /// The songs coming up after this one, in order, with their place on the chart for `pick`.
  queue(n: number): { at: number; track: RadioTrack }[] {
    return upcoming(this.at, this.list.length, n).map((i) => ({ at: i, track: this.list[i] }));
  }

  /// Play the chart's song at `i` now.
  pick(i: number) {
    if (!this.list.length) return;
    this.at = (((i - 1) % this.list.length) + this.list.length) % this.list.length;
    this.playing = true;
    void this.next();
  }

  /// Back to the song before this one.
  prev() {
    this.pick(this.at - 1);
  }

  /// The station tuned in, '' for none.
  get stationId(): string {
    return this.st?.id ?? '';
  }

  /// For tests: is a song playing, its loudness and how far in.
  status(): { playing: boolean; station: string; title: string; time: number; gain: number } {
    return {
      playing: !!this.audio && !this.audio.paused,
      station: this.st?.id ?? '',
      title: this.now ? credit(this.now) : '',
      time: this.audio?.currentTime ?? 0,
      gain: this.gain ? this.gain.gain.value : this.audio?.volume ?? 0,
    };
  }

  stop() {
    this.playing = false;
    const a = this.audio;
    if (!a || a.paused) return;
    this.apply(FADE_OUT);
    setTimeout(() => { if (!this.playing) a.pause(); }, FADE_OUT * 1000);
  }
}
