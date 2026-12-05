// The online racing server (Cloudflare Workers + Durable Objects).
//
// /room/<code>  WebSocket. One Room object per code runs the lobby and the race. The Rust referee (crates/online,
//               compiled to WebAssembly) replays every player's inputs through the game's own physics, so lap times
//               and results come from here, not from the browsers.
// Leaderboards: one Board object per track layout keeps the best referee-verified laps per mode, and the ghosts of
//               the fastest few, which anyone can download and race (GET /ghost/<track key>?mode=&i=).
// Public rooms: rooms marked public list themselves with the Lobby object; GET /rooms lists them and
//               GET /match?mode=&rating= picks the closest one in skill (or a code for a new public room).
// Ratings:      one Ratings object keeps every player's Elo rating, by the id their browser made up
//               (GET /rating?pid=). Finished races update it. There are no accounts yet, so ratings are per browser.
//
// Messages are JSON. From a player: join, setup (host), start (host), in (inputs), lobby (host), ghost.
// To players: you, room, go, cars, lap, results, rating, board, err. See web/src/online.ts for the other side.

import { DurableObject } from 'cloudflare:workers';
import { initSync, RaceReferee, track_key } from '../pkg/apex_online.js';
// Wrangler turns .wasm imports into a compiled WebAssembly.Module.
import wasm from '../pkg/apex_online_bg.wasm';
import { raceDeltas, pickRoom, isOpen, validPid, checkGhost, START_RATING, type PublicRoom, type GhostLap } from './rank';

initSync({ module: wasm as unknown as WebAssembly.Module });

interface Env {
  ROOM: DurableObjectNamespace;
  BOARD: DurableObjectNamespace;
  LOBBY: DurableObjectNamespace;
  RATINGS: DurableObjectNamespace;
}

const TICK_MS = 10;
const COUNTDOWN_MS = 3000;
/// After the first player finishes, the others get this long.
const FINISH_GRACE_MS = 60_000;
const MAX_RACE_MS = 20 * 60_000;
const RESULTS_MS = 15_000;
const MAX_MESSAGE = 256 * 1024;

const cors = { 'access-control-allow-origin': '*' };
const MODES = ['fun', 'realistic', 'sandbox'];

/// The single Lobby and Ratings objects.
const lobby = (env: Env) => env.LOBBY.get(env.LOBBY.idFromName('public'));
const ratings = (env: Env) => env.RATINGS.get(env.RATINGS.idFromName('global'));

async function withCors(r: Response): Promise<Response> {
  const out = new Response(r.body, r);
  out.headers.set('access-control-allow-origin', '*');
  return out;
}

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    const m = url.pathname.match(/^\/room\/([A-Za-z0-9]{4,12})$/);
    if (m) {
      if (req.headers.get('upgrade') !== 'websocket') return new Response('expected a WebSocket', { status: 426, headers: cors });
      return env.ROOM.get(env.ROOM.idFromName(m[1].toUpperCase())).fetch(req);
    }
    if (req.method !== 'GET') return new Response('not found', { status: 404, headers: cors });
    if (url.pathname === '/rooms' || url.pathname === '/match') {
      return withCors(await lobby(env).fetch(`https://lobby${url.pathname}${url.search}`));
    }
    if (url.pathname === '/rating') {
      return withCors(await ratings(env).fetch(`https://ratings/${url.search}`));
    }
    const g = url.pathname.match(/^\/(ghost|board)\/([0-9a-f]{16})$/);
    if (g) {
      const board = env.BOARD.get(env.BOARD.idFromName(g[2]));
      return withCors(await board.fetch(`https://board/${g[1] === 'ghost' ? 'ghost' : ''}${url.search}`));
    }
    if (url.pathname === '/') return new Response('Apex Garage online server', { headers: cors });
    return new Response('not found', { status: 404, headers: cors });
  },
};

type Phase = 'lobby' | 'countdown' | 'race' | 'results';

