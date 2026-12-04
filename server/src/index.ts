// The online racing server (Cloudflare Workers + Durable Objects).
//
// /room/<code>  WebSocket. One Room object per code runs the lobby and the race. The Rust referee (crates/online,
//               compiled to WebAssembly) replays every player's inputs through the game's own physics, so lap times
//               and results come from here, not from the browsers.
// Leaderboards: one Board object per track layout keeps the best referee-verified laps, per mode.
//
// Messages are JSON. From a player: join, setup (host), start (host), in (inputs), lobby (host).
// To players: you, room, go, cars, lap, results, board, err. See web/src/online.ts for the other side.

import { DurableObject } from 'cloudflare:workers';
import { initSync, RaceReferee, track_key } from '../pkg/apex_online.js';
// Wrangler turns .wasm imports into a compiled WebAssembly.Module.
import wasm from '../pkg/apex_online_bg.wasm';

initSync({ module: wasm as unknown as WebAssembly.Module });

interface Env {
  ROOM: DurableObjectNamespace;
  BOARD: DurableObjectNamespace;
}

const TICK_MS = 10;
const COUNTDOWN_MS = 3000;
/// After the first player finishes, the others get this long.
const FINISH_GRACE_MS = 60_000;
const MAX_RACE_MS = 20 * 60_000;
const RESULTS_MS = 15_000;
const MAX_MESSAGE = 256 * 1024;

const cors = { 'access-control-allow-origin': '*' };

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    const m = url.pathname.match(/^\/room\/([A-Za-z0-9]{4,12})$/);
    if (m) {
      if (req.headers.get('upgrade') !== 'websocket') return new Response('expected a WebSocket', { status: 426, headers: cors });
      return env.ROOM.get(env.ROOM.idFromName(m[1].toUpperCase())).fetch(req);
    }
    if (url.pathname === '/') return new Response('Apex Garage online server', { headers: cors });
    return new Response('not found', { status: 404, headers: cors });
  },
};

type Phase = 'lobby' | 'countdown' | 'race' | 'results';

interface Player {
  id: number;
  ws: WebSocket;
  name: string;
  car: string;
  build: string;
  vehicle: string;
  /// In the current race (false: joined during it, or their car was refused; they watch).
  racing: boolean;
}

/// Room settings the host chooses.
interface Setup {
  track: string;
  trackName: string;
  mode: string;
  laps: number;
}

function clean(name: unknown): string {
  const s = String(name ?? '').replace(/[^\p{L}\p{N} _.-]/gu, '').trim().slice(0, 16);
  return s || 'DRIVER';
}

export class Room extends DurableObject<Env> {
  private players: Player[] = [];
  private nextId = 1;
  private host = 0;
  private phase: Phase = 'lobby';
  private setup: Setup = { track: '', trackName: 'Garage Test Loop', mode: 'fun', laps: 3 };
  private trackKey = '';
  private referee: RaceReferee | null = null;
  private startAt = 0;
  private firstFinish = 0;
  private timer: ReturnType<typeof setInterval> | null = null;
  private board: unknown = null;

  async fetch(_req: Request): Promise<Response> {
    const pair = new WebSocketPair();
    const [client, server] = [pair[0], pair[1]];
    server.accept();
    const id = this.nextId++;
    server.addEventListener('message', (e) => {
      try {
        const text = typeof e.data === 'string' ? e.data : '';
        if (text.length > MAX_MESSAGE) throw new Error('message too large');
        this.onMessage(id, server, JSON.parse(text));
      } catch (err) {
        send(server, { t: 'err', msg: err instanceof Error ? err.message : String(err) });
      }
    });
    const gone = () => this.leave(id);
    server.addEventListener('close', gone);
    server.addEventListener('error', gone);
    return new Response(null, { status: 101, webSocket: client });
  }

  private onMessage(id: number, ws: WebSocket, m: any) {
    const p = this.players.find((q) => q.id === id);
    if (!p) {
      if (m.t === 'join') this.join(id, ws, m);
      return;
    }
    switch (m.t) {
      case 'setup':
        if (id !== this.host || this.phase !== 'lobby') return;
        this.configure({
          track: String(m.track ?? ''),
          trackName: String(m.trackName ?? 'Track').slice(0, 40),
          mode: ['fun', 'realistic', 'sandbox'].includes(m.mode) ? m.mode : 'fun',
          laps: Math.max(1, Math.min(20, Math.floor(Number(m.laps) || 3))),
        });
        break;
      case 'start':
        if (id === this.host && this.phase === 'lobby') this.countdown();
        break;
      case 'lobby':
        if (id === this.host && this.phase === 'results') this.toLobby();
        break;
      case 'in':
        this.inputs(p, m);
        break;
    }
  }

