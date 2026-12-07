// Online racing, the browser side: the WebSocket to the room on the server, and the other players' cars.
// Rooms are friends-only, by link (#room=CODE); players pick a nickname, no accounts. The server referees the race
// by replaying our inputs (see server/src/index.ts), so all we send is the packed input of every tick. Cars collide:
// the server steps everyone together and, when cars touch, sends each a push for a past tick, which our physics
// worker replays (winding back to that tick), so our car stays exactly where the server's copy is.
// Rooms can also be public: they are listed for anyone, and "find a race" picks the one closest to your skill
// rating. Ratings are Elo, kept by the server against an id this browser makes up, or against the player's account
// when they are signed in (account.ts); a signed-in player's join carries their account token, so nobody else can
// race under their rating. Rooms can be limited to a performance class (classes.ts), measured by the server.
// Ghosts of laps the server counted can be shared: the fastest few on each track are kept for anyone to race.

import { testServer } from './server-url.ts';
import { diagnose } from './notice.ts';
import { ClockSync, RemoteCarView, localEpoch, TICK_S } from './netcode.ts';

export interface RoomPlayer { id: number; name: string; car: string; build: string; racing: boolean; rating: number | null; cls?: string; pi?: number | null }
export interface RoomState {
  host: number;
  code: string;
  public: boolean;
  /// The fastest class allowed ('' for any car).
  classCap?: string;
  /// The server's fingerprint of the track layout (its leaderboard and ghosts are filed under it).
  trackKey: string;
  phase: 'lobby' | 'countdown' | 'race' | 'results';
  track: string;
  trackName: string;
  mode: string;
  laps: number;
  players: RoomPlayer[];
}
export interface Standing { id: number; name: string; car: string; finish: number | null; laps: number; best: number | null }
export interface BoardEntry { name: string; car: string; build: string; time: number }
export type Board = Partial<Record<string, BoardEntry[]>>;
export interface SharedGhost { name: string; build: string; car: string; time: number }
export type Ghosts = Partial<Record<string, SharedGhost[]>>;
export interface PublicRoom { code: string; trackName: string; mode: string; laps: number; players: number; rating: number; phase: string; classCap?: string }
export interface MyRating { rating: number; races: number; before?: number }

/// This browser's player id (32 hex digits), made once and kept: the server files your rating under it.
export function playerId(): string {
  try {
    const known = localStorage.getItem('apex.pid');
    if (known && /^[0-9a-f]{32}$/.test(known)) return known;
    const id = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');
    localStorage.setItem('apex.pid', id);
    return id;
  } catch {
    return '';
  }
}

async function getJson<T>(path: string): Promise<T> {
  let r: Response;
  try {
    r = await fetch(`${serverUrl()}${path}`);
  } catch (e) {
    void diagnose(serverUrl());
    throw e;
  }
  if (!r.ok) {
    const body = (await r.clone().json().catch(() => ({}))) as Record<string, unknown>;
    if (r.status >= 500 || body.status === 'limit') void diagnose(serverUrl(), r.status, body);
    throw new Error(`the server answered ${r.status}`);
  }
  return (await r.json()) as T;
}

/// The public rooms in a mode (all modes when empty).
export const publicRooms = (mode = '') => getJson<PublicRoom[]>(`/rooms${mode ? `?mode=${mode}` : ''}`);
/// The public room closest to `rating` in `mode`, or `null` when you should open one.
export const findMatch = (mode: string, rating: number, cls = '') =>
  getJson<{ code: string | null }>(`/match?mode=${encodeURIComponent(mode)}&rating=${Math.round(rating)}&class=${encodeURIComponent(cls)}`).then((r) => r.code);
export const myRating = () => getJson<MyRating>(`/rating?pid=${playerId()}`);
/// A shared ghost's samples (`i` 0 is the fastest in that mode).
export const sharedGhost = (trackKey: string, mode: string, i: number) =>
  getJson<SharedGhost & { samples: number[][] }>(`/ghost/${trackKey}?mode=${encodeURIComponent(mode)}&i=${i}`);

