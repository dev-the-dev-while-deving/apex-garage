import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dayOpen, decodeInputs, encodeInputs, weekOf, weekOpen, friendCode, validCode, cleanCodes, DAY_MS, MAX_TICKS, MAX_FRIENDS } from '../src/daily.ts';

test('runs are taken for today, and yesterday only just after midnight', () => {
  const now = 20_000 * DAY_MS + 30 * 60_000; // 00:30
  assert.ok(dayOpen(20_000, now));
  assert.ok(dayOpen(19_999, now));
  assert.ok(!dayOpen(19_999, now + 3_600_000));
  assert.ok(!dayOpen(20_001, now), 'not tomorrow');
  assert.ok(!dayOpen(19_998, now));
  assert.ok(!dayOpen(20_000.5, now));
});

test('inputs round-trip through base64, and junk is refused', () => {
  const inputs = [0, 1, 0xffffffff, 0x0a7f00ff, 123456789];
  assert.deepEqual([...decodeInputs(encodeInputs(inputs))!], inputs);
  assert.equal(decodeInputs(''), null);
  assert.equal(decodeInputs(42), null);
  assert.equal(decodeInputs('***'), null);
  assert.equal(decodeInputs(btoa('abc')), null, 'not whole numbers');
  assert.equal(decodeInputs(encodeInputs(new Uint32Array(MAX_TICKS + 1))), null, 'too long');
  assert.equal(decodeInputs(encodeInputs(new Uint32Array(MAX_TICKS)))!.length, MAX_TICKS);
});

test('weeks run Monday to Sunday, and last week takes runs only in the first hour of Monday', () => {
  // Monday 2026-12-07 is day 20_794; Sunday the 6th is the last day of the week before.
  const monday = 20_794 * DAY_MS;
  assert.equal(weekOf(monday), weekOf(monday + 6 * DAY_MS + DAY_MS - 1));
  assert.equal(weekOf(monday - 1), weekOf(monday) - 1);
  assert.equal(weekOf(0), 0);
  const w = weekOf(monday);
  assert.ok(weekOpen(w, monday + 10 * 60_000));
  assert.ok(weekOpen(w - 1, monday + 10 * 60_000));
  assert.ok(!weekOpen(w - 1, monday + 2 * 3_600_000));
  assert.ok(!weekOpen(w + 1, monday));
  assert.ok(!weekOpen(w + 0.5, monday));
});

test('friend codes are fixed by the player id and well formed', async () => {
  const a = await friendCode('abcdefghijklmnop');
  assert.equal(a, await friendCode('abcdefghijklmnop'));
  assert.notEqual(a, await friendCode('abcdefghijklmnoq'));
  assert.ok(validCode(a), a);
  assert.ok(!validCode('abc'));
  assert.ok(!validCode('ABCDEFG1'), 'no 1s or Os, they read like Is and 0s');
  assert.deepEqual(cleanCodes(`${a.toLowerCase()}, ${a},junk,,`), [a]);
  assert.deepEqual(cleanCodes(null), []);
  const many = Array.from({ length: 80 }, (_, i) => `ABCDEF${'23456789'[i % 8]}${'ABCDEFGHJK'[Math.floor(i / 8)]}`);
  assert.equal(cleanCodes(many.join(',')).length, MAX_FRIENDS);
});

test('judgeLimits enforces global and per-player daily alarm budgets', async () => {
  const { judgeLimits, MAX_PENDING_PER_PLAYER } = await import('../src/daily.ts');
  assert.equal(MAX_PENDING_PER_PLAYER, 2);
  const d = judgeLimits({});
  assert.equal(d.ticks, 25);
  assert.equal(d.perDay, 40_000);
  assert.equal(d.perPlayer, 4_000);
  const custom = judgeLimits({ JUDGE_TICKS: '100', JUDGE_ALARMS_PER_DAY: '500', JUDGE_ALARMS_PER_PLAYER: '9999' });
  assert.deepEqual(custom, { ticks: 100, perDay: 500, perPlayer: 500 });
});