  private join(id: number, ws: WebSocket, m: any) {
    if (this.players.length >= 8) throw new Error('the room is full (8 players)');
    const p: Player = { id, ws, name: clean(m.name), car: '', build: String(m.build ?? 'stock').slice(0, 40), vehicle: String(m.vehicle ?? ''), racing: false };
    if (this.players.length === 0) {
      // The first player opens the room with their track and mode.
      this.host = id;
      this.configure({
        track: String(m.track ?? ''),
        trackName: String(m.trackName ?? 'Garage Test Loop').slice(0, 40),
        mode: ['fun', 'realistic', 'sandbox'].includes(m.mode) ? m.mode : 'fun',
        laps: Math.max(1, Math.min(20, Math.floor(Number(m.laps) || 3))),
      });
    }
    if (this.phase === 'lobby') {
      p.car = this.referee!.join(id, p.name, p.vehicle);
      p.racing = true;
    }
    this.players.push(p);
    send(ws, { t: 'you', id });
    this.broadcastRoom();
    if (this.board) send(ws, { t: 'board', top: this.board });
  }

  private leave(id: number) {
    const was = this.players.length;
    this.players = this.players.filter((p) => p.id !== id);
    if (this.players.length === was) return;
    this.referee?.leave(id);
    if (this.players.length === 0) {
      this.stopTimer();
      this.phase = 'lobby';
      this.referee?.free();
      this.referee = null;
      return;
    }
    if (this.host === id) this.host = this.players[0].id;
    this.broadcastRoom();
    if (this.phase === 'race' && this.referee?.all_finished()) this.finish();
  }

  /// New settings: a fresh referee for the lobby, with every player's car checked against it.
  private configure(s: Setup) {
    const ref = new RaceReferee(s.track, s.mode, s.laps); // throws on a broken track
    this.referee?.free();
    this.referee = ref;
    this.setup = s;
    this.trackKey = track_key(s.track);
    for (const p of this.players) this.enter(p);
    void this.loadBoard();
  }

  private enter(p: Player) {
    try {
      p.car = this.referee!.join(p.id, p.name, p.vehicle);
      p.racing = true;
    } catch (e) {
      p.racing = false;
      send(p.ws, { t: 'err', msg: `Your car can't race here: ${e instanceof Error ? e.message : e}` });
    }
  }

  private countdown() {
    if (!this.players.some((p) => p.racing)) return;
    this.referee!.start();
    this.phase = 'countdown';
    this.startAt = Date.now() + COUNTDOWN_MS;
    this.firstFinish = 0;
    // Grid order: each browser starts its car in the same place the referee does.
    this.broadcast({ t: 'go', in: COUNTDOWN_MS, grid: Array.from(this.referee!.grid()) });
    this.broadcastRoom();
    this.stopTimer();
    this.timer = setInterval(() => this.tick(), 100);
  }

  /// Ten times a second during a race: send everyone the cars and the order, and end the race when it's time.
  private tick() {
    const now = Date.now();
    if (this.phase === 'countdown' && now >= this.startAt) {
      this.phase = 'race';
      this.broadcastRoom();
    }
    if (this.phase !== 'race' || !this.referee) return;
    this.broadcast({ t: 'cars', c: Array.from(this.referee.snapshot()), order: JSON.parse(this.referee.standings_json()) });
    const late = this.firstFinish && now - this.firstFinish > FINISH_GRACE_MS;
    if (late || now - this.startAt > MAX_RACE_MS) this.finish();
  }

