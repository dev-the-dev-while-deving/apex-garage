// Online racing, the browser side: the WebSocket to the room on the server, and the other players' cars.
// Rooms are friends-only, by link (#room=CODE); players pick a nickname, no accounts. The server referees the race
// by replaying our inputs (see server/src/index.ts), so all we send is the packed input of every tick. Cars collide:
// the server steps everyone together and, when cars touch, sends each a push for a past tick, which our physics
// worker replays (winding back to that tick), so our car stays exactly where the server's copy is.

export interface RoomPlayer { id: number; name: string; car: string; build: string; racing: boolean }
export interface RoomState {
  host: number;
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

/// The game server's address, set at build time (APEX_SERVER), or `?server=` for testing against a local server.
declare const __APEX_SERVER__: string;
export function serverUrl(): string {
  const q = new URLSearchParams(location.search).get('server');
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

export class OnlineRoom {
  me = 0;
  room: RoomState | null = null;
  board: Board = {};
  order: Standing[] = [];
  private ws: WebSocket | null = null;
  private snaps = new Map<number, Snap[]>();

  onRoom: (r: RoomState) => void = () => {};
  /// The race starts in `inMs`; `grid` is the player ids in starting-grid order.
  onGo: (inMs: number, grid: number[]) => void = () => {};
  /// Our car touched another after `tick` ticks: apply this push there (see `SimCore::kick`).
  onKick: (tick: number, k: number[]) => void = () => {};
  onLap: (m: { id: number; name: string; lap: number; time: number; valid: boolean; finished: boolean }) => void = () => {};
  onResults: (order: Standing[]) => void = () => {};
  onBoard: (b: Board) => void = () => {};
  onError: (msg: string) => void = () => {};
  onClose: () => void = () => {};
  /// The server's copy of our own car at a tick, to check it matches ours.
  onSelf: (tick: number, x: number, y: number) => void = () => {};

  constructor(readonly code: string) {}

  get connected() { return this.ws?.readyState === WebSocket.OPEN; }
  get isHost() { return this.room?.host === this.me; }

  connect(join: { name: string; vehicle: string; build: string; track: string; trackName: string; mode: string; laps: number }) {
    const base = serverUrl().replace(/^http/, 'ws');
    const ws = new WebSocket(`${base}/room/${this.code}`);
    this.ws = ws;
    ws.onopen = () => this.send({ t: 'join', ...join });
    ws.onclose = () => { if (this.ws === ws) { this.ws = null; this.onClose(); } };
    ws.onerror = () => this.onError("Couldn't reach the game server.");
    ws.onmessage = (e) => this.message(JSON.parse(e.data));
  }

  leave() {
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.snaps.clear();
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
        this.onRoom(this.room);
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
      case 'board': this.board = m.top ?? {}; this.onBoard(this.board); break;
      case 'err': this.onError(m.msg); break;
    }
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
      out.push(...p, ...paintFor(id));
    }
    return new Float32Array(out);
  }
}