test('judgeIpLimit caps per-IP daily alarms strictly below perDay when possible', async () => {
  const { judgeLimits, judgeIpLimit, MAX_PENDING_PER_IP } = await import('../src/daily.ts');
  assert.equal(MAX_PENDING_PER_IP, 4);
  const d = judgeLimits({});
  assert.equal(judgeIpLimit({}, d), 8_000);
  assert.ok(judgeIpLimit({}, d) < d.perDay);
  assert.equal(judgeIpLimit({ JUDGE_ALARMS_PER_IP: '6000' }, d), 6_000);
  assert.equal(judgeIpLimit({ JUDGE_ALARMS_PER_IP: '999999' }, { perDay: 500, perPlayer: 500 }), 500);
  assert.equal(judgeIpLimit({}, { perDay: 5_000, perPlayer: 4_000 }), 4_999);
});

// ---------- Daily Durable Object regression tests ----------

interface MockJudgeOutcome { ok: boolean; time?: number; laps?: number[]; error?: string }

interface QueryRecord {
  sql: string;
  inputsRead: boolean;
  inputsBytes: number;
  maintenanceDelete: boolean;
}

let mockJudgeConfig: { outcome: MockJudgeOutcome; created: number; freed: number } = {
  outcome: { ok: true, time: 60.5, laps: [60.5] },
  created: 0,
  freed: 0,
};

let hooksInstalled = false;
async function loadWorkerAndObjects() {
  if (!hooksInstalled) {
    hooksInstalled = true;
    const { registerHooks } = await import('node:module');
    const fs = await import('node:fs');
    const path = await import('node:path');
    const { fileURLToPath, pathToFileURL } = await import('node:url');
    (globalThis as Record<string, unknown>).__apexTestJudge = () => mockJudgeConfig;

    registerHooks({
      resolve(specifier, context, nextResolve) {
        if (specifier === 'cloudflare:workers' || specifier.endsWith('/pkg/apex_online.js') || specifier.endsWith('/pkg/apex_online_bg.wasm')) {
          return { shortCircuit: true, url: `mock:${specifier}` };
        }
        if (specifier.startsWith('.') && context.parentURL?.startsWith('file:')) {
          const parentDir = path.dirname(fileURLToPath(context.parentURL));
          const candidate = path.resolve(parentDir, `${specifier}.ts`);
          if (!specifier.endsWith('.ts') && !specifier.endsWith('.js') && fs.existsSync(candidate)) {
            return { shortCircuit: true, url: pathToFileURL(candidate).href };
          }
        }
        return nextResolve(specifier, context);
      },
      load(url, context, nextLoad) {
        if (url === 'mock:cloudflare:workers') {
          return {
            shortCircuit: true,
            format: 'module',
            source: 'export class DurableObject { constructor(ctx, env) { this.ctx = ctx; this.env = env; } }',
          };
        }
        if (url.endsWith('/pkg/apex_online.js')) {
          return {
            shortCircuit: true,
            format: 'module',
            source: `
              export function initSync() {}
              export class RaceReferee {}
              export function track_key() { return '0'.repeat(16); }
              export function hub_check() { return JSON.stringify({ ok: true, car: 'test', class: 'C', pi: 100 }); }
              export function vehicle_class() { return JSON.stringify({ pi: 100, class: 'C' }); }
              export function rebuild_vehicle() { return JSON.stringify({ ok: true, vehicle: '{}', custom: false, class: 'C', pi: 100, parts: 0 }); }
              export function event_info(kind, ev) { return JSON.stringify({ kind, ev }); }
              export class RunJudge {
                constructor(_kind, _ev, inputs) {
                  const cfg = globalThis.__apexTestJudge?.();
                  if (cfg) cfg.created++;
                  this.cfg = cfg ?? null;
                  this.outcome = cfg ? { ...cfg.outcome } : { ok: false, error: 'did not finish' };
                  this.total = inputs.length;
                  this.at = 0;
                }
                step(ticks) {
                  if (ticks > 0) this.at = Math.min(this.total, this.at + ticks);
                  if (this.at >= this.total) {
                    return JSON.stringify({ done: true, ...this.outcome, at: this.at });
                  }
                  return JSON.stringify({ done: false, at: this.at });
                }
                free() {
                  if (this.cfg) this.cfg.freed++;
                }
              }
            `,
          };
        }
        if (url.endsWith('/pkg/apex_online_bg.wasm')) {
          return { shortCircuit: true, format: 'module', source: 'export default {};' };
        }
        return nextLoad(url, context);
      },
    });
  }
  const workerMod = await import('../src/index.ts');
  const objectsMod = await import('../src/objects.ts');
  return { worker: workerMod.default, Daily: objectsMod.Daily, Account: objectsMod.Account, Limits: objectsMod.Limits };
}

