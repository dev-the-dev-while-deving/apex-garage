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
// Messages are JSON. From a player: join, setup (host), start (host), in (inputs, and where their car is now), lobby
// (host), ghost, ping. To players: you, room, go, cars, pose, lap, results, rating, board, pong, err. See
// web/src/online.ts and web/src/netcode.ts for the other side.
// Timing: browsers read the server's clock with pings, and `go` says when the race starts by it, so every player's
// tick N happens at the same moment. Each player's pose is passed on to the others the moment it comes (relay.ts),
// so nobody's car is drawn late because someone else's inputs are.

import { isLimit, troubleBody } from './status';
import { DurableObject } from 'cloudflare:workers';
import { initSync, RaceReferee, track_key, hub_check, rebuild_vehicle, vehicle_class, event_info } from '../pkg/apex_online.js';
// Wrangler turns .wasm imports into a compiled WebAssembly.Module.
import wasm from '../pkg/apex_online_bg.wasm';
import {
  raceDeltas, pickRoom, isOpen, validPid, checkGhost, START_RATING,
  recordBoardLap, planGhostKeep, publicBoard, publicGhosts, ghostStorageKey,
  type PublicRoom, type GhostLap, type BoardEntry, type StoredGhostMeta,
} from './rank';
import { bearer, parseToken, cleanName, cleanText, cleanPayload, buildFingerprint, MessageBudget, CLASS_IDS, sha256Hex } from './community';
import { MAX_SAVE } from './objects';
import { dayOf, dayOpen, decodeInputs, weekOf, weekOpen, friendCode, validCode, cleanCodes, KEEP_WEEKS } from './daily';
import { lookOf, type Look } from './look';
import { checkPose, type RefPos } from './relay';
import { resolveJoinVehicle, ratedField, validatePreJoin, type ResolvedVehicle } from './join';

export { Account, Hub, Limits, Daily } from './objects';

initSync({ module: wasm as unknown as WebAssembly.Module });

interface Env {
  ROOM: DurableObjectNamespace;
  BOARD: DurableObjectNamespace;
  LOBBY: DurableObjectNamespace;
  RATINGS: DurableObjectNamespace;
  ACCOUNT: DurableObjectNamespace;
  HUB: DurableObjectNamespace;
  LIMITS: DurableObjectNamespace;
  DAILY: DurableObjectNamespace;
}

const TICK_MS = 10;
const COUNTDOWN_MS = 3000;
/// After the first player finishes, the others get this long.
const FINISH_GRACE_MS = 60_000;
const MAX_RACE_MS = 20 * 60_000;
const RESULTS_MS = 15_000;
const MAX_MESSAGE = 256 * 1024;
/// Ghost uploads can hold up to GHOST_MAX_SAMPLES (12,000 samples ≈ 840 KB JSON); cap at 1 MiB.
const MAX_GHOST_MESSAGE = 1024 * 1024;
/// Most players in one room (matches `MAX_PLAYERS` in `crates/online/src/lib.rs`).
const MAX_PLAYERS = 8;
/// Open connections one room accepts (8 players, and a few joining or watching).
const MAX_SOCKETS = 12;
/// A connection that hasn't joined by then is closed.
const JOIN_WITHIN_MS = 15_000;
/// Maximum failed pre-join attempts allowed on a single socket before closing it.
const MAX_JOIN_ATTEMPTS = 3;
/// Connections to rooms one address may open, per ten minutes.
const CONNECTS_PER_10_MIN = 120;
/// Largest shared build, characters (its part files are most of it).
const MAX_BUILD = 300 * 1024;

const cors = {
  'access-control-allow-origin': '*',
  'access-control-allow-methods': 'GET, POST, PUT, DELETE, OPTIONS',
  'access-control-allow-headers': 'authorization, content-type',
  'access-control-max-age': '86400',
};
const MODES = ['fun', 'realistic', 'sandbox'];
/// Largest request body for the community routes (a saved game is the biggest), bytes.
const MAX_BODY = MAX_SAVE + 4096;

/// The single Lobby, Ratings, Hub and Limits objects.
const lobby = (env: Env) => env.LOBBY.get(env.LOBBY.idFromName('public'));
const ratings = (env: Env) => env.RATINGS.get(env.RATINGS.idFromName('global'));
const hub = (env: Env) => env.HUB.get(env.HUB.idFromName('global'));
const account = (env: Env, id: string) => env.ACCOUNT.get(env.ACCOUNT.idFromName(id));
const daily = (env: Env) => env.DAILY.get(env.DAILY.idFromName('global'));

async function withCors(r: Response): Promise<Response> {
  const out = new Response(r.body, r);
  for (const [k, v] of Object.entries(cors)) out.headers.set(k, v);
  return out;
}

const reply = (v: unknown, status = 200) => Response.json(v, { status, headers: cors });
const post = (body: unknown) => ({ method: 'POST', body: JSON.stringify(body) });

/// Count one try at `what` from this address; false when it has tried too often.
async function allowed(env: Env, req: Request, what: string, limit: number, windowMs: number): Promise<boolean> {
  const ip = req.headers.get('cf-connecting-ip') ?? 'local';
  const r = await env.LIMITS.get(env.LIMITS.idFromName('global')).fetch('https://limits/', post({ key: `${what}:${ip}`, limit, window: windowMs }));
  return ((await r.json()) as { ok: boolean }).ok;
}