/// The game server's address, set at build time (APEX_SERVER), or `?server=` for testing against a local server.
declare const __APEX_SERVER__: string;
export function serverUrl(): string {
  const q = testServer(new URLSearchParams(location.search).get('server'), location.hostname);
  return (q || (typeof __APEX_SERVER__ === 'string' ? __APEX_SERVER__ : '')).replace(/\/$/, '');
}


export function newRoomCode(): string {
  const abc = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
  return Array.from(crypto.getRandomValues(new Uint8Array(6)), (b) => abc[b % abc.length]).join('');
}

/// Paint for each player, picked from their id so everyone sees the same colours.
const PAINTS: [number, number, number][] = [
  [0.2, 0.45, 0.95], [0.95, 0.75, 0.15], [0.2, 0.75, 0.35], [0.9, 0.9, 0.92],
  [0.6, 0.3, 0.85], [0.95, 0.45, 0.1], [0.1, 0.75, 0.8], [0.15, 0.15, 0.17],
];
export const paintFor = (id: number) => PAINTS[id % PAINTS.length];

/// Without a live pose from a car (see netcode.ts), it is drawn from the server's snapshots this far in the past,
/// so there are always two to blend between.
const DELAY_MS = 150;
/// A car's live pose counts while it is this fresh, ms; after that its server snapshots are drawn instead.
const LIVE_MS = 1000;
/// How often the clock is checked against the server's, ms (and a few quick pings on joining and at the start).
const PING_EVERY_MS = 2000;

interface Snap { at: number; pose: number[] }

/// How a car looks: paint (RGB, 0 to 1) and the renderer's livery JSON ('' for plain paint).
export interface CarLookMsg { paint: [number, number, number]; livery: string }
/// Another player's car as they built it, so everyone draws it the same.
export interface RemoteCar { vehicle: string; look: CarLookMsg }

export class OnlineRoom {
  me = 0;
  room: RoomState | null = null;
  board: Board = {};
  ghosts: Ghosts = {};
  order: Standing[] = [];
  private ws: WebSocket | null = null;
  private snaps = new Map<number, Snap[]>();
  /// Each player's car as they built it, by player id.
  cars = new Map<number, RemoteCar>();

  onRoom: (r: RoomState) => void = () => {};
  /// The race starts at `startEpoch` (our shared clock, see netcode.ts's localEpoch); `grid` is the player ids in
  /// starting-grid order.
  onGo: (startEpoch: number, grid: number[]) => void = () => {};
  /// A better reading of the server's clock moved the race start to `startEpoch`.
  onClock: (startEpoch: number) => void = () => {};
  /// Our car touched another after `tick` ticks: apply this push there (see `SimCore::kick`).
  onKick: (tick: number, k: number[]) => void = () => {};
  onLap: (m: { id: number; name: string; lap: number; time: number; valid: boolean; finished: boolean }) => void = () => {};
  onResults: (order: Standing[]) => void = () => {};
  onBoard: (b: Board) => void = () => {};
  onRating: (r: MyRating) => void = () => {};
  /// The server kept the ghost of our lap of `time` among the track's fastest.
  onGhostKept: (time: number) => void = () => {};
  onError: (msg: string) => void = () => {};
  onClose: () => void = () => {};
  /// The server's copy of our own car at a tick, to check it matches ours.
  onSelf: (tick: number, x: number, y: number) => void = () => {};

  /// The server's clock, as measured from here.
  readonly clock = new ClockSync();
  /// The race's start on the server's clock (ms), or 0 before a race.
  private startAt = 0;
  /// The race start on our clock we last told the game about.
  private startSaid = 0;
  private views = new Map<number, RemoteCarView>();
  private lastFrame = 0;
  private pinger: ReturnType<typeof setInterval> | null = null;

  constructor(readonly code: string) {}