async function createDailyHarness(env: Record<string, unknown> = { JUDGE_TICKS: '25' }, existingDb?: any) {
  const { DatabaseSync } = await import('node:sqlite');
  const { Daily } = await loadWorkerAndObjects();
  const db = existingDb ?? new DatabaseSync(':memory:');
  const queries: QueryRecord[] = [];
  let alarm: number | null = null;
  const ctx = {
    storage: {
      sql: {
        exec(query: string, ...args: unknown[]) {
          if (args.length === 0 && query.includes(';')) {
            db.exec(query);
            return { toArray: () => [], one: () => { throw new Error('no rows'); } };
          }
          const stmt = db.prepare(query);
          let rows: Record<string, unknown>[] = [];
          let inputsRead = false;
          let inputsBytes = 0;
          if (stmt.columns().length > 0) {
            rows = stmt.all(...args) as Record<string, unknown>[];
            for (const r of rows) {
              if (Object.prototype.hasOwnProperty.call(r, 'inputs') && typeof r.inputs === 'string') {
                inputsRead = true;
                inputsBytes += r.inputs.length;
              }
            }
          } else {
            stmt.run(...args);
          }
          const maintenanceDelete = /^\s*DELETE\s+FROM\s+(queue|budget|player_budget|ip_budget)\b/i.test(query);
          queries.push({ sql: query, inputsRead, inputsBytes, maintenanceDelete });
          return {
            toArray: () => rows,
            one: () => {
              if (rows.length !== 1) throw new Error(`expected 1 row, got ${rows.length}`);
              return rows[0];
            },
          };
        },
      },
      getAlarm: async () => alarm,
      setAlarm: async (t: number) => { alarm = t; },
    },
  };
  const daily = new Daily(ctx, env);
  return {
    daily,
    db,
    queries,
    getAlarm: () => alarm,
    clearAlarm: () => { alarm = null; },
    resetQueries: () => { queries.length = 0; },
    async runNextAlarm() {
      alarm = null;
      await daily.alarm();
    },
    async drainAlarms() {
      let count = 0;
      while (alarm !== null) {
        alarm = null;
        count++;
        await daily.alarm();
      }
      return count;
    },
    async queueRun(body: Record<string, unknown>) {
      const res = await daily.fetch(new Request('https://daily/queue', {
        method: 'POST',
        body: JSON.stringify(body),
      }));
      return { status: res.status, json: await res.json() as any };
    },
    async getTicket(id: number) {
      const res = await daily.fetch(new Request(`https://daily/ticket?id=${id}`));
      return await res.json() as any;
    },
    async getGhost(week: number, code: string) {
      const res = await daily.fetch(new Request(`https://daily/ghost?week=${week}&code=${code}`));
      return { status: res.status, json: await res.json() as any };
    },
  };
}

test('cached alarm ticks judge a multi-alarm daily run with only one inputs read', async () => {
  mockJudgeConfig = { outcome: { ok: true, time: 58.25, laps: [58.25] }, created: 0, freed: 0 };
  const h = await createDailyHarness({ JUDGE_TICKS: '25' });
  const inputs = encodeInputs(new Uint32Array(200));
  const queued = await h.queueRun({
    kind: 'daily', ev: 20_500, pid: 'a'.repeat(32), code: 'ABCDEFGH', name: 'Driver', inputs, ticks: 200, claim: 0,
  });
  assert.equal(queued.status, 200);
  h.resetQueries();

  const alarms = await h.drainAlarms();
  assert.equal(alarms, 8);
  assert.equal(mockJudgeConfig.created, 1);
  assert.equal(mockJudgeConfig.freed, 1);

  const inputsReads = h.queries.filter((q) => q.inputsRead);
  assert.equal(inputsReads.length, 1, 'inputs should be loaded once on initialization, never on cached ticks');
  assert.equal(inputsReads[0].inputsBytes, inputs.length);

  const ticket = await h.getTicket(queued.json.ticket);
  assert.deepEqual(ticket, { state: 'done', ok: true, time: 58.25, better: true, rank: 1, entries: 1 });
  const row = h.db.prepare('SELECT inputs FROM queue WHERE id = ?').get(queued.json.ticket) as { inputs: string };
  assert.equal(row.inputs, '', 'completed queue row clears stored inputs');
});

