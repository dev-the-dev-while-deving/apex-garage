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

let dailyClassPromise: Promise<any> | null = null;

async function loadDailyClass() {
  if (!dailyClassPromise) {
    dailyClassPromise = (async () => {
      const { registerHooks } = await import('node:module');
      (globalThis as Record<string, unknown>).__apexTestJudge = () => mockJudgeConfig;
      registerHooks({
        resolve(specifier, context, nextResolve) {
          if (specifier === 'cloudflare:workers') return { url: 'mock:cloudflare:workers', shortCircuit: true };
          if (specifier === '../pkg/apex_online.js') return { url: 'mock:apex_online', shortCircuit: true };
          if ((specifier === './community' || specifier === './daily') && context.parentURL?.endsWith('/objects.ts')) {
            return nextResolve(`${specifier}.ts`, context);
          }
          return nextResolve(specifier, context);
        },
        load(url, context, nextLoad) {
          if (url === 'mock:cloudflare:workers') {
            return {
              format: 'module',
              shortCircuit: true,
              source: 'export class DurableObject { constructor(ctx, env) { this.ctx = ctx; this.env = env; } }',
            };
          }
          if (url === 'mock:apex_online') {
            return {
              format: 'module',
              shortCircuit: true,
              source: `
                export class RunJudge {
                  constructor(kind, ev, inputs) {
                    const cfg = globalThis.__apexTestJudge();
                    cfg.created++;
                    this.cfg = cfg;
                    this.outcome = { ...cfg.outcome };
                    this.total = inputs.length;
                    this.at = 0;
                  }
                  step(n) {
                    this.at = Math.min(this.total, this.at + n);
                    if (this.at >= this.total) return JSON.stringify({ done: true, ...this.outcome });
                    return JSON.stringify({ done: false, at: this.at });
                  }
                  free() {
                    this.cfg.freed++;
                  }
                }
              `,
            };
          }
          return nextLoad(url, context);
        },
      });
      const mod = await import('../src/objects.ts');
      return mod.Daily;
    })();
  }
  return dailyClassPromise;
}

async function createDailyHarness(env: Record<string, unknown> = { JUDGE_TICKS: '25' }, existingDb?: any) {
  const { DatabaseSync } = await import('node:sqlite');
  const Daily = await loadDailyClass();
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
          const maintenanceDelete = /^\s*DELETE\s+FROM\s+(queue|budget|player_budget)\b/i.test(query);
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

test('alarm maintenance prunes queue, budget, and player_budget on a 60-second throttle', async (t) => {
  let now = 20_600 * DAY_MS + 120_000;
  t.mock.method(Date, 'now', () => now);
  mockJudgeConfig = { outcome: { ok: true, time: 59.0, laps: [59.0] }, created: 0, freed: 0 };
  const h = await createDailyHarness({ JUDGE_TICKS: '25' });
  const today = Math.floor(now / DAY_MS);

  const seedStaleRows = () => {
    h.db.prepare('INSERT OR REPLACE INTO budget (day, used) VALUES (?, ?)').run(today - 3, 10);
    h.db.prepare('INSERT OR REPLACE INTO player_budget (day, pid, used) VALUES (?, ?, ?)').run(today - 3, 'p'.repeat(32), 5);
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

  // Alarm 1 at t=0: first prune runs (deletes stale budget, player_budget, and finished queue rows).
  await h.runNextAlarm();
  assert.equal(h.queries.filter((q) => q.maintenanceDelete).length, 3);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM player_budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM queue WHERE result IS NOT NULL').get() as { n: number }).n, 0);

  // Alarm 2 at t=+30s: throttled, zero maintenance deletes run.
  seedStaleRows();
  now += 30_000;
  h.resetQueries();
  await h.runNextAlarm();
  assert.equal(h.queries.filter((q) => q.maintenanceDelete).length, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM budget WHERE day < ?').get(today - 2) as { n: number }).n, 1);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM player_budget WHERE day < ?').get(today - 2) as { n: number }).n, 1);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM queue WHERE result IS NOT NULL').get() as { n: number }).n, 1);

  // Alarm 3 at t=+60s: throttle window elapsed, prune runs again.
  now += 30_000;
  h.resetQueries();
  await h.runNextAlarm();
  assert.equal(h.queries.filter((q) => q.maintenanceDelete).length, 3);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
  assert.equal((h.db.prepare('SELECT COUNT(*) AS n FROM player_budget WHERE day < ?').get(today - 2) as { n: number }).n, 0);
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
