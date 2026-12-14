// The community's Durable Objects: player accounts with their saved games, the share hub, and rate limits.
// The request handling that is not tied to Cloudflare lives in community.ts, where it is tested.

import { DurableObject } from 'cloudflare:workers';
import {
  sha256Hex, sameText, cleanName, Limiter, escapeLike, voteRefusal, reportRefusal, hubQuery, buildFingerprint, itemId,
  HIDE_AFTER_REPORTS, PRIOR_STARS, PRIOR_VOTES, type HubPayload,
} from './community';
import { KEEP_DAYS, TOP, KEEP_WEEKS, WEEK_TOP, MAX_QUEUE, MAX_PENDING_PER_PLAYER, MAX_PENDING_PER_IP, DAY_MS, dayOf, judgeLimits, judgeIpLimit, cleanCodes, decodeInputs, type DailyBoard, type WeekBoard, type Ticket } from './daily';
import { RunJudge } from '../pkg/apex_online.js';

/// Largest saved game, bytes.
export const MAX_SAVE = 1024 * 1024;
/// Builds one account may share per day.
const UPLOADS_PER_DAY = 10;
const PAGE = 24;

interface AccountRecord { hash: string; name: string; created: number }
interface SaveRecord { rev: number; at: number; body: string }

const json = (v: unknown, status = 200) => Response.json(v, { status });

/// One player's account (one object per account id): the hash of their secret, their name, and their saved game.
/// Every request but `exists` carries the secret, checked here.
export class Account extends DurableObject {
  async fetch(req: Request): Promise<Response> {
    const path = new URL(req.url).pathname;
    const rec = await this.ctx.storage.get<AccountRecord>('account');
    if (path === '/exists') return json({ exists: !!rec });
    const b = (await req.json()) as { secret?: string; name?: string; rev?: number; body?: string };
    const secret = String(b.secret ?? '');
    if (path === '/create') {
      if (rec) return json({ error: 'That account already exists.' }, 409);
      const made: AccountRecord = { hash: await sha256Hex(secret), name: cleanName(b.name), created: Date.now() };
      await this.ctx.storage.put('account', made);
      return json({ name: made.name, created: made.created });
    }
    if (!rec || !sameText(rec.hash, await sha256Hex(secret))) return json({ error: 'Not signed in.' }, 401);
    switch (path) {
      case '/verify':
        return json({ name: rec.name, created: rec.created });
      case '/name': {
        rec.name = cleanName(b.name, rec.name);
        await this.ctx.storage.put('account', rec);
        return json({ name: rec.name, created: rec.created });
      }
      case '/save-get': {
        const s = await this.ctx.storage.get<SaveRecord>('save');
        return json(s ?? { rev: 0, at: 0, body: '' });
      }
      case '/save-put': {
        const s = (await this.ctx.storage.get<SaveRecord>('save')) ?? { rev: 0, at: 0, body: '' };
        // Someone else saved since this device last read: it must read, merge and try again.
        if (Number(b.rev) !== s.rev) return json({ error: 'The save changed on another device.', rev: s.rev }, 409);
        const body = String(b.body ?? '');
        if (body.length > MAX_SAVE) return json({ error: 'The save is too big.' }, 413);
        const next: SaveRecord = { rev: s.rev + 1, at: Date.now(), body };
        await this.ctx.storage.put('save', next);
        return json({ rev: next.rev, at: next.at });
      }
      case '/delete':
        await this.ctx.storage.deleteAll();
        return json({ ok: true });
    }
    return json({ error: 'not found' }, 404);
  }
}

/// Rate limits by address, for what anyone can do without an account (making one). One object holds them all,
/// in memory: a restart forgets the counts, which only ever lets a few more through.
export class Limits extends DurableObject {
  private limiter = new Limiter();

  async fetch(req: Request): Promise<Response> {
    const b = (await req.json()) as { key: string; limit: number; window: number };
    return json({ ok: this.limiter.hit(String(b.key), Number(b.limit) || 1, Number(b.window) || 60_000) });
  }
}

interface ItemRow {
  id: string; author: string; author_name: string; name: string; car: string; class: string; pi: number;
  swatch: string; created: number; downloads: number; star_sum: number; votes: number; payload: string;
  l_per_100km: number | null; mj_per_km: number | null;
  [key: string]: SqlStorageValue;
}