test('cold-start after Durable Object eviction loads inputs by primary key and finishes cleanly', async () => {
  mockJudgeConfig = { outcome: { ok: true, time: 61.1, laps: [61.1] }, created: 0, freed: 0 };
  const h1 = await createDailyHarness({ JUDGE_TICKS: '25' });
  const inputs = encodeInputs(new Uint32Array(100));
  const queued = await h1.queueRun({
    kind: 'daily', ev: 20_501, pid: 'b'.repeat(32), code: 'ABCDEFGH', name: 'ColdStart', inputs, ticks: 100, claim: 0,
  });
  h1.resetQueries();

  // Run 2 alarms (50 of 100 ticks) on instance 1.
  await h1.runNextAlarm();
  await h1.runNextAlarm();
  assert.equal(h1.queries.filter((q) => q.inputsRead).length, 1);
  assert.notEqual(h1.getAlarm(), null);

  // Evict instance 1 and recreate Daily against the same SQLite database (this.judging resets to null).
  const h2 = await createDailyHarness({ JUDGE_TICKS: '25' }, h1.db);
  h2.resetQueries();

  // First alarm on evicted instance reloads inputs and starts judging from tick 0; remaining 3 alarms use cache.
  await h2.runNextAlarm();
  assert.equal(h2.queries.filter((q) => q.inputsRead).length, 1);
  const remaining = await h2.drainAlarms();
  assert.equal(remaining, 3);
  assert.equal(h2.queries.filter((q) => q.inputsRead).length, 1);
  assert.equal(mockJudgeConfig.created, 2);

  const ticket = await h2.getTicket(queued.json.ticket);
  assert.equal(ticket.state, 'done');
  assert.equal(ticket.ok, true);
  assert.equal(ticket.time, 61.1);
});

test('weekly personal-best run loads inputs in keep() for ghost persistence while slower run skips it', async () => {
  mockJudgeConfig = { outcome: { ok: true, time: 60.0, laps: [60.0] }, created: 0, freed: 0 };
  const h = await createDailyHarness({ JUDGE_TICKS: '25' });
  const pid = 'c'.repeat(32);
  const code = 'ABCDEFGH';
  const fastInputs = encodeInputs(new Uint32Array(100).fill(0x11223344));

  const q1 = await h.queueRun({
    kind: 'weekly', ev: 2900, pid, code, name: 'GhostDriver', inputs: fastInputs, ticks: 100, claim: 0,
  });
  h.resetQueries();
  assert.equal(await h.drainAlarms(), 4);

  // 1 read to initialize RunJudge + 1 read inside keep() to persist the personal-best ghost.
  const reads1 = h.queries.filter((q) => q.inputsRead);
  assert.equal(reads1.length, 2);
  assert.equal(reads1.reduce((sum, r) => sum + r.inputsBytes, 0), fastInputs.length * 2);

  const ghost1 = await h.getGhost(2900, code);
  assert.equal(ghost1.status, 200);
  assert.deepEqual(ghost1.json, { name: 'GhostDriver', time: 60.0, inputs: fastInputs });

  // A slower weekly run should only read inputs once (for init) and never overwrite the faster ghost.
  mockJudgeConfig = { outcome: { ok: true, time: 64.5, laps: [64.5] }, created: 0, freed: 0 };
  const slowInputs = encodeInputs(new Uint32Array(100).fill(0x55667788));
  const q2 = await h.queueRun({
    kind: 'weekly', ev: 2900, pid, code, name: 'GhostDriverNew', inputs: slowInputs, ticks: 100, claim: 0,
  });
  h.resetQueries();
  assert.equal(await h.drainAlarms(), 4);

  const reads2 = h.queries.filter((q) => q.inputsRead);
  assert.equal(reads2.length, 1, 'slower weekly run must not re-read inputs in keep()');
  const ticket2 = await h.getTicket(q2.json.ticket);
  assert.equal(ticket2.better, false);

  const ghost2 = await h.getGhost(2900, code);
  assert.equal(ghost2.status, 200);
  assert.deepEqual(ghost2.json, { name: 'GhostDriverNew', time: 60.0, inputs: fastInputs });
  assert.equal(q1.status, 200);
});