/// The signed-in player, from the request's token: their id, name and when the account was made.
export interface Who { id: string; name: string; created: number; secret: string }
async function signedIn(env: Env, token: { id: string; secret: string } | null): Promise<Who | null> {
  if (!token) return null;
  const r = await account(env, token.id).fetch('https://account/verify', post({ secret: token.secret }));
  if (!r.ok) return null;
  const a = (await r.json()) as { name: string; created: number };
  return { id: token.id, secret: token.secret, ...a };
}

async function body(req: Request): Promise<any> {
  const n = Number(req.headers.get('content-length') ?? 0);
  if (n > MAX_BODY) throw new Error('too big');
  const text = await req.text();
  if (text.length > MAX_BODY) throw new Error('too big');
  return text ? JSON.parse(text) : {};
}

/// Who is sending a run: the signed-in player, or a browser id no account has claimed.
async function runner(env: Env, req: Request, b: any): Promise<{ pid: string; name: string; authed: boolean } | null> {
  const who = await signedIn(env, bearer(req));
  if (who) return { pid: who.id, name: who.name, authed: true };
  if (!validPid(b.pid)) return null;
  const r = await account(env, b.pid).fetch('https://account/exists');
  if (((await r.json()) as { exists: boolean }).exists) return null;
  return { pid: b.pid, name: cleanName(b.name), authed: false };
}

/// The daily challenge and the weekly event.
/// GET /daily?day=&pid=                  today's challenge and board.
/// GET /weekly?week=&pid=&friends=A,B    this week's event, its board, and the friends' times (by friend code).
/// POST /daily {day, pid, name, inputs}, POST /weekly {week, pid, name, inputs}: queue a run to be judged. The run
///   is replayed here from its inputs (crates/web-sim/src/daily.rs) a slice at a time, and only the time that
///   gives is kept. Answers a ticket; GET /run?ticket= says how it went.
/// GET /weekly/ghost?week=&code=        a friend's (or any listed player's) best run this week, as inputs.
async function eventRoutes(req: Request, env: Env, url: URL): Promise<Response | null> {
  const path = url.pathname;
  if (!['/daily', '/weekly', '/run', '/weekly/ghost'].includes(path)) return null;
  const p = url.searchParams;
  const pid = p.get('pid') ?? '';
  const me = validPid(pid) ? pid : '';
  if (req.method === 'GET') {
    if (path === '/run') return withCors(await daily(env).fetch(`https://daily/ticket?id=${Number(p.get('ticket')) || 0}`));
    if (path === '/daily') {
      const today = dayOf(Date.now());
      const asked = Number(p.get('day') ?? today);
      const day = Number.isInteger(asked) && asked <= today && asked > today - 30 ? asked : today;
      const board = await (await daily(env).fetch(`https://daily/board?day=${day}&pid=${me}`)).json() as object;
      return reply({ challenge: JSON.parse(event_info('daily', day)), ...board });
    }
    const current = weekOf(Date.now());
    const asked = Number(p.get('week') ?? current);
    const week = Number.isInteger(asked) && asked <= current && asked > current - KEEP_WEEKS ? asked : current;
    if (path === '/weekly/ghost') {
      const code = (p.get('code') ?? '').toUpperCase();
      if (!validCode(code)) return reply({ error: 'That friend code is not right.' }, 400);
      return withCors(await daily(env).fetch(`https://daily/ghost?week=${week}&code=${code}`));
    }
    const friends = cleanCodes(p.get('friends')).join(',');
    const board = await (await daily(env).fetch(`https://daily/week?week=${week}&pid=${me}&friends=${friends}`)).json() as object;
    return reply({ challenge: JSON.parse(event_info('weekly', week)), ...board });
  }
  if (req.method !== 'POST' || path === '/run' || path === '/weekly/ghost') return null;
  const b = await body(req);
  const weekly = path === '/weekly';
  const ev = Number(weekly ? b.week : b.day);
  const open = weekly ? weekOpen(ev, Date.now()) : dayOpen(ev, Date.now());
  if (!open) return reply({ error: weekly ? "That week's event is closed." : "That day's challenge is closed." }, 400);
  const inputs = decodeInputs(b.inputs);
  if (!inputs) return reply({ error: 'That run is not readable.' }, 400);
  const who = await runner(env, req, b);
  if (!who) return reply({ error: 'Sign in to send runs as this player.' }, 401);
  if (!(await allowed(env, req, 'daily', 30, 3_600_000))) return reply({ error: 'Too many runs sent from here. Try again in a while.' }, 429);
  const ip = req.headers.get('cf-connecting-ip') ?? 'local';
  const ipKey = `ip:${await sha256Hex(ip)}`;
  const quotaKey = who.authed ? `acct:${who.pid}` : ipKey;
  const run = {
    kind: weekly ? 'weekly' : 'daily',
    ev,
    pid: who.pid,
    code: await friendCode(who.pid),
    name: who.name,
    inputs: b.inputs,
    ticks: inputs.length,
    claim: Number(b.claim) > 0 ? Number(b.claim) : 0,
    ipKey,
    quotaKey,
    authed: who.authed,
  };
  return withCors(await daily(env).fetch('https://daily/queue', post(run)));
}

