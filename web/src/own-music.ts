// Your own music on the night drive. Spotify's developer rules forbid using its music in a game, so the game
// plays music files you load from your own device instead (kept in this browser, in IndexedDB, until you clear
// them), or stays out of the way of a music app playing beside it ("play beside another app": no game music and a
// quieter engine). The playlist logic is pure, so the tests can check it without audio.

import { upcoming } from './player.ts';

export interface Track { readonly id: number; readonly name: string }

/// A song's name for the screen, from its file name: no extension, separators as spaces, at most 48 characters.
export function songName(file: string): string {
  const base = file.replace(/\.[a-z0-9]{1,5}$/i, '').replace(/[_]+/g, ' ').replace(/\s+/g, ' ').trim();
  return base.length > 48 ? `${base.slice(0, 47)}…` : base || 'Untitled';
}

/// A shuffled play order for `n` songs, the same for the same seed (Fisher-Yates with a small hash).
export function shuffled(n: number, seed: number): number[] {
  const order = Array.from({ length: n }, (_, i) => i);
  let h = seed >>> 0 || 1;
  for (let i = n - 1; i > 0; i--) {
    h = Math.imul(h ^ (h >>> 15), 0x2c1b3c6d) >>> 0;
    h = (h ^ (h >>> 12)) >>> 0;
    const j = h % (i + 1);
    [order[i], order[j]] = [order[j], order[i]];
  }
  return order;
}

/// The engine's loudness when a music app plays beside the game: down to 60%, so the music sits on top.
export const BESIDE_ENGINE = 0.6;

/// How loud the music plays: the chosen volume, lowered while paused or on a menu over the drive.
export function musicLevel(volume: number, paused: boolean): number {
  return Math.max(0, Math.min(1, volume)) * (paused ? 0.4 : 1);
}

// ---------- Storage (IndexedDB) ----------

const DB = 'apex-music';
const DB_VERSION = 2;
const LEGACY_STORE = 'songs';
const META_STORE = 'meta';
const BLOB_STORE = 'blobs';

function open(): Promise<IDBDatabase> {
  return new Promise((ok, fail) => {
    const req = indexedDB.open(DB, DB_VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      const tx = req.transaction!;
      const meta = db.objectStoreNames.contains(META_STORE)
        ? tx.objectStore(META_STORE)
        : db.createObjectStore(META_STORE, { keyPath: 'id', autoIncrement: true });
      const blobs = db.objectStoreNames.contains(BLOB_STORE)
        ? tx.objectStore(BLOB_STORE)
        : db.createObjectStore(BLOB_STORE, { keyPath: 'id' });
      if (db.objectStoreNames.contains(LEGACY_STORE)) {
        const curReq = tx.objectStore(LEGACY_STORE).openCursor();
        curReq.onsuccess = () => {
          const cursor = curReq.result;
          if (cursor) {
            const row = cursor.value as { id?: number; name: string; blob?: Blob };
            const id = row.id ?? (cursor.key as number);
            meta.put({ id, name: row.name });
            if (row.blob !== undefined) blobs.put({ id, blob: row.blob });
            cursor.continue();
          } else {
            db.deleteObjectStore(LEGACY_STORE);
          }
        };
      }
    };
    req.onsuccess = () => ok(req.result);
    req.onerror = () => fail(req.error);
  });
}

function done(tx: IDBTransaction): Promise<void> {
  return new Promise((ok, fail) => {
    tx.oncomplete = () => ok();
    tx.onerror = () => fail(tx.error);
    tx.onabort = () => fail(tx.error);
  });
}

/// The player: a playlist of songs kept in this browser, played through one audio element.
export class OwnMusic {
  tracks: Track[] = [];
  private order: number[] = [];
  private at = -1;
  private audio: HTMLAudioElement | null = null;
  private url = '';
  private volume = 0.7;
  private paused = false;
  playing = false;
  /// Called with the song's name whenever a new song starts.
  onSong: (name: string) => void = () => {};

  /// Read the playlist kept in this browser.
  async load(): Promise<void> {
    try {
      const db = await open();
      try {
        const tx = db.transaction(META_STORE, 'readonly');
        const req = tx.objectStore(META_STORE).getAll();
        await done(tx);
        this.tracks = (req.result as { id: number; name: string }[]).map((r) => ({ id: r.id, name: r.name }));
      } finally {
        db.close();
      }
    } catch (e) {
      console.warn('could not read your music:', e);
    }
  }