test('missing or empty inputs during initialization or weekly keep() fails the ticket cleanly', async () => {
  mockJudgeConfig = { outcome: { ok: true, time: 55.0, laps: [55.0] }, created: 0, freed: 0 };
  const h = await createDailyHarness({ JUDGE_TICKS: '25' });

  // Case 1: empty inputs at initialization.
  const emptyId = Number((h.db.prepare(
    'INSERT INTO queue (kind, ev, pid, code, name, inputs, at, ticks) VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id',
  ).get('daily', 20_502, 'd'.repeat(32), 'ABCDEFGH', 'EmptyInit', '', Date.now(), 25) as { id: number }).id);
  await h.runNextAlarm();
  const emptyTicket = await h.getTicket(emptyId);
  assert.deepEqual(emptyTicket, { state: 'done', ok: false, error: 'that run is not readable' });

  // Case 2: inputs cleared before a winning weekly run reaches keep().
  const inputs = encodeInputs(new Uint32Array(50).fill(1));
  const q = await h.queueRun({
    kind: 'weekly', ev: 2901, pid: 'e'.repeat(32), code: 'ABCDEFGJ', name: 'MissingKeep', inputs, ticks: 50, claim: 0,
  });
  // Alarm 1 initializes RunJudge (25/50 ticks).
  await h.runNextAlarm();
  // Simulate missing/cleared inputs before alarm 2 completes and calls keep().
  h.db.prepare('UPDATE queue SET inputs = ? WHERE id = ?').run('', q.json.ticket);
  await h.runNextAlarm();

  const failedTicket = await h.getTicket(q.json.ticket);
  assert.deepEqual(failedTicket, { state: 'done', ok: false, error: 'that run is not readable' });
  const ghost = await h.getGhost(2901, 'ABCDEFGJ');
  assert.equal(ghost.status, 404, 'must not store an empty ghost in wruns');
});

test('alarm maintenance prunes queue, budget, player_budget, and ip_budget on a 60-second throttle', async (t) => {
  let now = 20_600 * DAY_MS + 120_000;
  t.mock.method(Date, 'now', () => now);
  mockJudgeConfig = { outcome: { ok: true, time: 59.0, laps: [59.0] }, created: 0, freed: 0 };
  const h = await createDailyHarness({ JUDGE_TICKS: '25' });
  const today = Math.floor(now / DAY_MS);

  const seedStaleRows = () => {
    h.db.prepare('INSERT OR REPLACE INTO budget (day, used) VALUES (?, ?)').run(today - 3, 10);
    h.db.prepare('INSERT OR REPLACE INTO player_budget (day, pid, used) VALUES (?, ?, ?)').run(today - 3, 'p'.repeat(32), 5);
    h.db.prepare('INSERT OR REPLACE INTO ip_budget (day, ip_key, used) VALUES (?, ?, ?)').run(today - 3, 'ip:test', 5);
    h.db.prepare(
      'INSERT INTO queue (kind, ev, pid, code, name, inputs, at, ticks, result) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)',
    ).run('daily', today - 1, 'p'.repeat(32), 'ABCDEFGH', 'Old', '', now - 3_600_001, 25, '{"state":"done","ok":true}');
  };

  // Seed a pending 100-tick run directly so constructor/queue does not trigger prune before alarm 1.
  const inputs = encodeInputs(new Uint32Array(100));
  h.db.prepare(
    'INSERT INTO queue (kind, ev, pid, code, name, inputs, at, ticks) VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
  ).run('daily', today, 'f'.repeat(32), 'ABCDEFGH', 'Runner', inputs, now, 100);
  seedStaleRows();
  h.resetQueries();

  // Alarm 1 at t=0: first prune runs (deletes stale budget, player_budget, ip_budget, and finished queue rows).
  await h.runNextAlarm();
  assert.equal(h.queries.filter((q) => q.maintenanceDelete).length, 4);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM player_budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM ip_budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM queue WHERE result IS NOT NULL').get() as { n: number }).n, 0);

  // Alarm 2 at t=+30s: throttled, zero maintenance deletes run.
  seedStaleRows();
  now += 30_000;
  h.resetQueries();
  await h.runNextAlarm();
  assert.equal(h.queries.filter((q) => q.maintenanceDelete).length, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM budget WHERE day < ?').get(today - 2) as { n: number }).n, 1);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM player_budget WHERE day < ?').get(today - 2) as { n: number }).n, 1);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM ip_budget WHERE day < ?').get(today - 2) as { n: number }).n, 1);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM queue WHERE result IS NOT NULL').get() as { n: number }).n, 1);

  // Alarm 3 at t=+60s: throttle window elapsed, prune runs again.
  now += 30_000;
  h.resetQueries();
  await h.runNextAlarm();
  assert.equal(h.queries.filter((q) => q.maintenanceDelete).length, 4);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM player_budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM ip_budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM queue WHERE result IS NOT NULL').get() as { n: number }).n, 0);
});

