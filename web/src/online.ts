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

/// Remote cars are drawn this far in the past, so there are always two snapshots to blend between.
const DELAY_MS = 150;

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
  /// The race starts in `inMs`; `grid` is the player ids in starting-grid order.
  onGo: (inMs: number, grid: number[]) => void = () => {};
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

  constructor(readonly code: string) {}

  get connected() { return this.ws?.readyState === WebSocket.OPEN; }
  get isHost() { return this.room?.host === this.me; }

  connect(join: { name: string; vehicle: string; look: CarLookMsg; build: string; track: string; trackName: string; mode: string; laps: number; public: boolean; classCap: string; token: string | null; custom: boolean }) {
    const base = serverUrl().replace(/^http/, 'ws');
    const ws = new WebSocket(`${base}/room/${this.code}`);
    this.ws = ws;
    // A car with the player's own parts races unrated: no browser id, no account.
    ws.onopen = () => this.send({ t: 'join', pid: join.custom ? '' : playerId(), ...join, token: join.custom ? null : join.token });
    ws.onclose = () => { if (this.ws === ws) { this.ws = null; this.onClose(); } };
    ws.onerror = () => this.onError("Couldn't reach the game server.");
    ws.onmessage = (e) => this.message(JSON.parse(e.data));
  }

  leave() {
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.snaps.clear();
    this.cars.clear();
  }

  send(m: unknown) {
    if (this.connected) this.ws!.send(JSON.stringify(m));
  }

  private message(m: any) {
    switch (m.t) {
      case 'you': this.me = m.id; break;
      case 'room':
        this.room = m as RoomState;
        if (m.phase === 'lobby') this.snaps.clear();
        for (const id of [...this.cars.keys()]) if (!this.room.players.some((p) => p.id === id)) this.cars.delete(id);
        this.onRoom(this.room);
        break;
      case 'car':
        if (typeof m.id === 'number' && typeof m.vehicle === 'string' && m.look) {
          this.cars.set(m.id, { vehicle: m.vehicle, look: { paint: m.look.paint, livery: String(m.look.livery ?? '') } });
        }
        break;
      case 'go': this.onGo(m.in, Array.isArray(m.grid) ? m.grid : []); break;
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
    return [...this.snaps].filter(([, list]) => list.length).map(([id]) => id);
  }

  /// The other cars for the renderer at time `now`: `[x, y, z, qx, qy, qz, qw, r, g, b]` each.
  others(now: number): Float32Array {
    const t = now - DELAY_MS;
    const out: number[] = [];
    for (const [id, list] of this.snaps) {
      if (!list.length) continue;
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
      out.push(...p, ...this.paintOf(id));
    }
    return new Float32Array(out);
  }
}