/// Accounts, saved games and the share hub.
async function community(req: Request, env: Env, url: URL): Promise<Response | null> {
  const path = url.pathname;
  const m = req.method;
  if (path === '/account' && m === 'POST') {
    const b = await body(req);
    const t = parseToken(`${b.id}.${b.secret}`);
    if (!t) return reply({ error: 'That is not a valid account.' }, 400);
    if (!(await allowed(env, req, 'account', 5, 3_600_000))) return reply({ error: 'Too many new accounts from here. Try again later.' }, 429);
    return withCors(await account(env, t.id).fetch('https://account/create', post({ secret: t.secret, name: cleanName(b.name) })));
  }
  const isHubRead = m === 'GET' && (path === '/hub' || /^\/hub\/[a-z0-9]{10}$/.test(path));
  if (isHubRead) {
    if (path === '/hub') {
      if (!(await allowed(env, req, 'hub-list', 120, 60_000))) return reply({ error: 'Too many requests from here. Try again in a moment.' }, 429);
      return withCors(await hub(env).fetch(`https://hub/list${url.search}`));
    }
    if (!(await allowed(env, req, 'hub-item', 120, 60_000))) return reply({ error: 'Too many requests from here. Try again in a moment.' }, 429);
    const id = path.slice(5);
    const res = await hub(env).fetch(`https://hub/item?id=${id}&get=0`);
    if (res.ok && url.searchParams.get('get') === '1' && (await allowed(env, req, `hub-dl:${id}`, 1, 86_400_000))) {
      await hub(env).fetch('https://hub/download', post({ id }));
    }
    return withCors(res);
  }
  if (!['/account', '/account/name', '/save', '/hub'].includes(path) && !path.startsWith('/hub/')) return null;
  const who = await signedIn(env, bearer(req));
  if (!who) return reply({ error: 'Not signed in.' }, 401);
  const acct = account(env, who.id);
  if (path === '/account') {
    if (m === 'GET') return reply({ id: who.id, name: who.name, created: who.created });
    if (m === 'DELETE') {
      if (!(await allowed(env, req, 'account-del', 5, 3_600_000))) return reply({ error: 'Too many requests from here. Try again later.' }, 429);
      await hub(env).fetch('https://hub/forget', post({ author: who.id }));
      await ratings(env).fetch('https://ratings/forget', post({ pid: who.id }));
      await daily(env).fetch('https://daily/forget', post({ pid: who.id }));
      return withCors(await acct.fetch('https://account/delete', post({ secret: who.secret })));
    }
  }
  if (path === '/account/name' && m === 'POST') {
    if (!(await allowed(env, req, 'account-name', 10, 3_600_000))) return reply({ error: 'Too many name changes from here. Try again later.' }, 429);
    const b = await body(req);
    return withCors(await acct.fetch('https://account/name', post({ secret: who.secret, name: b.name })));
  }
  if (path === '/save') {
    if (m === 'GET') return withCors(await acct.fetch('https://account/save-get', post({ secret: who.secret })));
    if (m === 'PUT') {
      if (!(await allowed(env, req, 'save', 30, 60_000))) return reply({ error: 'Saving too often. Try again in a moment.' }, 429);
      const b = await body(req);
      return withCors(await acct.fetch('https://account/save-put', post({ secret: who.secret, rev: b.rev, body: String(b.body ?? '') })));
    }
  }
  if (path === '/hub' && m === 'POST') {
    const b = await body(req);
    if (JSON.stringify(b.payload ?? null).length > MAX_BUILD) return reply({ error: 'That build is too big to share.' }, 413);
    const payload = cleanPayload(b.payload);
    if (!payload) return reply({ error: 'That is not a build.' }, 400);
    if (!(await allowed(env, req, 'hub', 30, 86_400_000))) return reply({ error: 'Too many builds shared from here today.' }, 429);
    // Pre-check per-account quota and duplicate build fingerprint before running expensive synchronous WASM.
    const fingerprint = await buildFingerprint(payload);
    const pre = await hub(env).fetch('https://hub/precheck', post({ author: who.id, fingerprint }));
    if (!pre.ok) return withCors(pre);
    // Rebuilt and measured here: the class and the drive-cycle efficiency shown in the hub are the server's.
    const check = JSON.parse(hub_check(JSON.stringify(payload))) as {
      ok: boolean; error?: string; car: string; class: string; pi: number; l_per_100km?: number; mj_per_km?: number;
    };
    if (!check.ok) return reply({ error: `That build does not pass: ${check.error}` }, 422);
    // Builds with the player's own parts are shared and rated, but kept off the MOST EFFICIENT board.
    if (Object.keys(payload.parts).length) { delete check.l_per_100km; delete check.mj_per_km; }
    return withCors(await hub(env).fetch('https://hub/publish', post({ author: who.id, authorName: who.name, payload, check })));
  }
  const item = path.match(/^\/hub\/([a-z0-9]{10})(\/rate|\/report)?$/);
  if (item) {
    if (m === 'DELETE' && !item[2]) {
      if (!(await allowed(env, req, 'hub-del', 30, 3_600_000))) return reply({ error: 'Too many requests from here. Try again later.' }, 429);
      return withCors(await hub(env).fetch('https://hub/remove', post({ author: who.id, item: item[1] })));
    }
    if (m === 'POST' && item[2] === '/rate') {
      if (!(await allowed(env, req, 'hub-rate', 60, 3_600_000))) return reply({ error: 'Too many ratings from here. Try again later.' }, 429);
      const b = await body(req);
      return withCors(await hub(env).fetch('https://hub/rate', post({ voter: who.id, created: who.created, item: item[1], stars: b.stars })));
    }
    if (m === 'POST' && item[2] === '/report') {
      if (!(await allowed(env, req, 'hub-report', 10, 3_600_000))) return reply({ error: 'Too many reports from here. Try again later.' }, 429);
      return withCors(await hub(env).fetch('https://hub/report', post({ reporter: who.id, created: who.created, item: item[1] })));
    }
  }
  return reply({ error: 'not found' }, 404);
}

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    try {
      return await route(req, env);
    } catch (e) {
      return reply(troubleBody(e), 503);
    }
  },
};