test('finished queue rows are pruned using the queue_finished partial index', async (t) => {
  const now = 20_601 * DAY_MS + 120_000;
  t.mock.method(Date, 'now', () => now);
  const h = await createDailyHarness({ JUDGE_TICKS: '25' });

  const idx = h.db.prepare("SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'queue_finished'").get() as { sql: string } | undefined;
  assert.ok(idx?.sql.includes('WHERE result IS NOT NULL'), 'queue_finished partial index should exist');

  const plan = h.db.prepare('EXPLAIN QUERY PLAN DELETE FROM queue WHERE result IS NOT NULL AND at < ?').all(now - 3_600_000) as { detail: string }[];
  assert.ok(plan.some((p) => p.detail.includes('queue_finished')), `expected queue_finished in query plan, got: ${JSON.stringify(plan)}`);

  // Insert one expired finished row, one recent finished row, and one old pending row.
  const insert = h.db.prepare(
    'INSERT INTO queue (kind, ev, pid, code, name, inputs, at, ticks, result) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)',
  );
  insert.run('daily', 20_601, '1'.repeat(32), 'ABCDEFGH', 'Expired', '', now - 3_600_001, 25, '{"state":"done","ok":true}');
  insert.run('daily', 20_601, '2'.repeat(32), 'ABCDEFGJ', 'Recent', '', now - 1_000, 25, '{"state":"done","ok":true}');
  insert.run('daily', 20_601, '3'.repeat(32), 'ABCDEFGK', 'Pending', encodeInputs(new Uint32Array(50)), now - 7_200_000, 50, null);

  await h.runNextAlarm();
  const names = (h.db.prepare('SELECT name FROM queue ORDER BY id').all() as { name: string }[]).map((r) => r.name);
  assert.deepEqual(names, ['Recent', 'Pending']);
});

// ---------- End-to-end Daily Durable Object + worker quota tests ----------

async function createSqliteStorage() {
  const { DatabaseSync } = await import('node:sqlite');
  const db = new DatabaseSync(':memory:');
  const kv = new Map<string, unknown>();
  let alarmAt: number | null = null;

  const sql = {
    exec<T extends Record<string, unknown>>(query: string, ...args: unknown[]) {
      const trimmed = query.trim();
      const isRead = /^(SELECT|PRAGMA)\b/i.test(trimmed) || /\bRETURNING\b/i.test(trimmed);
      if (args.length === 0 && !isRead) {
        db.exec(query);
        return { toArray: () => [] as T[], one: () => undefined as unknown as T };
      }
      const stmt = db.prepare(query);
      if (isRead) {
        const rows = stmt.all(...(args as any[])) as T[];
        return { toArray: () => rows, one: () => rows[0] };
      }
      stmt.run(...(args as any[]));
      return { toArray: () => [] as T[], one: () => undefined as unknown as T };
    },
  };

  const storage = {
    sql,
    async get<T>(key: string): Promise<T | undefined> { return kv.get(key) as T | undefined; },
    async put(key: string, val: unknown): Promise<void> { kv.set(key, val); },
    async deleteAll(): Promise<void> { kv.clear(); },
    async getAlarm(): Promise<number | null> { return alarmAt; },
    async setAlarm(at: number): Promise<void> { alarmAt = at; },
  };

  return {
    db,
    ctx: { storage } as any,
    getAlarm: () => alarmAt,
    clearAlarm: () => { alarmAt = null; },
  };
}

function makeNamespace<T extends { fetch(req: Request): Promise<Response> }>(factory: (name: string) => T) {
  const instances = new Map<string, T>();
  return {
    idFromName(name: string) { return name; },
    get(id: string) {
      let inst = instances.get(id);
      if (!inst) {
        inst = factory(id);
        instances.set(id, inst);
      }
      return { fetch: (input: RequestInfo | URL, init?: RequestInit) => inst!.fetch(input instanceof Request ? input : new Request(input, init)) };
    },
    instances,
  };
}