interface Player {
  id: number;
  ws: WebSocket;
  /// The id this player's browser keeps, for their rating (empty: unrated).
  pid: string;
  rating: number;
  name: string;
  car: string;
  build: string;
  vehicle: string;
  /// In the current race (false: joined during it, or their car was refused; they watch).
  racing: boolean;
  /// Lap times the referee counted in this race, s (for checking a ghost upload).
  verified: number[];
}

/// Room settings the host chooses.
interface Setup {
  track: string;
  trackName: string;
  mode: string;
  laps: number;
  /// Listed in the public rooms, for anyone to join.
  public: boolean;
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
  private setup: Setup = { track: '', trackName: 'Garage Test Loop', mode: 'fun', laps: 3, public: false };
  private code = '';
  private listedAt = 0;
  private listedAs = '';
  private keepAlive: ReturnType<typeof setInterval> | null = null;
  private ghosts: unknown = null;
  private trackKey = '';
  private referee: RaceReferee | null = null;
  private startAt = 0;
  private firstFinish = 0;
  private timer: ReturnType<typeof setInterval> | null = null;
  private board: unknown = null;

  async fetch(req: Request): Promise<Response> {
    this.code ||= new URL(req.url).pathname.split('/').pop()!.toUpperCase();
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
          mode: MODES.includes(m.mode) ? m.mode : 'fun',
          laps: Math.max(1, Math.min(20, Math.floor(Number(m.laps) || 3))),
          public: m.public === undefined ? this.setup.public : !!m.public,
        });
        this.broadcastRoom();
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
      case 'ghost':
        void this.shareGhost(p, m);
        break;
    }
  }

  private join(id: number, ws: WebSocket, m: any) {
    if (this.players.length >= 8) throw new Error('the room is full (8 players)');
    const pid = validPid(m.pid) && !this.players.some((q) => q.pid === m.pid) ? m.pid : '';
    const p: Player = {
      id, ws, pid, rating: START_RATING, name: clean(m.name), car: '', build: String(m.build ?? 'stock').slice(0, 40),
      vehicle: String(m.vehicle ?? ''), racing: false, verified: [],
    };
    if (this.players.length === 0) {
      // The first player opens the room with their track and mode.
      this.host = id;
      this.configure({
        track: String(m.track ?? ''),
        trackName: String(m.trackName ?? 'Garage Test Loop').slice(0, 40),
        mode: MODES.includes(m.mode) ? m.mode : 'fun',
        laps: Math.max(1, Math.min(20, Math.floor(Number(m.laps) || 3))),
        public: !!m.public,
      });
    }
    if (this.phase === 'lobby') {
      p.car = this.referee!.join(id, p.name, p.vehicle);
      p.racing = true;
    }
    this.players.push(p);
    send(ws, { t: 'you', id });
    this.broadcastRoom();
    if (this.board) send(ws, { t: 'board', top: this.board, ghosts: this.ghosts });
    if (pid) void this.loadRating(p);
  }

  private async loadRating(p: Player) {
    try {
      const r = (await (await ratings(this.env).fetch(`https://ratings/?pid=${p.pid}`)).json()) as { rating: number; races: number };
      p.rating = r.rating;
      send(p.ws, { t: 'rating', rating: r.rating, races: r.races });
      this.broadcastRoom();
    } catch { /* ratings are optional */ }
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
      this.unlist();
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
    for (const p of this.players) p.verified = [];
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
      if (l.valid) {
        who.verified.push(l.time);
        void this.record(who, l.time);
      }
      if (l.finished && !this.firstFinish) this.firstFinish = Date.now();
    }
    if (laps.some((l) => l.finished) && this.referee.all_finished()) this.finish();
  }

  private finish() {
    if (this.phase !== 'race' || !this.referee) return;
    this.phase = 'results';
    this.stopTimer();
    const order = JSON.parse(this.referee.standings_json()) as { id: number; finish: number | null }[];
    this.broadcast({ t: 'results', order });
    this.broadcastRoom();
    void this.rate(order);
    setTimeout(() => { if (this.phase === 'results') this.toLobby(); }, RESULTS_MS);
  }

  private toLobby() {
    this.phase = 'lobby';
    // A fresh referee, so players who joined during the race are in the next one.
    this.configure(this.setup);
    this.broadcastRoom();
  }

  /// Update the ratings of everyone who raced: finishers by place, the rest sharing last.
  private async rate(order: { id: number; finish: number | null }[]) {
    const finishers = order.filter((o) => o.finish !== null).length;
    const field = order
      .map((o, i) => ({ o, i, p: this.players.find((q) => q.id === o.id) }))
      .filter((x) => x.p && x.p.pid && x.p.racing)
      .map(({ o, i, p }) => ({ pid: p!.pid, name: p!.name, place: o.finish !== null ? i + 1 : finishers + 1 }));
    if (field.length < 2) return;
    try {
      const r = await ratings(this.env).fetch('https://ratings/', { method: 'POST', body: JSON.stringify({ results: field }) });
      const out = (await r.json()) as Record<string, { before: number; after: number; races: number }>;
      for (const p of this.players) {
        const c = out[p.pid];
        if (!c) continue;
        p.rating = c.after;
        send(p.ws, { t: 'rating', rating: c.after, before: c.before, races: c.races });
      }
      this.broadcastRoom();
    } catch { /* ratings are optional */ }
  }

  /// A player's ghost of a lap the referee counted: kept with the track's leaderboard if it is among the fastest.
  private async shareGhost(p: Player, m: any) {
    const time = Number(m.time);
    const lap = p.verified.find((t) => Math.abs(t - time) < 0.02);
    if (lap === undefined) return send(p.ws, { t: 'err', msg: 'That lap was not counted, so its ghost was not shared.' });
    const ghost = checkGhost(m.ghost, lap);
    if (!ghost) return send(p.ws, { t: 'err', msg: 'That ghost could not be read.' });
    p.verified = p.verified.filter((t) => t !== lap);
    try {
      const r = await this.boardStub().fetch('https://board/ghost', {
        method: 'POST',
        body: JSON.stringify({ name: p.name, build: p.build, car: p.car, mode: this.setup.mode, ghost }),
      });
      const b = (await r.json()) as { top: unknown; ghosts: unknown; kept: boolean };
      this.board = b.top;
      this.ghosts = b.ghosts;
      if (b.kept) {
        this.broadcast({ t: 'board', top: this.board, ghosts: this.ghosts });
        send(p.ws, { t: 'ghost-kept', time: lap });
      }
    } catch { /* sharing is optional */ }
  }

  /// List this room with the public rooms (at most every few seconds, and every 15 s to stay listed).
  private list(force = false) {
    if (!this.setup.public || !this.players.length) return this.unlist();
    const now = Date.now();
    // Straight away when who is in or what the room is doing changed; otherwise at most every few seconds.
    const as = `${this.players.length}|${this.phase}|${this.setup.mode}|${this.setup.trackName}|${this.setup.laps}`;
    if (!force && as === this.listedAs && now - this.listedAt < 3000) return;
    this.listedAt = now;
    this.listedAs = as;
    const rated = this.players.filter((p) => p.pid);
    const room: PublicRoom = {
      code: this.code,
      trackName: this.setup.trackName,
      mode: this.setup.mode,
      laps: this.setup.laps,
      players: this.players.length,
      rating: rated.length ? Math.round(rated.reduce((a, p) => a + p.rating, 0) / rated.length) : START_RATING,
      phase: this.phase,
      at: now,
    };
    void lobby(this.env).fetch('https://lobby/update', { method: 'POST', body: JSON.stringify(room) }).catch(() => {});
    this.keepAlive ??= setInterval(() => this.list(true), 15_000);
  }

  private unlist() {
    if (this.keepAlive) clearInterval(this.keepAlive);
    this.keepAlive = null;
    if (!this.listedAt) return;
    this.listedAt = 0;
    this.listedAs = '';
    void lobby(this.env).fetch('https://lobby/remove', { method: 'POST', body: JSON.stringify({ code: this.code }) }).catch(() => {});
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
      const b = (await r.json()) as { top: unknown; ghosts: unknown };
      this.board = b.top;
      this.ghosts = b.ghosts;
      this.broadcast({ t: 'board', top: this.board, ghosts: this.ghosts });
    } catch { /* leaderboards are optional */ }
  }

  private async record(p: Player, time: number) {
    try {
      const r = await this.boardStub().fetch('https://board/', {
        method: 'POST',
        body: JSON.stringify({ name: p.name, car: p.car, build: p.build, mode: this.setup.mode, time }),
      });
      const b = (await r.json()) as { top: unknown; ghosts: unknown };
      this.board = b.top;
      this.ghosts = b.ghosts;
      this.broadcast({ t: 'board', top: this.board, ghosts: this.ghosts });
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
      public: this.setup.public,
      code: this.code,
      trackKey: this.trackKey,
      players: this.players.map((p) => ({
        id: p.id, name: p.name, car: p.car, build: p.build, racing: p.racing, rating: p.pid ? p.rating : null,
      })),
    });
    this.list();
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
/// Ghosts kept per mode: the fastest few, so a player can race the best laps on a track.
const KEEP_GHOSTS = 3;
interface StoredGhost { name: string; build: string; car: string; time: number; at: number }