/// The share hub: builds players shared, their votes and reports. One object, in SQLite.
export class Hub extends DurableObject {
  constructor(ctx: DurableObjectState, env: unknown) {
    super(ctx, env as never);
    this.ctx.storage.sql.exec(`
      CREATE TABLE IF NOT EXISTS items (
        id TEXT PRIMARY KEY, author TEXT NOT NULL, author_name TEXT NOT NULL, name TEXT NOT NULL, car TEXT NOT NULL,
        class TEXT NOT NULL, pi INTEGER NOT NULL, swatch TEXT NOT NULL, fingerprint TEXT NOT NULL UNIQUE,
        payload TEXT NOT NULL, created INTEGER NOT NULL, downloads INTEGER NOT NULL DEFAULT 0,
        star_sum INTEGER NOT NULL DEFAULT 0, votes INTEGER NOT NULL DEFAULT 0, reports INTEGER NOT NULL DEFAULT 0,
        hidden INTEGER NOT NULL DEFAULT 0, l_per_100km REAL, mj_per_km REAL);
      CREATE INDEX IF NOT EXISTS items_author ON items (author, created);
      CREATE INDEX IF NOT EXISTS items_efficient ON items (class, mj_per_km);
      CREATE INDEX IF NOT EXISTS items_downloads ON items (hidden, downloads DESC, created DESC);
      CREATE INDEX IF NOT EXISTS items_created ON items (hidden, created DESC);
      CREATE TABLE IF NOT EXISTS votes (item TEXT NOT NULL, voter TEXT NOT NULL, stars INTEGER NOT NULL, PRIMARY KEY (item, voter));
      CREATE TABLE IF NOT EXISTS reports (item TEXT NOT NULL, reporter TEXT NOT NULL, PRIMARY KEY (item, reporter));
    `);
  }