async function createTestHarness(envVars: Record<string, string> = {}) {
  mockJudgeConfig = { outcome: { ok: false, error: 'did not finish' }, created: 0, freed: 0 };
  const { worker, Daily, Account, Limits } = await loadWorkerAndObjects();
  const dailyStorage = await createSqliteStorage();
  const dailyObj = new Daily(dailyStorage.ctx, envVars);

  const env: any = {
    ...envVars,
    ACCOUNT: makeNamespace(() => {
      const kv = new Map<string, unknown>();
      return new Account({
        storage: {
          async get(k: string) { return kv.get(k); },
          async put(k: string, v: unknown) { kv.set(k, v); },
          async deleteAll() { kv.clear(); },
        },
      } as any, envVars);
    }),
    LIMITS: makeNamespace(() => new Limits({} as any, envVars)),
    DAILY: {
      idFromName(name: string) { return name; },
      get() {
        return {
          fetch: (input: RequestInfo | URL, init?: RequestInit) =>
            dailyObj.fetch(input instanceof Request ? input : new Request(input, init)),
        };
      },
    },
  };

  async function drainAlarms(maxSteps = 50_000): Promise<number> {
    let steps = 0;
    while (dailyStorage.getAlarm() !== null && steps < maxSteps) {
      const scheduled = dailyStorage.getAlarm()!;
      if (scheduled > Date.now() + 5_000) break; // deferred to tomorrow
      dailyStorage.clearAlarm();
      await dailyObj.alarm();
      steps++;
    }
    return steps;
  }

  return { worker, env, dailyObj, dailyStorage, drainAlarms };
}

test('rotating 17 unclaimed pids from one IP cannot drain JUDGE_ALARMS_PER_DAY or stall other IPs', async () => {
  const { dayOf } = await import('../src/daily.ts');
  const { worker, env, dailyStorage, drainAlarms } = await createTestHarness({
    JUDGE_TICKS: '25',
    JUDGE_ALARMS_PER_DAY: '40000',
    JUDGE_ALARMS_PER_PLAYER: '4000',
  });
  const today = dayOf(Date.now());
  const fullInputs = encodeInputs(new Uint32Array(MAX_TICKS));

  let queued = 0;
  let rejected = 0;
  for (let i = 1; i <= 17; i++) {
    const pid = i.toString(16).padStart(32, '0');
    const res = await worker.fetch(new Request('https://example.test/daily', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'cf-connecting-ip': '203.0.113.10' },
      body: JSON.stringify({ day: today, pid, name: `TEST${i}`, inputs: fullInputs }),
    }), env);
    if (res.status === 200) queued++;
    else if (res.status === 429) rejected++;
    else assert.fail(`unexpected status ${res.status}`);
  }
  assert.equal(queued, 2, 'only MAX_PENDING_PER_PLAYER runs should queue concurrently from one IP');
  assert.equal(rejected, 15, 'remaining rotated-pid submissions from the same IP should be rejected with 429');

  await drainAlarms();

  const globalBudget = dailyStorage.db.prepare('SELECT used FROM budget WHERE day = ?').get(today) as { used: number };
  assert.ok(globalBudget.used < 40_000, `global budget ${globalBudget.used} must stay well below 40000`);
  assert.ok(globalBudget.used <= 4_005, `single IP should be capped near perPlayer (got ${globalBudget.used})`);

  // A fresh pid from the same attacker IP is still rejected after draining because ip_budget is exhausted.
  const followUp = await worker.fetch(new Request('https://example.test/daily', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'cf-connecting-ip': '203.0.113.10' },
    body: JSON.stringify({ day: today, pid: 'f'.repeat(32), name: 'AGAIN', inputs: encodeInputs([0, 0, 0]) }),
  }), env);
  assert.equal(followUp.status, 429);

  // A legitimate player from a different IP is not stalled and has tomorrow === false.
  const legitRes = await worker.fetch(new Request('https://example.test/daily', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'cf-connecting-ip': '198.51.100.20' },
    body: JSON.stringify({ day: today, pid: 'a'.repeat(32), name: 'LEGIT', inputs: encodeInputs(new Uint32Array(100)) }),
  }), env);
  assert.equal(legitRes.status, 200);
  const legitBody = (await legitRes.json()) as { ticket: number; tomorrow: boolean };
  assert.equal(legitBody.tomorrow, false);

  const ticketRes = await worker.fetch(new Request(`https://example.test/run?ticket=${legitBody.ticket}`), env);
  const ticketBody = (await ticketRes.json()) as { state: string; tomorrow?: boolean };
  assert.equal(ticketBody.state, 'wait');
  assert.equal(ticketBody.tomorrow, false);
});