/// The best referee-verified laps on one track layout, per mode, and the ghosts of the fastest. Only Room objects
/// write here; anyone may read.
export class Board extends DurableObject<Env> {
  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const top = (await this.ctx.storage.get<Record<string, Entry[]>>('top')) ?? {};
    const ghosts = (await this.ctx.storage.get<Record<string, StoredGhost[]>>('ghosts')) ?? {};
    if (url.pathname === '/ghost') {
      if (req.method === 'POST') return this.keepGhost(top, ghosts, await req.json());
      // One ghost's samples: ?mode=&i= (0 is the fastest).
      const mode = url.searchParams.get('mode') ?? 'fun';
      const i = Math.max(0, Math.floor(Number(url.searchParams.get('i')) || 0));
      const g = ghosts[mode]?.[i];
      const laps = g && (await this.ctx.storage.get<GhostLap>(`ghost:${mode}:${g.name}:${g.build}`));
      if (!g || !laps) return Response.json({ error: 'no such ghost' }, { status: 404 });
      return Response.json({ ...g, mode, samples: laps.samples });
    }
    if (req.method === 'POST') {
      const b = (await req.json()) as { name: string; car: string; build: string; mode: string; time: number };
      if (!MODES.includes(b.mode) || !(b.time > 0)) return Response.json({ top, ghosts });
      const list = top[b.mode] ?? [];
      // One entry per driver and build: keep their best.
      const same = list.find((e) => e.name === b.name && e.build === b.build);
      if (same) {
        if (b.time >= same.time) return Response.json({ top, ghosts });
        same.time = b.time; same.car = b.car; same.at = Date.now();
      } else {
        list.push({ name: b.name, car: b.car, build: b.build, time: b.time, at: Date.now() });
      }
      list.sort((x, y) => x.time - y.time);
      top[b.mode] = list.slice(0, KEEP);
      await this.ctx.storage.put('top', top);
    }
    return Response.json({ top, ghosts });
  }

  /// Keep a checked ghost if it is among the fastest few for its mode (one per driver and build).
  private async keepGhost(top: Record<string, Entry[]>, ghosts: Record<string, StoredGhost[]>, b: any): Promise<Response> {
    const mode = String(b.mode);
    const g = b.ghost as GhostLap;
    if (!MODES.includes(mode) || !g || !(g.time > 0)) return Response.json({ top, ghosts, kept: false });
    const list = ghosts[mode] ?? [];
    const name = String(b.name).slice(0, 16);
    const build = String(b.build).slice(0, 40);
    const same = list.find((e) => e.name === name && e.build === build);
    if (same && same.time <= g.time) return Response.json({ top, ghosts, kept: false });
    const next = list.filter((e) => e !== same);
    next.push({ name, build, car: String(b.car).slice(0, 60), time: g.time, at: Date.now() });
    next.sort((x, y) => x.time - y.time);
    const kept = next.slice(0, KEEP_GHOSTS);
    if (!kept.some((e) => e.name === name && e.build === build)) return Response.json({ top, ghosts, kept: false });
    // Ghosts that fell off the list go too.
    for (const e of next.slice(KEEP_GHOSTS)) await this.ctx.storage.delete(`ghost:${mode}:${e.name}:${e.build}`);
    await this.ctx.storage.put(`ghost:${mode}:${name}:${build}`, { time: g.time, samples: g.samples });
    ghosts[mode] = kept;
    await this.ctx.storage.put('ghosts', ghosts);
    return Response.json({ top, ghosts, kept: true });
  }
}