  private inputs(p: Player, m: any) {
    if (this.phase !== 'race' && this.phase !== 'countdown') return;
    if (!p.racing || !this.referee) return;
    const from = Number(m.from);
    const list = Array.isArray(m.i) ? m.i.slice(0, 500).map((v: unknown) => Number(v) >>> 0) : [];
    // Nobody can drive faster than the clock: allow half a second of slack for jittery connections.
    const maxTick = Math.max(0, Math.floor((Date.now() - this.startAt) / TICK_MS) + 50);
    // The referee steps every car together as far as everyone's inputs allow, so these inputs can complete other
    // players' laps too, and contacts push cars: each pushed player's browser replays the push (see online.ts).
    const out = JSON.parse(this.referee.inputs(p.id, from, Uint32Array.from(list), maxTick)) as {
      laps: { id: number; lap: number; time: number; valid: boolean; finished: boolean }[];
      kicks: { id: number; tick: number; k: number[] }[];
    };
    for (const k of out.kicks) {
      const who = this.players.find((q) => q.id === k.id);
      if (who) send(who.ws, { t: 'kick', tick: k.tick, k: k.k });
    }
    const laps = out.laps;
    for (const l of laps) {
      const who = this.players.find((q) => q.id === l.id);
      if (!who) continue;
      this.broadcast({ t: 'lap', id: who.id, name: who.name, lap: l.lap, time: l.time, valid: l.valid, finished: l.finished });
      if (l.valid) void this.record(who, l.time);
      if (l.finished && !this.firstFinish) this.firstFinish = Date.now();
    }
    if (laps.some((l) => l.finished) && this.referee.all_finished()) this.finish();
  }

  private finish() {
    if (this.phase !== 'race' || !this.referee) return;
    this.phase = 'results';
    this.stopTimer();
    this.broadcast({ t: 'results', order: JSON.parse(this.referee.standings_json()) });
    this.broadcastRoom();
    setTimeout(() => { if (this.phase === 'results') this.toLobby(); }, RESULTS_MS);
  }

  private toLobby() {
    this.phase = 'lobby';
    // A fresh referee, so players who joined during the race are in the next one.
    this.configure(this.setup);
    this.broadcastRoom();
  }

  private stopTimer() {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }

  private boardStub() {
    return this.env.BOARD.get(this.env.BOARD.idFromName(this.trackKey));
  }

  private async loadBoard() {
    try {
      const r = await this.boardStub().fetch('https://board/');
      this.board = await r.json();
      this.broadcast({ t: 'board', top: this.board });
    } catch { /* leaderboards are optional */ }
  }

  private async record(p: Player, time: number) {
    try {
      const r = await this.boardStub().fetch('https://board/', {
        method: 'POST',
        body: JSON.stringify({ name: p.name, car: p.car, build: p.build, mode: this.setup.mode, time }),
      });
      this.board = await r.json();
      this.broadcast({ t: 'board', top: this.board });
    } catch { /* leaderboards are optional */ }
  }

  private broadcastRoom() {
    this.broadcast({
      t: 'room',
      host: this.host,
      phase: this.phase,
      track: this.setup.track,
      trackName: this.setup.trackName,
      mode: this.setup.mode,
      laps: this.setup.laps,
      players: this.players.map((p) => ({ id: p.id, name: p.name, car: p.car, build: p.build, racing: p.racing })),
    });
  }

  private broadcast(m: unknown) {
    const text = JSON.stringify(m);
    for (const p of this.players) {
      try { p.ws.send(text); } catch { /* closing */ }
    }
  }
}

function send(ws: WebSocket, m: unknown) {
  try { ws.send(JSON.stringify(m)); } catch { /* closing */ }
}

interface Entry { name: string; car: string; build: string; time: number; at: number }
const KEEP = 20;

/// The best referee-verified laps on one track layout, per mode. Only Room objects write here.
export class Board extends DurableObject<Env> {
  async fetch(req: Request): Promise<Response> {
    const top = (await this.ctx.storage.get<Record<string, Entry[]>>('top')) ?? {};
    if (req.method === 'POST') {
      const b = (await req.json()) as { name: string; car: string; build: string; mode: string; time: number };
      if (!['fun', 'realistic', 'sandbox'].includes(b.mode) || !(b.time > 0)) return Response.json(top);
      const list = top[b.mode] ?? [];
      // One entry per driver and build: keep their best.
      const same = list.find((e) => e.name === b.name && e.build === b.build);
      if (same) {
        if (b.time >= same.time) return Response.json(top);
        same.time = b.time; same.car = b.car; same.at = Date.now();
      } else {
        list.push({ name: b.name, car: b.car, build: b.build, time: b.time, at: Date.now() });
      }
      list.sort((x, y) => x.time - y.time);
      top[b.mode] = list.slice(0, KEEP);
      await this.ctx.storage.put('top', top);
    }
    return Response.json(top);
  }
}