async function route(req: Request, env: Env): Promise<Response> {
  const url = new URL(req.url);
  if (req.method === 'OPTIONS') return new Response(null, { status: 204, headers: cors });
  const m = url.pathname.match(/^\/room\/([A-Za-z0-9]{4,12})$/);
  if (m) {
    if (req.headers.get('upgrade') !== 'websocket') return new Response('expected a WebSocket', { status: 426, headers: cors });
    if (!(await allowed(env, req, 'room', CONNECTS_PER_10_MIN, 600_000))) return new Response('too many connections from here', { status: 429, headers: cors });
    return env.ROOM.get(env.ROOM.idFromName(m[1].toUpperCase())).fetch(req);
  }
  try {
    const c = (await eventRoutes(req, env, url)) ?? (await community(req, env, url));
    if (c) return c;
  } catch (e) {
    if (isLimit(e)) throw e;
    return reply({ error: e instanceof Error && e.message === 'too big' ? 'That is too big.' : 'That request could not be read.' }, 400);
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
}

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
  /// How their car looks to the others: paint and livery (see `lookOf`).
  look: Look;
  /// In the current race (false: joined during it, or their car was refused; they watch).
  racing: boolean;
  /// Lap times the referee counted in this race, s (for checking a ghost upload).
  verified: number[];
  /// The car's performance index and class, measured here from its vehicle file (null: it could not be measured).
  pi: number | null;
  cls: string;
  /// Built with the player's own (imported) parts: races unrated, and its laps stay off the leaderboards.
  custom: boolean;
}

/// Room settings the host chooses.
interface Setup {
  track: string;
  trackName: string;
  mode: string;
  laps: number;
  /// Listed in the public rooms, for anyone to join.
  public: boolean;
  /// The fastest class allowed ('' for any car).
  classCap: string;
}

/// A room's class limit from what the host sent ('' for any car).
function capOf(v: unknown): string {
  return CLASS_IDS.includes(String(v)) ? String(v) : '';
}

const clean = (name: unknown) => cleanName(name);
/// A track's name as other players see it in the lobby list.
const trackTitle = (v: unknown, fallback: string) => cleanText(v, 40, fallback, "'");
/// A build's or car's name as other players see it.
const label = (v: unknown, fallback: string) => cleanText(v, 40, fallback, "'+()");

export class Room extends DurableObject<Env> {
  private players: Player[] = [];
  private nextId = 1;
  private host = 0;
  private phase: Phase = 'lobby';
  private setup: Setup = { track: '', trackName: 'Garage Test Loop', mode: 'fun', laps: 3, public: false, classCap: '' };
  private joining = new Set<number>();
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
  private resultsTimer: ReturnType<typeof setTimeout> | null = null;
  private board: unknown = null;
  /// Open connections, joined or not.
  private sockets = 0;
  /// Ids of sockets currently open (so a disconnect during async `identify()` cannot add a zombie player).
  private openSockets = new Set<number>();
  /// Failed pre-join attempts per socket id (cleared on join or socket close/error).
  private joinAttempts = new Map<number, number>();
  /// When the host last changed the settings (each change rebuilds the referee, so it is rate limited).
  private lastSetup = 0;
  /// The referee's latest copy of each car (from the last snapshot), to check the poses players send.
  private refPos = new Map<number, RefPos>();