  private sql<T extends Record<string, SqlStorageValue>>(q: string, ...args: SqlStorageValue[]): T[] {
    return this.ctx.storage.sql.exec<T>(q, ...args).toArray();
  }

  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const cols = 'id, author, author_name, name, car, class, pi, swatch, created, downloads, star_sum, votes, l_per_100km, mj_per_km';
    switch (url.pathname) {
      case '/list': {
        const q = hubQuery(url.searchParams);
        const where = ['hidden = 0'];
        const args: SqlStorageValue[] = [];
        if (q.cls) { where.push('class = ?'); args.push(q.cls); }
        if (q.car) { where.push('car = ?'); args.push(q.car); }
        if (q.q) {
          const pat = `%${escapeLike(q.q)}%`;
          where.push("(name LIKE ? ESCAPE '\\' OR author_name LIKE ? ESCAPE '\\')");
          args.push(pat, pat);
        }
        const author = url.searchParams.get('author');
        if (author && /^[0-9a-f]{32}$/.test(author)) { where.push('author = ?'); args.push(author); }
        if (q.sort === 'efficient') where.push('mj_per_km IS NOT NULL');
        const order = q.sort === 'new' ? 'created DESC'
          : q.sort === 'efficient' ? 'mj_per_km ASC, created ASC'
          : q.sort === 'downloads' ? 'downloads DESC, created DESC'
          : `(star_sum + ${PRIOR_STARS * PRIOR_VOTES}.0) / (votes + ${PRIOR_VOTES}) DESC, created DESC`;
        const rows = this.sql<ItemRow>(`SELECT ${cols} FROM items WHERE ${where.join(' AND ')} ORDER BY ${order} LIMIT ? OFFSET ?`,
          ...args, PAGE + 1, q.offset);
        return json({ items: rows.slice(0, PAGE), more: rows.length > PAGE });
      }
      case '/item': {
        const row = this.sql<ItemRow>(`SELECT ${cols}, payload FROM items WHERE id = ? AND hidden = 0`, url.searchParams.get('id') ?? '')[0];
        if (!row) return json({ error: 'That build is no longer shared.' }, 404);
        if (url.searchParams.get('get') === '1') this.sql('UPDATE items SET downloads = downloads + 1 WHERE id = ?', row.id);
        const { payload, ...rest } = row;
        return json({ ...rest, payload: JSON.parse(String(payload)) });
      }
      case '/download': {
        const b = (await req.json()) as { id: string };
        this.sql('UPDATE items SET downloads = downloads + 1 WHERE id = ? AND hidden = 0', String(b.id ?? ''));
        return json({ ok: true });
      }
      case '/precheck': {
        // Fast check before running synchronous WASM hub_check: daily quota and duplicate fingerprint.
        const b = (await req.json()) as { author: string; fingerprint: string };
        const now = Date.now();
        const today = this.sql<{ n: number }>('SELECT COUNT(*) AS n FROM items WHERE author = ? AND created > ?', b.author, now - 86_400_000)[0].n;
        if (today >= UPLOADS_PER_DAY) return json({ error: `You can share ${UPLOADS_PER_DAY} builds a day. Try again tomorrow.` }, 429);
        const same = this.sql<{ id: string }>('SELECT id FROM items WHERE fingerprint = ?', b.fingerprint)[0];
        if (same) return json({ error: 'That build is already in the hub.', id: same.id }, 409);
        return json({ ok: true });
      }
      case '/publish': {
        const b = (await req.json()) as { author: string; authorName: string; payload: HubPayload; check: { car: string; class: string; pi: number; l_per_100km?: number; mj_per_km?: number } };
        const now = Date.now();
        const today = this.sql<{ n: number }>('SELECT COUNT(*) AS n FROM items WHERE author = ? AND created > ?', b.author, now - 86_400_000)[0].n;
        if (today >= UPLOADS_PER_DAY) return json({ error: `You can share ${UPLOADS_PER_DAY} builds a day. Try again tomorrow.` }, 429);
        const fp = await buildFingerprint(b.payload);
        const same = this.sql<{ id: string }>('SELECT id FROM items WHERE fingerprint = ?', fp)[0];
        if (same) return json({ error: 'That build is already in the hub.', id: same.id }, 409);
        const id = itemId();
        const p = b.payload.paint;
        this.sql(`INSERT INTO items (id, author, author_name, name, car, class, pi, swatch, fingerprint, payload, created,
          l_per_100km, mj_per_km) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
          id, b.author, b.authorName, b.payload.name, b.check.car, b.check.class, b.check.pi,
          JSON.stringify({ paint: p.paint, pattern: p.pattern, stripe: p.stripe }), fp, JSON.stringify(b.payload), now,
          b.check.l_per_100km ?? null, b.check.mj_per_km ?? null);
        return json({ id });
      }
      case '/rate': {
        const b = (await req.json()) as { voter: string; created: number; item: string; stars: number };
        const item = this.sql<{ author: string }>('SELECT author FROM items WHERE id = ? AND hidden = 0', b.item)[0];
        if (!item) return json({ error: 'That build is no longer shared.' }, 404);
        const why = voteRefusal({ id: b.voter, created: b.created }, item.author, b.stars);
        if (why) return json({ error: why }, 403);
        this.sql('INSERT INTO votes (item, voter, stars) VALUES (?, ?, ?) ON CONFLICT (item, voter) DO UPDATE SET stars = excluded.stars',
          b.item, b.voter, b.stars);
        const t = this.sql<{ s: number; n: number }>('SELECT COALESCE(SUM(stars), 0) AS s, COUNT(*) AS n FROM votes WHERE item = ?', b.item)[0];
        this.sql('UPDATE items SET star_sum = ?, votes = ? WHERE id = ?', t.s, t.n, b.item);
        return json({ star_sum: t.s, votes: t.n });
      }
      case '/report': {
        const b = (await req.json()) as { reporter: string; created: number; item: string };
        const item = this.sql<{ author: string }>('SELECT author FROM items WHERE id = ?', b.item)[0];
        if (!item) return json({ error: 'That build is no longer shared.' }, 404);
        const why = reportRefusal({ id: b.reporter, created: Number(b.created) }, item.author);
        if (why) return json({ error: why }, 403);
        this.sql('INSERT OR IGNORE INTO reports (item, reporter) VALUES (?, ?)', b.item, b.reporter);
        const n = this.sql<{ n: number }>('SELECT COUNT(*) AS n FROM reports WHERE item = ?', b.item)[0].n;
        this.sql('UPDATE items SET reports = ?, hidden = ? WHERE id = ?', n, n >= HIDE_AFTER_REPORTS ? 1 : 0, b.item);
        return json({ ok: true });
      }
      case '/remove': {
        const b = (await req.json()) as { author: string; item: string };
        const gone = this.sql<{ id: string }>('DELETE FROM items WHERE id = ? AND author = ? RETURNING id', b.item, b.author).length;
        if (!gone) return json({ error: 'Only the player who shared a build can take it down.' }, 403);
        this.sql('DELETE FROM votes WHERE item = ?', b.item);
        this.sql('DELETE FROM reports WHERE item = ?', b.item);
        return json({ ok: true });
      }
      case '/forget': {
        // An account was deleted: its builds, votes and reports go with it.
        const b = (await req.json()) as { author: string };
        const items = this.sql<{ id: string }>('DELETE FROM items WHERE author = ? RETURNING id', b.author);
        for (const i of items) { this.sql('DELETE FROM votes WHERE item = ?', i.id); this.sql('DELETE FROM reports WHERE item = ?', i.id); }
        const voted = this.sql<{ item: string }>('DELETE FROM votes WHERE voter = ? RETURNING item', b.author);
        for (const v of voted) {
          const t = this.sql<{ s: number; n: number }>('SELECT COALESCE(SUM(stars), 0) AS s, COUNT(*) AS n FROM votes WHERE item = ?', v.item)[0];
          this.sql('UPDATE items SET star_sum = ?, votes = ? WHERE id = ?', t.s, t.n, v.item);
        }
        const reported = this.sql<{ item: string }>('DELETE FROM reports WHERE reporter = ? RETURNING item', b.author);
        for (const r of reported) {
          const n = this.sql<{ n: number }>('SELECT COUNT(*) AS n FROM reports WHERE item = ?', r.item)[0].n;
          this.sql('UPDATE items SET reports = ?, hidden = ? WHERE id = ?', n, n >= HIDE_AFTER_REPORTS ? 1 : 0, r.item);
        }
        return json({ ok: true });
      }
    }
    return json({ error: 'not found' }, 404);
  }
}

/// The daily challenge's and the weekly event's boards, and the queue of runs waiting to be judged. A run is judged
/// here a slice at a time (`JUDGE_SLICE` ticks per alarm), so no single request needs more CPU than the free Workers
/// plan gives; the browser has already timed the run itself, so the wait only holds up its place on the board.
export class Daily extends DurableObject {
  /// The run being judged, kept between alarms (if the object is evicted, the run starts again from its inputs).
  private judging: { ticket: number; judge: RunJudge } | null = null;
  /// Ticks replayed per alarm, and alarms a day (global and per player; see `judgeLimits`).
  private limits: { ticks: number; perDay: number; perPlayer: number };
  /// Daily alarms allowed from one IP address (for signed-in traffic; unauthenticated is capped at `limits.perPlayer`).
  private ipLimit: number;
  /// Last time finished queue entries were pruned.
  private lastPrune = 0;

  constructor(ctx: DurableObjectState, env: unknown) {
    super(ctx, env as never);
    const e = (env ?? {}) as Record<string, unknown>;
    this.limits = judgeLimits(e);
    this.ipLimit = judgeIpLimit(e, this.limits);
    this.ctx.storage.sql.exec(`
      CREATE TABLE IF NOT EXISTS runs (
        day INTEGER NOT NULL, pid TEXT NOT NULL, name TEXT NOT NULL, time REAL NOT NULL, laps TEXT NOT NULL,
        at INTEGER NOT NULL, PRIMARY KEY (day, pid));
      CREATE INDEX IF NOT EXISTS runs_board ON runs (day, time);
      CREATE TABLE IF NOT EXISTS wruns (
        week INTEGER NOT NULL, pid TEXT NOT NULL, code TEXT NOT NULL, name TEXT NOT NULL, time REAL NOT NULL,
        laps TEXT NOT NULL, inputs TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (week, pid));
      CREATE INDEX IF NOT EXISTS wruns_board ON wruns (week, time);
      CREATE INDEX IF NOT EXISTS wruns_code ON wruns (week, code);
      CREATE TABLE IF NOT EXISTS queue (
        id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, ev INTEGER NOT NULL, pid TEXT NOT NULL,
        code TEXT NOT NULL, name TEXT NOT NULL, inputs TEXT NOT NULL, at INTEGER NOT NULL, ticks INTEGER NOT NULL,
        result TEXT, ip_key TEXT NOT NULL DEFAULT '', quota_key TEXT NOT NULL DEFAULT '', authed INTEGER NOT NULL DEFAULT 0);
      CREATE INDEX IF NOT EXISTS queue_pending ON queue (pid, result);
      CREATE INDEX IF NOT EXISTS queue_finished ON queue (at) WHERE result IS NOT NULL;
      CREATE TABLE IF NOT EXISTS budget (day INTEGER PRIMARY KEY, used INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS player_budget (day INTEGER NOT NULL, pid TEXT NOT NULL, used INTEGER NOT NULL, PRIMARY KEY (day, pid));
      CREATE TABLE IF NOT EXISTS ip_budget (day INTEGER NOT NULL, ip_key TEXT NOT NULL, used INTEGER NOT NULL, PRIMARY KEY (day, ip_key));
    `);
    const cols = new Set(
      this.ctx.storage.sql.exec<{ name: string }>('PRAGMA table_info(queue)').toArray().map((c) => String(c.name)),
    );
    if (!cols.has('ip_key')) {
      this.ctx.storage.sql.exec("ALTER TABLE queue ADD COLUMN ip_key TEXT NOT NULL DEFAULT ''");
    }
    if (!cols.has('quota_key')) {
      this.ctx.storage.sql.exec("ALTER TABLE queue ADD COLUMN quota_key TEXT NOT NULL DEFAULT ''");
    }
    if (!cols.has('authed')) {
      this.ctx.storage.sql.exec('ALTER TABLE queue ADD COLUMN authed INTEGER NOT NULL DEFAULT 0');
    }
    this.ctx.storage.sql.exec(`
      CREATE INDEX IF NOT EXISTS queue_pending_ip ON queue (ip_key, result);
      CREATE INDEX IF NOT EXISTS queue_pending_quota ON queue (quota_key, result);
    `);
  }

  private pruneFinished(now = Date.now(), force = false) {
    if (!force && now - this.lastPrune < 60_000) return;
    this.lastPrune = now;
    const sql = this.ctx.storage.sql;
    const today = dayOf(now);
    sql.exec('DELETE FROM budget WHERE day < ?', today - 2);
    sql.exec('DELETE FROM player_budget WHERE day < ?', today - 2);
    sql.exec('DELETE FROM ip_budget WHERE day < ?', today - 2);
    // Results are kept an hour for browsers to collect.
    sql.exec('DELETE FROM queue WHERE result IS NOT NULL AND at < ?', now - 3_600_000);
  }

  private board(day: number, pid: string): DailyBoard {
    const sql = this.ctx.storage.sql;
    const top = sql.exec<{ name: string; time: number }>('SELECT name, time FROM runs WHERE day = ? ORDER BY time, at LIMIT ?', day, TOP).toArray()
      .map((r) => ({ name: String(r.name), time: Number(r.time) }));
    const entries = Number(sql.exec<{ n: number }>('SELECT COUNT(*) AS n FROM runs WHERE day = ?', day).one().n);
    const mine = pid ? sql.exec<{ time: number; at: number }>('SELECT time, at FROM runs WHERE day = ? AND pid = ?', day, pid).toArray()[0] : undefined;
    let me: DailyBoard['me'] = null;
    if (mine) {
      const ahead = Number(sql.exec<{ n: number }>('SELECT COUNT(*) AS n FROM runs WHERE day = ? AND (time < ? OR (time = ? AND at < ?))',
        day, mine.time, mine.time, mine.at).one().n);
      me = { time: Number(mine.time), rank: ahead + 1 };
    }
    return { day, top, entries, me };
  }

  /// A weekly time's place on its board.
  private weekRank(week: number, time: number, at: number): number {
    return Number(this.ctx.storage.sql.exec<{ n: number }>('SELECT COUNT(*) AS n FROM wruns WHERE week = ? AND (time < ? OR (time = ? AND at < ?))',
      week, time, time, at).one().n) + 1;
  }

  private weekBoard(week: number, pid: string, friends: string[]): WeekBoard {
    const sql = this.ctx.storage.sql;
    const top = sql.exec<{ name: string; code: string; time: number }>('SELECT name, code, time FROM wruns WHERE week = ? ORDER BY time, at LIMIT ?', week, WEEK_TOP)
      .toArray().map((r) => ({ name: String(r.name), code: String(r.code), time: Number(r.time) }));
    const entries = Number(sql.exec<{ n: number }>('SELECT COUNT(*) AS n FROM wruns WHERE week = ?', week).one().n);
    const mine = pid ? sql.exec<{ time: number; at: number; code: string }>('SELECT time, at, code FROM wruns WHERE week = ? AND pid = ?', week, pid).toArray()[0] : undefined;
    const me = mine ? { time: Number(mine.time), rank: this.weekRank(week, Number(mine.time), Number(mine.at)), code: String(mine.code) } : null;
    const out: WeekBoard['friends'] = [];
    for (const code of friends) {
      const r = sql.exec<{ name: string; time: number; at: number }>('SELECT name, time, at FROM wruns WHERE week = ? AND code = ? ORDER BY time LIMIT 1', week, code).toArray()[0];
      if (r) out.push({ name: String(r.name), code, time: Number(r.time), rank: this.weekRank(week, Number(r.time), Number(r.at)) });
    }
    out.sort((a, b) => a.time - b.time);
    return { week, top, entries, me, friends: out };
  }

  /// Keep a judged run if it beats the player's best for its day or week. Answers whether it did, and its place.
  private keep(q: QueuedRunMeta, time: number, laps: number[]): { better: boolean; rank: number; entries: number } {
    const sql = this.ctx.storage.sql;
    const now = Date.now();
    if (q.kind === 'daily') {
      const old = sql.exec<{ time: number }>('SELECT time FROM runs WHERE day = ? AND pid = ?', q.ev, q.pid).toArray()[0];
      const better = !old || time < Number(old.time);
      if (better) {
        sql.exec('INSERT OR REPLACE INTO runs (day, pid, name, time, laps, at) VALUES (?, ?, ?, ?, ?, ?)', q.ev, q.pid, q.name, time, JSON.stringify(laps), now);
      } else {
        sql.exec('UPDATE runs SET name = ? WHERE day = ? AND pid = ?', q.name, q.ev, q.pid);
      }
      sql.exec('DELETE FROM runs WHERE day < ?', q.ev - KEEP_DAYS);
      const b = this.board(q.ev, q.pid);
      return { better, rank: b.me?.rank ?? 0, entries: b.entries };
    }
    const old = sql.exec<{ time: number }>('SELECT time FROM wruns WHERE week = ? AND pid = ?', q.ev, q.pid).toArray()[0];
    const better = !old || time < Number(old.time);
    if (better) {
      const row = sql.exec<{ inputs: string }>('SELECT inputs FROM queue WHERE id = ?', q.id).toArray()[0];
      const inputs = row ? String(row.inputs) : '';
      if (!inputs) throw new Error('that run is not readable');
      sql.exec('INSERT OR REPLACE INTO wruns (week, pid, code, name, time, laps, inputs, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
        q.ev, q.pid, q.code, q.name, time, JSON.stringify(laps), inputs, now);
    } else {
      sql.exec('UPDATE wruns SET name = ? WHERE week = ? AND pid = ?', q.name, q.ev, q.pid);
    }
    sql.exec('DELETE FROM wruns WHERE week < ?', q.ev - KEEP_WEEKS);
    const b = this.weekBoard(q.ev, q.pid, []);
    return { better, rank: b.me?.rank ?? 0, entries: b.entries };
  }

  private waiting(): number {
    return Number(this.ctx.storage.sql.exec<{ n: number }>('SELECT COUNT(*) AS n FROM queue WHERE result IS NULL').one().n);
  }

  private playerUsed(day: number, pid: string): number {
    return Number(this.ctx.storage.sql.exec<{ used: number }>('SELECT used FROM player_budget WHERE day = ? AND pid = ?', day, pid).toArray()[0]?.used ?? 0);
  }

  private ipUsed(day: number, ipKey: string): number {
    return Number(this.ctx.storage.sql.exec<{ used: number }>('SELECT used FROM ip_budget WHERE day = ? AND ip_key = ?', day, ipKey).toArray()[0]?.used ?? 0);
  }

  private ticket(id: number): Ticket {
    this.pruneFinished();
    const sql = this.ctx.storage.sql;
    const q = sql.exec<{ id: number; result: string | null; ticks: number }>('SELECT id, result, ticks FROM queue WHERE id = ?', id).toArray()[0];
    if (!q) return { state: 'gone' };
    if (q.result) return JSON.parse(String(q.result)) as Ticket;
    const ahead = Number(sql.exec<{ n: number }>('SELECT COUNT(*) AS n FROM queue WHERE result IS NULL AND id < ?', id).one().n);
    let at = 0;
    if (this.judging?.ticket === id) {
      try {
        at = JSON.parse(this.judging.judge.step(0)).at ?? 0;
      } catch {
        at = 0;
      }
    }
    const used = Number(sql.exec<{ used: number }>('SELECT used FROM budget WHERE day = ?', dayOf(Date.now())).toArray()[0]?.used ?? 0);
    return { state: 'wait', ahead, at, of: Number(q.ticks), tomorrow: used >= this.limits.perDay };
  }

  /// The player's best for an event so far, s (Infinity if none).
  private best(kind: string, ev: number, pid: string): number {
    const r = kind === 'daily'
      ? this.ctx.storage.sql.exec<{ time: number }>('SELECT time FROM runs WHERE day = ? AND pid = ?', ev, pid).toArray()[0]
      : this.ctx.storage.sql.exec<{ time: number }>('SELECT time FROM wruns WHERE week = ? AND pid = ?', ev, pid).toArray()[0];
    return r ? Number(r.time) : Infinity;
  }

  /// Judge the next slice of the oldest waiting run; come back for the next slice until the queue is empty. Stops
  /// for the day once the day's alarms are spent (the free plan's requests are shared with the race rooms).
  async alarm() {
    const sql = this.ctx.storage.sql;
    const now = Date.now();
    const today = dayOf(now);
    const used = Number(sql.exec<{ used: number }>('SELECT used FROM budget WHERE day = ?', today).toArray()[0]?.used ?? 0);
    if (used >= this.limits.perDay) {
      await this.ctx.storage.setAlarm((today + 1) * DAY_MS + 1000);
      return;
    }
    sql.exec('INSERT INTO budget (day, used) VALUES (?, 1) ON CONFLICT (day) DO UPDATE SET used = used + 1', today);
    this.pruneFinished(now, false);
    const q = sql.exec('SELECT id, kind, ev, pid, code, name, ip_key, quota_key, authed FROM queue WHERE result IS NULL ORDER BY id LIMIT 1').toArray()[0] as unknown as QueuedRunMeta | undefined;
    if (!q) {
      this.judging?.judge.free();
      this.judging = null;
      return;
    }
    const quotaKey = String(q.quota_key || q.pid);
    const ipKey = String(q.ip_key || '');
    const ipLimit = Number(q.authed) ? this.ipLimit : this.limits.perPlayer;
    const playerOver = this.playerUsed(today, quotaKey) >= this.limits.perPlayer;
    const ipOver = ipKey !== '' && this.ipUsed(today, ipKey) >= ipLimit;
    if (playerOver || ipOver) {
      if (this.judging?.ticket === Number(q.id)) {
        try { this.judging.judge.free(); } catch { /* poisoned */ }
        this.judging = null;
      }
      const fail: Ticket = {
        state: 'done',
        ok: false,
        error: playerOver
          ? 'You have used your daily run-checking allowance. Try again tomorrow.'
          : 'Too many runs have been checked from here today. Try again tomorrow.',
      };
      sql.exec('UPDATE queue SET result = ?, inputs = ?, at = ? WHERE id = ?', JSON.stringify(fail), '', Date.now(), q.id);
      if (this.waiting() > 0) await this.ctx.storage.setAlarm(Date.now());
      return;
    }
    sql.exec('INSERT INTO player_budget (day, pid, used) VALUES (?, ?, 1) ON CONFLICT (day, pid) DO UPDATE SET used = used + 1', today, quotaKey);
    if (ipKey) {
      sql.exec('INSERT INTO ip_budget (day, ip_key, used) VALUES (?, ?, 1) ON CONFLICT (day, ip_key) DO UPDATE SET used = used + 1', today, ipKey);
    }
    let result: Ticket | null = null;
    if (this.judging?.ticket !== Number(q.id)) {
      try { this.judging?.judge.free(); } catch { /* poisoned */ }
      this.judging = null;
      const row = sql.exec<{ inputs: string }>('SELECT inputs FROM queue WHERE id = ?', q.id).toArray()[0];
      const inputs = row ? decodeInputs(String(row.inputs)) : null;
      try {
        if (!inputs) throw new Error('that run is not readable');
        this.judging = { ticket: Number(q.id), judge: new RunJudge(String(q.kind), Number(q.ev), inputs) };
      } catch (e) {
        result = { state: 'done', ok: false, error: e instanceof Error ? e.message : String(e) };
      }
    }
    // Step the first slice right away during the creation alarm (and every subsequent alarm).
    if (!result && this.judging) {
      try {
        const r = JSON.parse(this.judging.judge.step(this.limits.ticks)) as { done: boolean; ok?: boolean; time?: number; laps?: number[]; error?: string };
        if (r.done) {
          this.judging.judge.free();
          this.judging = null;
          if (r.ok) result = { state: 'done', ok: true, time: r.time!, ...this.keep({ ...q, id: Number(q.id), ev: Number(q.ev) }, r.time!, r.laps ?? []) };
          else result = { state: 'done', ok: false, error: r.error ?? 'the run did not count' };
        }
      } catch (e) {
        try { this.judging?.judge.free(); } catch { /* poisoned */ }
        this.judging = null;
        result = { state: 'done', ok: false, error: e instanceof Error ? e.message : 'that run could not be judged' };
      }
    }
    if (result) sql.exec('UPDATE queue SET result = ?, inputs = ?, at = ? WHERE id = ?', JSON.stringify(result), '', Date.now(), q.id);
    if (!result || this.waiting() > 0) await this.ctx.storage.setAlarm(Date.now());
  }

  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const p = url.searchParams;
    switch (url.pathname) {
      case '/board':
        return json(this.board(Number(p.get('day')), p.get('pid') ?? ''));
      case '/week':
        return json(this.weekBoard(Number(p.get('week')), p.get('pid') ?? '', cleanCodes(p.get('friends'))));
      case '/ghost': {
        // A weekly run's inputs, by friend code (the browser replays them into a ghost).
        const r = this.ctx.storage.sql.exec<{ name: string; time: number; inputs: string }>(
          'SELECT name, time, inputs FROM wruns WHERE week = ? AND code = ? ORDER BY time LIMIT 1', Number(p.get('week')), p.get('code') ?? '').toArray()[0];
        return r ? json({ name: String(r.name), time: Number(r.time), inputs: String(r.inputs) }) : json({ error: 'no such run' }, 404);
      }
      case '/queue': {
        const b = (await req.json()) as QueuedRun & { ticks: number; claim: number; ipKey?: string; quotaKey?: string; authed?: boolean };
        const now = Date.now();
        this.pruneFinished(now);
        // The browser has timed the run itself: one that can't beat the player's best isn't worth replaying here.
        const best = this.best(b.kind, b.ev, b.pid);
        if (b.claim > 0 && b.claim >= best) {
          const rank = b.kind === 'daily' ? this.board(b.ev, b.pid).me : this.weekBoard(b.ev, b.pid, []).me;
          const entries = b.kind === 'daily' ? this.board(b.ev, '').entries : this.weekBoard(b.ev, '', []).entries;
          return json({ ticket: 0, state: 'done', ok: true, time: b.claim, better: false, rank: rank?.rank ?? 0, entries });
        }
        const ipKey = typeof b.ipKey === 'string' ? b.ipKey : '';
        const authed = Boolean(b.authed);
        const quotaKey = typeof b.quotaKey === 'string' && b.quotaKey ? b.quotaKey : (ipKey && !authed ? ipKey : b.pid);
        const pendingMine = Number(this.ctx.storage.sql.exec<{ n: number }>(
          'SELECT COUNT(*) AS n FROM queue WHERE pid = ? AND result IS NULL', b.pid).one().n);
        if (pendingMine >= MAX_PENDING_PER_PLAYER) {
          return json({ error: 'You already have runs waiting to be checked. Wait for them to finish.' }, 429);
        }
        if (quotaKey !== b.pid) {
          const pendingQuota = Number(this.ctx.storage.sql.exec<{ n: number }>(
            'SELECT COUNT(*) AS n FROM queue WHERE quota_key = ? AND result IS NULL', quotaKey).one().n);
          if (pendingQuota >= MAX_PENDING_PER_PLAYER) {
            return json({ error: 'You already have runs waiting to be checked. Wait for them to finish.' }, 429);
          }
        }
        if (ipKey) {
          const pendingIpLimit = authed ? MAX_PENDING_PER_IP : MAX_PENDING_PER_PLAYER;
          const pendingIp = Number(this.ctx.storage.sql.exec<{ n: number }>(
            'SELECT COUNT(*) AS n FROM queue WHERE ip_key = ? AND result IS NULL', ipKey).one().n);
          if (pendingIp >= pendingIpLimit) {
            return json({ error: 'Too many runs from here are waiting to be checked. Wait for them to finish.' }, 429);
          }
        }
        const today = dayOf(now);
        if (this.playerUsed(today, quotaKey) >= this.limits.perPlayer) {
          return json({ error: 'You have used your daily run-checking allowance. Try again tomorrow.' }, 429);
        }
        if (ipKey) {
          const ipLimit = authed ? this.ipLimit : this.limits.perPlayer;
          if (this.ipUsed(today, ipKey) >= ipLimit) {
            return json({ error: 'Too many runs have been checked from here today. Try again tomorrow.' }, 429);
          }
        }
        if (this.waiting() >= MAX_QUEUE) return json({ error: 'Lots of runs are being checked right now. Try again in a minute.' }, 503);
        const id = Number(this.ctx.storage.sql.exec<{ id: number }>(
          'INSERT INTO queue (kind, ev, pid, code, name, inputs, at, ticks, ip_key, quota_key, authed) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id',
          b.kind, b.ev, b.pid, b.code, b.name, b.inputs, now, b.ticks, ipKey, quotaKey, authed ? 1 : 0).one().id);
        if ((await this.ctx.storage.getAlarm()) === null) await this.ctx.storage.setAlarm(now);
        return json({ ticket: id, ...this.ticket(id) });
      }
      case '/ticket':
        return json(this.ticket(Number(p.get('id'))));
      case '/forget': {
        const b = (await req.json()) as { pid: string };
        this.ctx.storage.sql.exec('DELETE FROM runs WHERE pid = ?', b.pid);
        this.ctx.storage.sql.exec('DELETE FROM wruns WHERE pid = ?', b.pid);
        this.ctx.storage.sql.exec('DELETE FROM queue WHERE pid = ?', b.pid);
        this.ctx.storage.sql.exec('DELETE FROM player_budget WHERE pid = ? OR pid = ?', b.pid, `acct:${b.pid}`);
        return json({ ok: true });
      }
    }
    return json({ error: 'not found' }, 404);
  }
}

interface QueuedRunMeta { id: number; kind: string; ev: number; pid: string; code: string; name: string; ip_key?: string; quota_key?: string; authed?: number }
interface QueuedRun extends QueuedRunMeta { inputs: string }