/// The public rooms anyone can join. Rooms report themselves every 15 s; ones that stop reporting drop off.
export class Lobby extends DurableObject<Env> {
  private rooms: Map<string, PublicRoom> | null = null;

  private async load(): Promise<Map<string, PublicRoom>> {
    if (!this.rooms) {
      const saved = (await this.ctx.storage.get<PublicRoom[]>('rooms')) ?? [];
      this.rooms = new Map(saved.map((r) => [r.code, r]));
    }
    const now = Date.now();
    for (const [code, r] of this.rooms) if (!isOpen(r, now) && now - r.at > 60_000) this.rooms.delete(code);
    return this.rooms;
  }

  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const rooms = await this.load();
    const now = Date.now();
    if (req.method === 'POST') {
      const b = (await req.json()) as PublicRoom;
      if (url.pathname === '/update' && /^[A-Z0-9]{4,12}$/.test(String(b.code))) rooms.set(b.code, { ...b, at: now });
      else if (url.pathname === '/remove') rooms.delete(String(b.code));
      await this.ctx.storage.put('rooms', [...rooms.values()]);
      return Response.json({ ok: true });
    }
    const mode = url.searchParams.get('mode') ?? '';
    if (url.pathname === '/match') {
      const rating = Number(url.searchParams.get('rating')) || START_RATING;
      const r = pickRoom([...rooms.values()], { mode: MODES.includes(mode) ? mode : 'fun', rating }, now);
      return Response.json(r ? { code: r.code, fresh: false } : { code: null, fresh: true });
    }
    const open = [...rooms.values()].filter((r) => isOpen(r, now) && (!mode || r.mode === mode));
    open.sort((a, b) => Number(a.phase !== 'lobby') - Number(b.phase !== 'lobby') || b.players - a.players);
    return Response.json(open.slice(0, 50));
  }
}

