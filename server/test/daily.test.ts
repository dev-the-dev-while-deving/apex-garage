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

// ---------- End-to-end Daily Durable Object + worker quota tests ----------

let hooksInstalled = false;
async function loadWorkerAndObjects() {
  if (!hooksInstalled) {
    hooksInstalled = true;
    const { registerHooks } = await import('node:module');
    const fs = await import('node:fs');
    const path = await import('node:path');
    const { fileURLToPath, pathToFileURL } = await import('node:url');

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
                  this.total = inputs.length;
                  this.at = 0;
                }
                step(ticks) {
                  if (ticks > 0) this.at = Math.min(this.total, this.at + ticks);
                  if (this.at >= this.total) {
                    return JSON.stringify({ done: true, ok: false, error: 'did not finish', at: this.at });
                  }
                  return JSON.stringify({ done: false, at: this.at });
                }
                free() {}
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