  async fetch(req: Request): Promise<Response> {
    this.code ||= new URL(req.url).pathname.split('/').pop()!.toUpperCase();
    const pair = new WebSocketPair();
    const [client, server] = [pair[0], pair[1]];
    server.accept();
    if (this.sockets >= MAX_SOCKETS || this.players.length >= MAX_PLAYERS) {
      send(server, { t: 'err', msg: 'the room is full' });
      server.close(1013, 'room full');
      return new Response(null, { status: 101, webSocket: client });
    }
    this.sockets++;
    const id = this.nextId++;
    this.openSockets.add(id);
    const budget = new MessageBudget();
    // Connections that never join don't get to hold the room open.
    const joinBy = setTimeout(() => {
      if (!this.players.some((p) => p.id === id)) try { server.close(1008, 'did not join'); } catch { /* closed */ }
    }, JOIN_WITHIN_MS);
    server.addEventListener('message', (e) => {
      if (!budget.take()) {
        try { server.close(1008, 'too many messages'); } catch { /* closed */ }
        return;
      }
      try {
        const text = typeof e.data === 'string' ? e.data : '';
        if (text.length > MAX_GHOST_MESSAGE) throw new Error('message too large');
        const m = JSON.parse(text);
        if (m?.t !== 'ghost' && text.length > MAX_MESSAGE) throw new Error('message too large');
        this.onMessage(id, server, m);
      } catch (err) {
        send(server, { t: 'err', msg: err instanceof Error ? err.message : String(err) });
      }
    });
    let closed = false;
    const gone = () => {
      if (closed) return;
      closed = true;
      clearTimeout(joinBy);
      this.openSockets.delete(id);
      this.joinAttempts.delete(id);
      this.sockets--;
      this.leave(id);
    };
    server.addEventListener('close', gone);
    server.addEventListener('error', gone);
    return new Response(null, { status: 101, webSocket: client });
  }

  private failJoin(
    id: number,
    ws: WebSocket,
    err: unknown,
    closeImmediately = false,
    closeCode = 1008,
    closeReason = 'too many failed join attempts',
  ) {
    if (!this.openSockets.has(id)) return;
    send(ws, { t: 'err', msg: err instanceof Error ? err.message : String(err) });
    const attempts = (this.joinAttempts.get(id) ?? 0) + 1;
    this.joinAttempts.set(id, attempts);
    if (closeImmediately || attempts >= MAX_JOIN_ATTEMPTS) {
      try { ws.close(closeCode, closeReason); } catch { /* closed */ }
    }
  }