  /// Add music files to the playlist (kept in this browser).
  async add(files: FileList | File[]): Promise<number> {
    const list = Array.from(files).filter((f) => f.type.startsWith('audio/') || /\.(mp3|m4a|aac|ogg|oga|opus|wav|flac|webm)$/i.test(f.name));
    if (!list.length) return 0;
    const db = await open();
    const added: Track[] = [];
    try {
      const tx = db.transaction([META_STORE, BLOB_STORE], 'readwrite');
      const meta = tx.objectStore(META_STORE);
      const blobs = tx.objectStore(BLOB_STORE);
      for (const f of list) {
        const name = songName(f.name);
        const req = meta.add({ name });
        req.onsuccess = () => {
          const id = req.result as number;
          blobs.put({ id, blob: f });
          added.push({ id, name });
        };
      }
      await done(tx);
    } finally {
      db.close();
    }
    this.tracks.push(...added);
    this.order = [];
    return list.length;
  }

  /// Remove every song from this browser.
  async clear(): Promise<void> {
    this.stop();
    const db = await open();
    try {
      const tx = db.transaction([META_STORE, BLOB_STORE], 'readwrite');
      tx.objectStore(META_STORE).clear();
      tx.objectStore(BLOB_STORE).clear();
      await done(tx);
    } finally {
      db.close();
    }
    this.tracks = [];
    this.order = [];
  }

  setVolume(v: number) {
    this.volume = v;
    this.apply();
  }

  setPaused(p: boolean) {
    this.paused = p;
    this.apply();
  }

  private apply() {
    if (this.audio) this.audio.volume = musicLevel(this.volume, this.paused);
  }

  /// Start the playlist (shuffled for `seed`), or carry on if it is playing.
  start(seed: number) {
    if (!this.tracks.length || this.playing) return;
    this.order = shuffled(this.tracks.length, seed);
    this.at = -1;
    this.playing = true;
    void this.next();
  }

  /// Play the next song.
  async next(): Promise<void> {
    if (!this.tracks.length) return;
    if (this.order.length !== this.tracks.length) this.order = shuffled(this.tracks.length, Date.now());
    this.at = (this.at + 1) % this.order.length;
    const t = this.tracks[this.order[this.at]];
    try {
      const db = await open();
      let blob: Blob | undefined;
      try {
        const tx = db.transaction(BLOB_STORE, 'readonly');
        const req = tx.objectStore(BLOB_STORE).get(t.id);
        await done(tx);
        blob = (req.result as { blob?: Blob } | undefined)?.blob;
      } finally {
        db.close();
      }
      if (!blob || !this.playing) return;
      if (!this.audio) {
        this.audio = new Audio();
        this.audio.onended = () => { if (this.playing) void this.next(); };
      }
      if (this.url) URL.revokeObjectURL(this.url);
      this.url = URL.createObjectURL(blob);
      this.audio.src = this.url;
      this.apply();
      await this.audio.play();
      this.onSong(t.name);
    } catch (e) {
      console.warn('could not play a song:', e);
    }
  }

  /// Music on or off. Off keeps the place, so on again carries on with the same song.
  toggle(seed: number) {
    if (this.playing) this.stop();
    else if (this.audio?.src && this.order.length === this.tracks.length && this.at >= 0) {
      this.playing = true;
      this.apply();
      void this.audio.play().catch(() => {});
    } else this.start(seed);
  }

  /// The song playing now, if any.
  get now(): Track | null {
    return this.at >= 0 && this.order.length === this.tracks.length ? this.tracks[this.order[this.at]] ?? null : null;
  }

  /// The songs coming up after this one, with their place in the play order for `pick`.
  queue(n: number): { at: number; track: Track }[] {
    if (this.order.length !== this.tracks.length) return [];
    return upcoming(this.at, this.order.length, n).map((i) => ({ at: i, track: this.tracks[this.order[i]] }));
  }

  /// Play the song at place `i` in the play order now.
  pick(i: number, seed: number) {
    if (!this.tracks.length) return;
    if (this.order.length !== this.tracks.length) this.order = shuffled(this.tracks.length, seed);
    const n = this.order.length;
    this.at = (((i - 1) % n) + n) % n;
    this.playing = true;
    void this.next();
  }

  /// Back to the song before this one.
  prev(seed: number) {
    this.pick(this.at - 1, seed);
  }

  /// For tests: is a song playing, and how loud.
  status(): { playing: boolean; volume: number; time: number } {
    return { playing: !!this.audio && !this.audio.paused, volume: this.audio?.volume ?? 0, time: this.audio?.currentTime ?? 0 };
  }

  stop() {
    this.playing = false;
    this.audio?.pause();
  }
}