  /// When the race starts (or started) on our shared clock, by the latest reading of the server's; 0 before a race.
  get startEpoch() { return this.startAt ? this.clock.toLocal(this.startAt) : 0; }

  /// The round trip to the server, ms (0 until measured).
  get ping() { return Math.round(this.clock.ping); }

  /// The race clock now, in ticks (fractional), by the server's clock; 0 before a race.
  raceTick(local = localEpoch()): number {
    return this.startAt ? (this.clock.toServer(local) - this.startAt) / (TICK_S * 1000) : 0;
  }

  private pingNow() { this.send({ t: 'ping', c: localEpoch() }); }

  /// A few pings in a row, for a quick first reading.
  private pingBurst() {
    for (let i = 0; i < 4; i++) setTimeout(() => this.pingNow(), i * 150);
  }

  get connected() { return this.ws?.readyState === WebSocket.OPEN; }
  get isHost() { return this.room?.host === this.me; }

  connect(join: { name: string; vehicle: string; look: CarLookMsg; build: string; track: string; trackName: string; mode: string; laps: number; public: boolean; classCap: string; token: string | null; custom: boolean }) {
    const base = serverUrl().replace(/^http/, 'ws');
    const ws = new WebSocket(`${base}/room/${this.code}`);
    this.ws = ws;
    // A car with the player's own parts races unrated: no browser id, no account.
    ws.onopen = () => this.send({ t: 'join', pid: join.custom ? '' : playerId(), ...join, token: join.custom ? null : join.token });
    ws.onclose = () => { if (this.ws === ws) { this.ws = null; this.stopPings(); this.onClose(); } };
    ws.onerror = () => this.onError("Couldn't reach the game server.");
    ws.onmessage = (e) => {
      let msg: unknown;
      try {
        msg = JSON.parse(String(e.data));
      } catch (err) {
        console.warn('ignoring malformed server message:', err);
        return;
      }
      if (msg && typeof msg === 'object') this.message(msg);
    };
  }

  leave() {
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.stopPings();
    this.snaps.clear();
    this.views.clear();
    this.cars.clear();
  }

  private stopPings() {
    if (this.pinger) clearInterval(this.pinger);
    this.pinger = null;
  }

  send(m: unknown) {
    if (this.connected) this.ws!.send(JSON.stringify(m));
  }

  private message(m: any) {
    switch (m.t) {
      case 'you':
        this.me = m.id;
        this.pingBurst();
        this.stopPings();
        this.pinger = setInterval(() => this.pingNow(), PING_EVERY_MS);
        break;
      case 'pong': {
        this.clock.add(Number(m.c), Number(m.s), localEpoch());
        if (this.startAt && this.room?.phase !== 'lobby') {
          const start = this.clock.toLocal(this.startAt);
          if (Math.abs(start - this.startSaid) > 2) { this.startSaid = start; this.onClock(start); }
        }
        break;
      }
      case 'room':
        this.room = m as RoomState;
        if (m.phase === 'lobby') { this.snaps.clear(); this.views.clear(); this.startAt = 0; }
        for (const id of [...this.cars.keys()]) if (!this.room.players.some((p) => p.id === id)) this.cars.delete(id);
        this.onRoom(this.room);
        break;
      case 'car':
        if (typeof m.id === 'number' && typeof m.vehicle === 'string' && m.look) {
          this.cars.set(m.id, { vehicle: m.vehicle, look: { paint: m.look.paint, livery: String(m.look.livery ?? '') } });
        }
        break;
      case 'go': {
        // The server's start time when it sends one and we have read its clock; else its countdown from now.
        const at = Number(m.at);
        this.startAt = Number.isFinite(at) && at > 0 && this.clock.ready ? at : this.clock.toServer(localEpoch()) + Number(m.in);
        this.startSaid = this.clock.toLocal(this.startAt);
        this.snaps.clear();
        this.views.clear();
        this.pingBurst();
        this.onGo(this.startSaid, Array.isArray(m.grid) ? m.grid : []);
        break;
      }
      case 'pose': {
        // Another car's latest pose, passed straight on by the server.
        if (typeof m.id !== 'number' || m.id === this.me || !Array.isArray(m.p)) break;
        const view = this.views.get(m.id) ?? new RemoteCarView();
        this.views.set(m.id, view);
        view.update(Number(m.k), m.p.map(Number), this.raceTick(), performance.now());
        break;
      }
      case 'kick': this.onKick(Number(m.tick), m.k); break;
      case 'cars': {
        const now = performance.now();
        const c = m.c as number[];
        for (let i = 0; i + 13 <= c.length; i += 13) {
          const id = c[i];
          if (id === this.me) { this.onSelf(c[i + 1], c[i + 2], c[i + 3]); continue; }
          const list = this.snaps.get(id) ?? [];
          list.push({ at: now, pose: c.slice(i + 2, i + 9) });
          if (list.length > 8) list.shift();
          this.snaps.set(id, list);
        }
        this.order = m.order;
        break;
      }
      case 'lap': this.onLap(m); break;
      case 'results': this.order = m.order; this.onResults(m.order); break;
      case 'board': this.board = m.top ?? {}; this.ghosts = m.ghosts ?? {}; this.onBoard(this.board); break;
      case 'rating': this.onRating({ rating: m.rating, races: m.races, before: m.before }); break;
      case 'ghost-kept': this.onGhostKept(m.time); break;
      case 'err': this.onError(m.msg); break;
    }
  }

