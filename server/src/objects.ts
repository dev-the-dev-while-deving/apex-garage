// The community's Durable Objects: player accounts with their saved games, the share hub, and rate limits.
// The request handling that is not tied to Cloudflare lives in community.ts, where it is tested.

import { DurableObject } from 'cloudflare:workers';
import {
  sha256Hex, sameText, cleanName, Limiter, voteRefusal, reportRefusal, hubQuery, buildFingerprint, itemId,
  HIDE_AFTER_REPORTS, PRIOR_STARS, PRIOR_VOTES, type HubPayload,
} from './community';
import { KEEP_DAYS, TOP, type DailyBoard } from './daily';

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
        if (q.q) { where.push('(name LIKE ? OR author_name LIKE ?)'); args.push(`%${q.q}%`, `%${q.q}%`); }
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
        // An account was deleted: its builds and votes go with it.
        const b = (await req.json()) as { author: string };
        const items = this.sql<{ id: string }>('DELETE FROM items WHERE author = ? RETURNING id', b.author);
        for (const i of items) { this.sql('DELETE FROM votes WHERE item = ?', i.id); this.sql('DELETE FROM reports WHERE item = ?', i.id); }
        const voted = this.sql<{ item: string }>('DELETE FROM votes WHERE voter = ? RETURNING item', b.author);
        for (const v of voted) {
          const t = this.sql<{ s: number; n: number }>('SELECT COALESCE(SUM(stars), 0) AS s, COUNT(*) AS n FROM votes WHERE item = ?', v.item)[0];
          this.sql('UPDATE items SET star_sum = ?, votes = ? WHERE id = ?', t.s, t.n, v.item);
        }
        return json({ ok: true });
      }
    }
    return json({ error: 'not found' }, 404);
  }
}

/// The daily challenge's boards: each player's best judged run per day (the routes judge the run first).
export class Daily extends DurableObject {
  constructor(ctx: DurableObjectState, env: unknown) {
    super(ctx, env as never);
    this.ctx.storage.sql.exec(`
      CREATE TABLE IF NOT EXISTS runs (
        day INTEGER NOT NULL, pid TEXT NOT NULL, name TEXT NOT NULL, time REAL NOT NULL, laps TEXT NOT NULL,
        at INTEGER NOT NULL, PRIMARY KEY (day, pid));
      CREATE INDEX IF NOT EXISTS runs_board ON runs (day, time);
    `);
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

  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    switch (url.pathname) {
      case '/board':
        return json(this.board(Number(url.searchParams.get('day')), url.searchParams.get('pid') ?? ''));
      case '/put': {
        const b = (await req.json()) as { day: number; pid: string; name: string; time: number; laps: number[] };
        const now = Date.now();
        const old = this.ctx.storage.sql.exec<{ time: number }>('SELECT time FROM runs WHERE day = ? AND pid = ?', b.day, b.pid).toArray()[0];
        const better = !old || b.time < Number(old.time);
        if (better) {
          this.ctx.storage.sql.exec('INSERT OR REPLACE INTO runs (day, pid, name, time, laps, at) VALUES (?, ?, ?, ?, ?, ?)',
            b.day, b.pid, b.name, b.time, JSON.stringify(b.laps), now);
        } else {
          this.ctx.storage.sql.exec('UPDATE runs SET name = ? WHERE day = ? AND pid = ?', b.name, b.day, b.pid);
        }
        this.ctx.storage.sql.exec('DELETE FROM runs WHERE day < ?', b.day - KEEP_DAYS);
        return json({ ...this.board(b.day, b.pid), better });
      }
      case '/forget': {
        const b = (await req.json()) as { pid: string };
        this.ctx.storage.sql.exec('DELETE FROM runs WHERE pid = ?', b.pid);
        return json({ ok: true });
      }
    }
    return json({ error: 'not found' }, 404);
  }
}