test('authenticated accounts behind a shared NAT get per-account budgets bounded by per-IP ceiling', async () => {
  const { dayOf } = await import('../src/daily.ts');
  const { worker, env, dailyStorage, drainAlarms } = await createTestHarness({
    JUDGE_TICKS: '25',
    JUDGE_ALARMS_PER_DAY: '40000',
    JUDGE_ALARMS_PER_PLAYER: '100',
  });
  const today = dayOf(Date.now());
  const sharedIp = '203.0.113.50';
  const inputs = encodeInputs(new Uint32Array(3_000)); // 120 alarms at 25 ticks/alarm (> perPlayer=100)

  async function makeAccount(n: number) {
    const id = n.toString(16).padStart(32, '0');
    const secret = n.toString(16).padStart(64, 'a');
    const res = await worker.fetch(new Request('https://example.test/account', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'cf-connecting-ip': sharedIp },
      body: JSON.stringify({ id, secret, name: `NAT${n}` }),
    }), env);
    assert.equal(res.status, 200);
    return `${id}.${secret}`;
  }

  const tok1 = await makeAccount(1);
  const tok2 = await makeAccount(2);
  const tok3 = await makeAccount(3);

  // Two accounts on the same NAT can each queue 2 pending runs (total 4 = MAX_PENDING_PER_IP).
  for (const tok of [tok1, tok1, tok2, tok2]) {
    const res = await worker.fetch(new Request('https://example.test/daily', {
      method: 'POST',
      headers: { 'content-type': 'application/json', authorization: `Bearer ${tok}`, 'cf-connecting-ip': sharedIp },
      body: JSON.stringify({ day: today, inputs }),
    }), env);
    assert.equal(res.status, 200);
  }

  // A 3rd account on the same NAT hits MAX_PENDING_PER_IP (4) while those 4 are pending.
  const fifthPending = await worker.fetch(new Request('https://example.test/daily', {
    method: 'POST',
    headers: { 'content-type': 'application/json', authorization: `Bearer ${tok3}`, 'cf-connecting-ip': sharedIp },
    body: JSON.stringify({ day: today, inputs }),
  }), env);
  assert.equal(fifthPending.status, 429);

  await drainAlarms();

  // Both acct1 and acct2 used 100 alarms each => ip_budget reached 200 (2 * perPlayer = ipLimit).
  const ipRow = dailyStorage.db.prepare('SELECT used FROM ip_budget WHERE day = ?').get(today) as { used: number };
  assert.equal(ipRow.used, 200);

  // A 3rd account on the same IP is now blocked by the per-IP daily alarm cap.
  const overIp = await worker.fetch(new Request('https://example.test/daily', {
    method: 'POST',
    headers: { 'content-type': 'application/json', authorization: `Bearer ${tok3}`, 'cf-connecting-ip': sharedIp },
    body: JSON.stringify({ day: today, inputs: encodeInputs([0, 0, 0]) }),
  }), env);
  assert.equal(overIp.status, 429);
});

test('Daily constructor migrates legacy queue table without ip_key/quota_key/authed columns', async () => {
  const { Daily } = await loadWorkerAndObjects();
  const storage = await createSqliteStorage();
  // Create legacy schema matching pre-migration Daily tables.
  storage.db.exec(`
    CREATE TABLE queue (
      id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, ev INTEGER NOT NULL, pid TEXT NOT NULL,
      code TEXT NOT NULL, name TEXT NOT NULL, inputs TEXT NOT NULL, at INTEGER NOT NULL, ticks INTEGER NOT NULL,
      result TEXT);
    INSERT INTO queue (kind, ev, pid, code, name, inputs, at, ticks)
    VALUES ('daily', 20000, '${'b'.repeat(32)}', 'ABCDEFGH', 'OLD', '${encodeInputs(new Uint32Array(25))}', ${Date.now()}, 25);
  `);

  const dailyObj = new Daily(storage.ctx, { JUDGE_TICKS: '25', JUDGE_ALARMS_PER_DAY: '40000' });
  const cols = storage.db.prepare('PRAGMA table_info(queue)').all().map((r: any) => r.name);
  assert.ok(cols.includes('ip_key'));
  assert.ok(cols.includes('quota_key'));
  assert.ok(cols.includes('authed'));

  await dailyObj.alarm();
  const row = storage.db.prepare('SELECT result FROM queue WHERE id = 1').get() as { result: string };
  assert.ok(row.result, 'legacy queued row should be judged cleanly after migration');
});