interface Rating { name: string; rating: number; races: number }

/// Everyone's skill rating, by browser player id.
export class Ratings extends DurableObject<Env> {
  async fetch(req: Request): Promise<Response> {
    if (req.method === 'POST') {
      const b = (await req.json()) as { results: { pid: string; name: string; place: number }[] };
      const results = (b.results ?? []).filter((r) => validPid(r.pid)).slice(0, 8);
      const known = await this.ctx.storage.get<Rating>(results.map((r) => `r:${r.pid}`));
      const field = results.map((r) => {
        const k = known.get(`r:${r.pid}`);
        return { pid: r.pid, name: r.name, place: Number(r.place) || results.length, rating: k?.rating ?? START_RATING, races: k?.races ?? 0 };
      });
      const deltas = raceDeltas(field);
      const out: Record<string, { before: number; after: number; races: number }> = {};
      const put: Record<string, Rating> = {};
      for (const f of field) {
        const after = f.rating + (deltas.get(f.pid) ?? 0);
        put[`r:${f.pid}`] = { name: f.name, rating: after, races: f.races + 1 };
        out[f.pid] = { before: f.rating, after, races: f.races + 1 };
      }
      await this.ctx.storage.put(put);
      return Response.json(out);
    }
    const pid = new URL(req.url).searchParams.get('pid');
    if (!validPid(pid)) return Response.json({ rating: START_RATING, races: 0 });
    const r = await this.ctx.storage.get<Rating>(`r:${pid}`);
    return Response.json({ rating: r?.rating ?? START_RATING, races: r?.races ?? 0 });
  }
}