  /// The paint player `id` chose (a colour picked from their id until we know it).
  paintOf(id: number): [number, number, number] {
    const paint = this.cars.get(id)?.look.paint;
    return Array.isArray(paint) && paint.length === 3 ? paint : paintFor(id);
  }

  /// The players whose cars `others` gives, in the same order.
  othersIds(): number[] {
    const ids = [...this.snaps].filter(([, list]) => list.length).map(([id]) => id);
    for (const [id, v] of this.views) if (v.known && !ids.includes(id)) ids.push(id);
    return ids;
  }

  /// The other cars for the renderer at time `now` (performance.now()): `[x, y, z, qx, qy, qz, qw, r, g, b]` each.
  /// Cars that send their pose are drawn where they are on the race clock now; the rest from the server's copy.
  others(now: number): Float32Array {
    const dt = this.lastFrame ? Math.min(0.1, (now - this.lastFrame) / 1000) : 0;
    this.lastFrame = now;
    const tick = this.raceTick(performance.timeOrigin + now);
    const out: number[] = [];
    for (const id of this.othersIds()) {
      const view = this.views.get(id);
      const p = view?.known && now - view.heardAt < LIVE_MS ? view.frame(tick, dt) : this.fromSnaps(id, now);
      if (p) out.push(...p, ...this.paintOf(id));
    }
    return new Float32Array(out);
  }

  /// A car from the server's snapshots, `DELAY_MS` in the past.
  private fromSnaps(id: number, now: number): number[] | null {
    const list = this.snaps.get(id);
    if (!list?.length) return null;
    const t = now - DELAY_MS;
    let a = list[0], b = list[list.length - 1];
    for (let i = 0; i + 1 < list.length; i++) {
      if (list[i].at <= t && list[i + 1].at >= t) { a = list[i]; b = list[i + 1]; break; }
    }
    const k = b.at > a.at ? Math.min(1, Math.max(0, (t - a.at) / (b.at - a.at))) : 1;
    const p = a.pose.map((v, j) => v + (b.pose[j] - v) * k);
    // Blending quaternions linearly is fine over 100 ms; keep the same hemisphere first.
    if (a.pose[3] * b.pose[3] + a.pose[4] * b.pose[4] + a.pose[5] * b.pose[5] + a.pose[6] * b.pose[6] < 0) {
      for (let j = 3; j < 7; j++) p[j] = b.pose[j];
    }
    return p;
  }
}