  private onMessage(id: number, ws: WebSocket, m: any) {
    if (!m || typeof m !== 'object') return;
    const p = this.players.find((q) => q.id === id);
    if (!p) {
      if (m.t === 'join' && !this.joining.has(id)) {
        if (this.players.length >= MAX_PLAYERS) {
          this.failJoin(id, ws, 'the room is full (8 players)', true, 1013, 'room full');
          return;
        }
        if ((this.joinAttempts.get(id) ?? 0) >= MAX_JOIN_ATTEMPTS) {
          try { ws.close(1008, 'too many failed join attempts'); } catch { /* closed */ }
          return;
        }
        const preErr = validatePreJoin(m, this.players.length === 0);
        if (preErr) {
          this.failJoin(id, ws, preErr);
          return;
        }
        this.joining.add(id);
        let resolved: ResolvedVehicle;
        try {
          resolved = resolveJoinVehicle(m, rebuild_vehicle, vehicle_class);
        } catch (err) {
          this.joining.delete(id);
          this.failJoin(id, ws, err);
          return;
        }
        // Derive `custom` strictly on the server: only verified stock/catalogue builds run identify() and race rated.
        void (resolved.custom ? Promise.resolve('') : this.identify(m))
          .then((pid) => {
            if (!this.openSockets.has(id)) return;
            this.join(id, ws, m, pid, resolved);
            this.joinAttempts.delete(id);
          })
          .catch((err) => {
            if (this.players.length >= MAX_PLAYERS) {
              this.failJoin(id, ws, err, true, 1013, 'room full');
            } else {
              this.failJoin(id, ws, err);
            }
          })
          .finally(() => this.joining.delete(id));
      }
      return;
    }
    switch (m.t) {
      case 'setup':
        if (id !== this.host || this.phase !== 'lobby') return;
        if (Date.now() - this.lastSetup < 300) return send(ws, { t: 'err', msg: 'settings changed too fast' });
        this.lastSetup = Date.now();
        this.configure({
          track: String(m.track ?? ''),
          trackName: trackTitle(m.trackName, 'Track'),
          mode: MODES.includes(m.mode) ? m.mode : 'fun',
          laps: Math.max(1, Math.min(20, Math.floor(Number(m.laps) || 3))),
          public: m.public === undefined ? this.setup.public : !!m.public,
          classCap: m.classCap === undefined ? this.setup.classCap : capOf(m.classCap),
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
      case 'ping':
        // For the browser's reading of our clock (see web/src/netcode.ts).
        send(ws, { t: 'pong', c: Number(m.c) || 0, s: Date.now() });
        break;
    }
  }

  /// Whose rating a joining player races for. A signed-in player (with their account token) races for their
  /// account. A browser id without a token counts only if no account has claimed it, so nobody can race under
  /// someone else's account; otherwise the player races unrated.
  private async identify(m: any): Promise<string> {
    const token = parseToken(m.token);
    if (token) {
      const r = await account(this.env, token.id).fetch('https://account/verify', post({ secret: token.secret }));
      return r.ok ? token.id : '';
    }
    if (!validPid(m.pid)) return '';
    try {
      const r = await account(this.env, m.pid).fetch('https://account/exists');
      return ((await r.json()) as { exists: boolean }).exists ? '' : m.pid;
    } catch {
      return '';
    }
  }

  private join(id: number, ws: WebSocket, m: any, claimed: string, resolved: ResolvedVehicle) {
    if (!this.openSockets.has(id)) return;
    if (this.players.length >= MAX_PLAYERS) throw new Error('the room is full (8 players)');
    const pid = !resolved.custom && claimed && !this.players.some((q) => q.pid === claimed) ? claimed : '';
    const p: Player = {
      id, ws, pid, rating: START_RATING, name: clean(m.name), car: '', build: label(resolved.buildLabel, 'stock'),
      vehicle: resolved.vehicle, look: lookOf(m.look), racing: false, verified: [], pi: resolved.pi, cls: resolved.cls,
      custom: resolved.custom,
    };
    if (this.players.length === 0) {
      // The first player opens the room: validate car and track atomically before committing room state.
      const nextSetup: Setup = {
        track: String(m.track ?? ''),
        trackName: trackTitle(m.trackName, 'Custom track'),
        mode: MODES.includes(m.mode) ? m.mode : 'fun',
        laps: Math.max(1, Math.min(20, Math.floor(Number(m.laps) || 3))),
        public: !!m.public,
        classCap: capOf(m.classCap),
      };
      const refused = this.refusal(p, nextSetup.classCap);
      if (refused) throw new Error(refused);
      const ref = new RaceReferee(nextSetup.track, nextSetup.mode, nextSetup.laps);
      try {
        p.car = label(ref.join(id, p.name, p.vehicle), 'Custom car');
        p.racing = true;
        const key = track_key(nextSetup.track);
        this.host = id;
        this.phase = 'lobby';
        this.referee?.free();
        this.referee = ref;
        this.setup = nextSetup;
        this.trackKey = key;
        this.board = null;
        this.ghosts = null;
      } catch (e) {
        ref.free();
        throw e;
      }
      void this.loadBoard();
    } else if (this.phase === 'lobby') {
      const refused = this.refusal(p);
      if (refused) throw new Error(refused);
      p.car = label(this.referee!.join(id, p.name, p.vehicle), 'Custom car');
      p.racing = true;
    }
    this.players.push(p);
    send(ws, { t: 'you', id });
    // Everyone draws everyone's car as its driver built it: the newcomer's goes to all, the others' to them.
    const carOf = (q: Player) => ({ t: 'car', id: q.id, vehicle: q.vehicle, look: q.look });
    for (const q of this.players) {
      if (q.id === id) this.broadcast(carOf(q));
      else send(ws, carOf(q));
    }
    this.broadcastRoom();
    if (this.board) send(ws, { t: 'board', top: this.board, ghosts: this.ghosts });
    if (pid) void this.loadRating(p);
  }

  private async loadRating(p: Player) {
    try {
      const r = (await (await ratings(this.env).fetch(`https://ratings/?pid=${p.pid}`)).json()) as { rating: number; races: number };
      if (!this.players.includes(p)) return;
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
      this.clearResultsTimer();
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
    const nextKey = track_key(s.track);
    this.referee?.free();
    this.referee = ref;
    this.setup = s;
    if (nextKey !== this.trackKey) {
      this.board = null;
      this.ghosts = null;
    }
    this.trackKey = nextKey;
    for (const p of this.players) this.enter(p);
    void this.loadBoard();
  }

  /// Why a car can't race in this room's class, or '' when it can.
  private refusal(p: Player, cap = this.setup.classCap): string {
    if (!cap) return '';
    if (p.pi === null) return 'your car could not be measured for its class';
    const allowed = CLASS_IDS.indexOf(cap);
    if (CLASS_IDS.indexOf(p.cls) > allowed) return `this room is for class ${cap} and slower, and your car is class ${p.cls} (${p.pi})`;
    return '';
  }

  private enter(p: Player) {
    try {
      const refused = this.refusal(p);
      if (refused) throw new Error(refused);
      p.car = label(this.referee!.join(p.id, p.name, p.vehicle), 'Custom car');
      p.racing = true;
    } catch (e) {
      p.racing = false;
      send(p.ws, { t: 'err', msg: `Your car can't race here: ${e instanceof Error ? e.message : e}` });
    }
  }

  private countdown() {
    if (!this.players.some((p) => p.racing)) return;
    this.clearResultsTimer();
    this.referee!.start();
    this.phase = 'countdown';
    this.startAt = Date.now() + COUNTDOWN_MS;
    this.firstFinish = 0;
    for (const p of this.players) p.verified = [];
    // Grid order: each browser starts its car in the same place the referee does.
    this.refPos.clear();
    // `at` is the start by our clock (browsers that have read it start then); `in` for those that haven't.
    this.broadcast({ t: 'go', in: COUNTDOWN_MS, at: this.startAt, grid: Array.from(this.referee!.grid()) });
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
    const c = Array.from(this.referee.snapshot());
    for (let i = 0; i + 13 <= c.length; i += 13) this.refPos.set(c[i], { tick: c[i + 1], x: c[i + 2], y: c[i + 3], z: c[i + 4] });
    this.broadcast({ t: 'cars', c, order: JSON.parse(this.referee.standings_json()) });
    const late = this.firstFinish && now - this.firstFinish > FINISH_GRACE_MS;
    if (late || now - this.startAt > MAX_RACE_MS) this.finish();
  }

  private inputs(p: Player, m: any) {
    if (this.phase !== 'race' && this.phase !== 'countdown') return;
    if (!p.racing || !this.referee) return;
    const from = Number(m.from);
    if (!Number.isSafeInteger(from) || from < 0 || from > 0xffff_ffff) {
      return send(p.ws, { t: 'err', msg: 'invalid tick' });
    }
    const list = Array.isArray(m.i) ? m.i.slice(0, 500).map((v: unknown) => Number(v) >>> 0) : [];
    // Nobody can drive faster than the clock: allow half a second of slack for jittery connections.
    const maxTick = Math.max(0, Math.floor((Date.now() - this.startAt) / TICK_MS) + 50);
    // The referee steps every car together as far as everyone's inputs allow, so these inputs can complete other
    // players' laps too, and contacts push cars: each pushed player's browser replays the push (see online.ts).
    const out = JSON.parse(this.referee.inputs(p.id, from, Uint32Array.from(list), maxTick)) as {
      laps: { id: number; lap: number; time: number; valid: boolean; finished: boolean }[];
      kicks: { id: number; tick: number; k: number[] }[];
    };
    // Pass the car's pose on at once (for drawing; checked against the referee's copy first).
    const pose = m.p === undefined ? null : checkPose(m.p, Number(m.k), this.refPos.get(p.id));
    if (pose && Number(m.k) === from + list.length) {
      const text = JSON.stringify({ t: 'pose', id: p.id, k: Number(m.k), p: pose });
      for (const q of this.players) if (q !== p) try { q.ws.send(text); } catch { /* closing */ }
    }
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
        if (!who.custom) {
          who.verified.push(l.time);
          void this.record(who, l.time);
        }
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
    this.clearResultsTimer();
    this.resultsTimer = setTimeout(() => {
      this.resultsTimer = null;
      if (this.phase === 'results') this.toLobby();
    }, RESULTS_MS);
  }

  private toLobby() {
    this.clearResultsTimer();
    this.phase = 'lobby';
    // A fresh referee, so players who joined during the race are in the next one.
    this.configure(this.setup);
    this.broadcastRoom();
  }

  /// Update the ratings of everyone who raced: finishers by place, the rest sharing last.
  private async rate(order: { id: number; finish: number | null }[]) {
    const field = ratedField(order, this.players);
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
    if (p.custom) return send(p.ws, { t: 'err', msg: 'Custom cars cannot share ghosts to the leaderboard.' });
    const time = Number(m.time);
    const lap = p.verified.find((t) => Math.abs(t - time) < 0.02);
    if (lap === undefined) return send(p.ws, { t: 'err', msg: 'That lap was not counted, so its ghost was not shared.' });
    const ghost = checkGhost(m.ghost, lap);
    if (!ghost) return send(p.ws, { t: 'err', msg: 'That ghost could not be read.' });
    p.verified = p.verified.filter((t) => t !== lap);
    const key = this.trackKey;
    try {
      const r = await this.boardStub().fetch('https://board/ghost', {
        method: 'POST',
        body: JSON.stringify({ driver: p.pid || p.name, name: p.name, build: p.build, car: boardCar(p), mode: this.setup.mode, ghost }),
      });
      const b = (await r.json()) as { top: unknown; ghosts: unknown; kept: boolean };
      if (this.trackKey !== key) return;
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
    const as = `${this.players.length}|${this.phase}|${this.setup.mode}|${this.setup.trackName}|${this.setup.laps}|${this.setup.classCap}`;
    if (!force && as === this.listedAs && now - this.listedAt < 3000) return;
    this.listedAt = now;
    this.listedAs = as;
    const rated = this.players.filter((p) => p.pid);
    const room: PublicRoom = {
      code: this.code,
      trackName: this.setup.trackName,
      mode: this.setup.mode,
      laps: this.setup.laps,
      classCap: this.setup.classCap,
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

  private clearResultsTimer() {
    if (this.resultsTimer) clearTimeout(this.resultsTimer);
    this.resultsTimer = null;
  }

  private boardStub() {
    return this.env.BOARD.get(this.env.BOARD.idFromName(this.trackKey));
  }

  private async loadBoard() {
    const key = this.trackKey;
    try {
      const r = await this.boardStub().fetch('https://board/');
      const b = (await r.json()) as { top: unknown; ghosts: unknown };
      if (this.trackKey !== key) return;
      this.board = b.top;
      this.ghosts = b.ghosts;
      this.broadcast({ t: 'board', top: this.board, ghosts: this.ghosts });
    } catch { /* leaderboards are optional */ }
  }

  private async record(p: Player, time: number) {
    const key = this.trackKey;
    try {
      const r = await this.boardStub().fetch('https://board/', {
        method: 'POST',
        body: JSON.stringify({ driver: p.pid || p.name, name: p.name, car: boardCar(p), build: p.build, mode: this.setup.mode, time }),
      });
      const b = (await r.json()) as { top: unknown; ghosts: unknown };
      if (this.trackKey !== key) return;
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
      classCap: this.setup.classCap,
      code: this.code,
      trackKey: this.trackKey,
      players: this.players.map((p) => ({
        id: p.id, name: p.name, car: p.car, build: p.build, racing: p.racing, rating: p.pid ? p.rating : null,
        cls: p.cls, pi: p.pi, custom: p.custom,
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

/// A car as the leaderboards list it: with its measured class, so a home-made car can't pass for a stock one.
function boardCar(p: Player): string {
  return p.cls ? `${p.car} (${p.cls})` : p.car;
}

function send(ws: WebSocket, m: unknown) {
  try { ws.send(JSON.stringify(m)); } catch { /* closing */ }
}

const KEEP = 20;
/// Ghosts kept per mode: the fastest few, so a player can race the best laps on a track.
const KEEP_GHOSTS = 3;

/// The best referee-verified laps on one track layout, per mode, and the ghosts of the fastest. Only Room objects
/// write here; anyone may read.
export class Board extends DurableObject<Env> {
  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const top = (await this.ctx.storage.get<Record<string, BoardEntry[]>>('top')) ?? {};
    const ghosts = (await this.ctx.storage.get<Record<string, StoredGhostMeta[]>>('ghosts')) ?? {};
    if (url.pathname === '/ghost') {
      if (req.method === 'POST') return this.keepGhost(top, ghosts, await req.json());
      // One ghost's samples: ?mode=&i= (0 is the fastest).
      const mode = url.searchParams.get('mode') ?? 'fun';
      const i = Math.max(0, Math.floor(Number(url.searchParams.get('i')) || 0));
      const g = ghosts[mode]?.[i];
      const laps = g && (await this.ctx.storage.get<GhostLap>(ghostStorageKey(mode, g)));
      if (!g || !laps) return Response.json({ error: 'no such ghost' }, { status: 404 });
      const { key: _key, ...pub } = g;
      return Response.json({ ...pub, mode, samples: laps.samples });
    }
    if (req.method === 'POST') {
      const b = (await req.json()) as { driver?: string; name: string; car: string; build: string; mode: string; time: number };
      if (!MODES.includes(b.mode) || !(b.time > 0)) {
        return Response.json({ top: publicBoard(top), ghosts: publicGhosts(ghosts) });
      }
      const res = recordBoardLap(top[b.mode] ?? [], b, KEEP);
      if (res.changed) {
        top[b.mode] = res.list;
        await this.ctx.storage.put('top', top);
      }
    }
    return Response.json({ top: publicBoard(top), ghosts: publicGhosts(ghosts) });
  }

  /// Keep a checked ghost if it is among the fastest few for its mode (one per driver and build).
  private async keepGhost(top: Record<string, BoardEntry[]>, ghosts: Record<string, StoredGhostMeta[]>, b: any): Promise<Response> {
    const mode = String(b.mode);
    const g = b.ghost as GhostLap;
    if (!MODES.includes(mode) || !g || !(g.time > 0)) {
      return Response.json({ top: publicBoard(top), ghosts: publicGhosts(ghosts), kept: false });
    }
    const plan = planGhostKeep(
      ghosts[mode] ?? [],
      { driver: b.driver, name: b.name, build: b.build, car: b.car, time: g.time },
      KEEP_GHOSTS,
    );
    if (!plan.kept) {
      return Response.json({ top: publicBoard(top), ghosts: publicGhosts(ghosts), kept: false });
    }
    // Ghosts that fell off the list go too.
    for (const e of plan.evicted) await this.ctx.storage.delete(ghostStorageKey(mode, e));
    await this.ctx.storage.put(ghostStorageKey(mode, plan.entry), { time: g.time, samples: g.samples });
    ghosts[mode] = plan.list;
    await this.ctx.storage.put('ghosts', ghosts);
    return Response.json({ top: publicBoard(top), ghosts: publicGhosts(ghosts), kept: true });
  }
}

/// The public rooms anyone can join. Rooms report themselves every 15 s; ones that stop reporting drop off.
export class Lobby extends DurableObject<Env> {
  private rooms: Map<string, PublicRoom> | null = null;

  private async load(): Promise<Map<string, PublicRoom>> {
    this.rooms ??= new Map();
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
      // Kept in memory only: rooms report every 15 s, so after a restart the list refills by itself, and the free
      // plan's daily storage writes aren't spent on it.
      return Response.json({ ok: true });
    }
    const mode = url.searchParams.get('mode') ?? '';
    if (url.pathname === '/match') {
      const rating = Number(url.searchParams.get('rating')) || START_RATING;
      const cls = url.searchParams.get('class') ?? '';
      const r = pickRoom([...rooms.values()], { mode: MODES.includes(mode) ? mode : 'fun', rating, cls }, now);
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
    if (req.method === 'POST' && new URL(req.url).pathname === '/forget') {
      const b = (await req.json()) as { pid: string };
      if (validPid(b.pid)) await this.ctx.storage.delete(`r:${b.pid}`);
      return Response.json({ ok: true });
    }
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
