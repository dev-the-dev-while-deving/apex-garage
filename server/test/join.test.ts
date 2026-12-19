import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { resolveJoinVehicle, ratedField, validatePreJoin } from '../src/join.ts';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');

function modifiedMx5With400kgBody(): string {
  const mx5 = JSON.parse(fs.readFileSync(path.join(repoRoot, 'vehicles/mx5-nd2.json'), 'utf8'));
  for (const c of mx5.components) {
    if (c.kind === 'body') c.mass_kg.v = 400;
  }
  return JSON.stringify(mx5);
}

const stubRebuild = (payload: string) => {
  const p = JSON.parse(payload) as { car: string; build: Record<string, string>; parts: Record<string, string> };
  if (p.car !== 'mazda-mx5-nd2-sport-6mt') return JSON.stringify({ ok: false, error: `there is no car "${p.car}"` });
  const custom = Object.keys(p.parts ?? {}).length > 0;
  return JSON.stringify({
    ok: true,
    car: p.car,
    vehicle: `{"rebuilt":"${p.car}","parts":${Object.keys(p.build).length}}`,
    pi: 450,
    class: 'C',
    parts: Object.keys(p.build).length,
    custom,
  });
};

const stubMeasure = () => JSON.stringify({ pi: 620, class: 'A' });

test('raw vehicle JSON is always forced to custom=true even when client sends custom=false', () => {
  const customMx5 = modifiedMx5With400kgBody();
  let rebuildCalled = false;
  const resolved = resolveJoinVehicle(
    {
      t: 'join',
      name: 'Attacker',
      pid: 'a'.repeat(32),
      custom: false,
      vehicle: customMx5,
      laps: 1,
      mode: 'fun',
    },
    (p) => {
      rebuildCalled = true;
      return stubRebuild(p);
    },
    stubMeasure,
  );
  assert.equal(rebuildCalled, false);
  assert.equal(resolved.custom, true);
  assert.equal(resolved.vehicle, customMx5);
  assert.equal(resolved.pi, 620);
  assert.equal(resolved.cls, 'A');
});

test('structured stock/catalogue build rebuilds vehicle server-side and ignores m.vehicle and m.custom', () => {
  const tamperedVehicle = modifiedMx5With400kgBody();
  const resolved = resolveJoinVehicle(
    {
      t: 'join',
      name: 'Legit',
      pid: 'b'.repeat(32),
      custom: true, // client flag ignored in both directions
      car: 'mazda-mx5-nd2-sport-6mt',
      build: { engine: 'engine-v8-5000-crossplane' },
      parts: {},
      vehicle: tamperedVehicle,
    },
    stubRebuild,
    stubMeasure,
  );
  assert.equal(resolved.custom, false);
  assert.notEqual(resolved.vehicle, tamperedVehicle);
  assert.equal(resolved.vehicle, '{"rebuilt":"mazda-mx5-nd2-sport-6mt","parts":1}');
  assert.equal(resolved.pi, 450);
  assert.equal(resolved.cls, 'C');
  assert.equal(resolved.buildLabel, 'tuned');
});

test('structured build with custom parts forces custom=true even when client sends custom=false', () => {
  const customPart = fs
    .readFileSync(path.join(repoRoot, 'parts/engine-v6-3500.json'), 'utf8')
    .replace('engine-v6-3500', 'my-v6');
  const resolved = resolveJoinVehicle(
    {
      t: 'join',
      name: 'Modder',
      pid: 'c'.repeat(32),
      custom: false,
      car: 'mazda-mx5-nd2-sport-6mt',
      build: { engine: 'my-v6' },
      parts: { 'my-v6': customPart },
    },
    stubRebuild,
    stubMeasure,
  );
  assert.equal(resolved.custom, true);
});

test('invalid structured build or non-object parts throws', () => {
  assert.throws(
    () =>
      resolveJoinVehicle(
        { t: 'join', car: 'batmobile', build: {} },
        stubRebuild,
        stubMeasure,
      ),
    /no car/,
  );
  assert.throws(
    () =>
      resolveJoinVehicle(
        { t: 'join', car: 'mazda-mx5-nd2-sport-6mt', build: {}, parts: 'not-an-object' },
        stubRebuild,
        stubMeasure,
      ),
    /parts must be an object/,
  );
});

test('ratedField excludes custom players even if pid is non-empty (defense in depth)', () => {
  const players = [
    { id: 1, pid: 'a'.repeat(32), name: 'Attacker', racing: true, custom: true },
    { id: 2, pid: 'b'.repeat(32), name: 'Legit1', racing: true, custom: false },
    { id: 3, pid: 'c'.repeat(32), name: 'Legit2', racing: true, custom: false },
  ];
  const order = [
    { id: 1, finish: 45.0 },
    { id: 2, finish: 60.0 },
    { id: 3, finish: 61.0 },
  ];
  const field = ratedField(order, players);
  assert.equal(field.length, 2);
  assert.deepEqual(
    field.map((f) => f.pid),
    ['b'.repeat(32), 'c'.repeat(32)],
  );
});

test('validatePreJoin rejects malformed track and vehicle payloads before WASM physics', () => {
  // Empty / omitted track is valid for the first player (uses default test loop).
  assert.equal(validatePreJoin({ t: 'join', name: 'Host', vehicle: '{"id":"mx5"}' }, true), null);
  assert.equal(validatePreJoin({ t: 'join', name: 'Host', track: '', vehicle: '{"id":"mx5"}' }, true), null);
  assert.equal(
    validatePreJoin({ t: 'join', name: 'Host', track: '{"control_points":[[0,0],[10,0],[10,10]]}' }, true),
    null,
  );

  // Malformed track on first player is rejected.
  assert.match(validatePreJoin({ t: 'join', track: '{bad', vehicle: '{"id":"mx5"}' }, true) ?? '', /track/);
  assert.match(validatePreJoin({ t: 'join', track: '{"control_points":[]}', vehicle: '{"id":"mx5"}' }, true) ?? '', /track/);
  assert.match(validatePreJoin({ t: 'join', track: 123, vehicle: '{"id":"mx5"}' }, true) ?? '', /track/);

  // Track is ignored for subsequent players.
  assert.equal(validatePreJoin({ t: 'join', track: '{bad', vehicle: '{"id":"mx5"}' }, false), null);

  // Malformed raw vehicle or structured build is rejected.
  assert.match(validatePreJoin({ t: 'join', vehicle: '{bad' }, false) ?? '', /vehicle/);
  assert.match(validatePreJoin({ t: 'join', vehicle: '[]' }, false) ?? '', /vehicle/);
  assert.match(validatePreJoin({ t: 'join', car: '   ', build: {} }, false) ?? '', /no car/);
  assert.match(validatePreJoin({ t: 'join', car: 'mx5', build: {}, parts: 'nope' }, false) ?? '', /parts/);
});

// --- Room integration tests (Durable Object harness under Node without Wrangler or server/pkg) ---

interface WasmSpies {
  vehicleClassCalls: number;
  rebuildVehicleCalls: number;
  nextClass: { pi: number; class: string };
}

const spies: WasmSpies = {
  vehicleClassCalls: 0,
  rebuildVehicleCalls: 0,
  nextClass: { pi: 420, class: 'C' },
};
(globalThis as Record<string, unknown>).__joinTestSpies = spies;

class MockWebSocket {
  accepted = false;
  closed = false;
  closeCode: number | null = null;
  closeReason: string | null = null;
  sent: Record<string, unknown>[] = [];
  private listeners = new Map<string, Set<(e: any) => void>>();

  accept() {
    this.accepted = true;
  }

  addEventListener(type: string, fn: (e: any) => void) {
    let set = this.listeners.get(type);
    if (!set) {
      set = new Set();
      this.listeners.set(type, set);
    }
    set.add(fn);
  }

  send(data: string) {
    if (this.closed) throw new Error('socket closed');
    this.sent.push(JSON.parse(data));
  }

  close(code = 1000, reason = '') {
    if (this.closed) return;
    this.closed = true;
    this.closeCode = code;
    this.closeReason = reason;
    for (const fn of [...(this.listeners.get('close') ?? [])]) fn({ code, reason });
  }

  emitMessage(msg: unknown) {
    const data = typeof msg === 'string' ? msg : JSON.stringify(msg);
    for (const fn of [...(this.listeners.get('message') ?? [])]) fn({ data });
  }
}

let roomHooksInstalled = false;
async function loadRoomClass() {
  if (!roomHooksInstalled) {
    roomHooksInstalled = true;
    const { registerHooks } = await import('node:module');
    const { pathToFileURL } = await import('node:url');

    registerHooks({
      resolve(specifier, context, nextResolve) {
        if (
          specifier === 'cloudflare:workers' ||
          specifier.endsWith('/pkg/apex_online.js') ||
          specifier.endsWith('/pkg/apex_online_bg.wasm')
        ) {
          return { shortCircuit: true, url: `mock-join:${specifier}` };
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
        if (url === 'mock-join:cloudflare:workers') {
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
              export class RaceReferee {
                constructor() { this.racers = new Set(); }
                join(id) { this.racers.add(id); return 'MX-5'; }
                leave(id) { this.racers.delete(id); }
                all_finished() { return false; }
                free() {}
              }
              export function track_key() { return '0'.repeat(16); }
              export function hub_check() { return JSON.stringify({ ok: true, car: 'mx5', class: 'C', pi: 420 }); }
              export function vehicle_class() {
                const s = globalThis.__joinTestSpies;
                s.vehicleClassCalls++;
                return JSON.stringify(s.nextClass);
              }
              export function rebuild_vehicle(payload) {
                const s = globalThis.__joinTestSpies;
                s.rebuildVehicleCalls++;
                const p = JSON.parse(payload);
                if (p.car === 'bad-car') return JSON.stringify({ ok: false, error: 'there is no car "bad-car"' });
                return JSON.stringify({
                  ok: true,
                  car: p.car,
                  vehicle: JSON.stringify({ id: p.car }),
                  pi: s.nextClass.pi,
                  class: s.nextClass.class,
                  parts: Object.keys(p.build || {}).length,
                  custom: Object.keys(p.parts || {}).length > 0,
                });
              }
              export function event_info(kind, ev) { return JSON.stringify({ kind, ev }); }
              export class RunJudge { step() { return '{}'; } free() {} }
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
  const mod = await import('../src/index.ts');
  return mod.Room;
}

function makeRoomEnv() {
  const stub = (body: unknown) => ({
    idFromName: (n: string) => n,
    get: () => ({ fetch: async () => new Response(JSON.stringify(body), { status: 200 }) }),
  });
  return {
    BOARD: stub({ top: {}, ghosts: {} }),
    LOBBY: stub({ ok: true }),
    RATINGS: stub({ rating: 1000, races: 0 }),
    ACCOUNT: stub({ exists: false }),
    HUB: stub({ ok: true }),
    LIMITS: stub({ ok: true }),
    DAILY: stub({ ok: true }),
  };
}

async function withWebSocketShims<T>(fn: (connect: (room: any) => Promise<MockWebSocket>) => Promise<T>): Promise<T> {
  const origPair = (globalThis as any).WebSocketPair;
  const origResponse = globalThis.Response;
  let lastServer: MockWebSocket | null = null;
  const opened: MockWebSocket[] = [];

  (globalThis as any).WebSocketPair = class {
    0: MockWebSocket;
    1: MockWebSocket;
    constructor() {
      const client = new MockWebSocket();
      const server = new MockWebSocket();
      lastServer = server;
      opened.push(server);
      this[0] = client;
      this[1] = server;
    }
  };

  class ShimResponse extends origResponse {
    webSocket?: unknown;
    constructor(body?: BodyInit | null, init?: ResponseInit & { webSocket?: unknown }) {
      if (init?.status === 101) {
        super(null, { status: 200 });
        this.webSocket = init.webSocket;
      } else {
        super(body, init);
      }
    }
  }
  (globalThis as any).Response = ShimResponse;

  const connect = async (room: any): Promise<MockWebSocket> => {
    lastServer = null;
    await room.fetch(new Request('https://room/ABCD', { headers: { upgrade: 'websocket' } }));
    assert.ok(lastServer, 'expected Room.fetch to create a WebSocketPair');
    return lastServer;
  };

  try {
    return await fn(connect);
  } finally {
    for (const ws of opened) ws.close(1000, 'test cleanup');
    (globalThis as any).WebSocketPair = origPair;
    (globalThis as any).Response = origResponse;
  }
}

const flush = () => new Promise((r) => setTimeout(r, 15));

test('Room rejects 9th socket on full 8-player room in both fetch and onMessage with zero WASM physics calls', async () => {
  const Room = await loadRoomClass();
  spies.vehicleClassCalls = 0;
  spies.rebuildVehicleCalls = 0;
  spies.nextClass = { pi: 420, class: 'C' };

  await withWebSocketShims(async (connect) => {
    const room = new Room({} as any, makeRoomEnv() as any);

    // Connect 7 players and join them.
    for (let i = 0; i < 7; i++) {
      const ws = await connect(room);
      ws.emitMessage({ t: 'join', name: `P${i}`, vehicle: '{"id":"mx5"}' });
    }
    await flush();

    // Connect socket 8 AND a 9th probe socket while room has 7 players (< 8), then fill the 8th seat.
    const ws8 = await connect(room);
    const preConnectedProbe = await connect(room);
    assert.equal(preConnectedProbe.closed, false);

    ws8.emitMessage({ t: 'join', name: 'P7', vehicle: '{"id":"mx5"}' });
    await flush();

    // Reset counters now that the room is full (8 players).
    spies.vehicleClassCalls = 0;
    spies.rebuildVehicleCalls = 0;

    // 1) Pre-connected 9th socket sends 3 join attempts: must invoke 0 WASM physics calls and close immediately.
    for (let i = 0; i < 3; i++) {
      preConnectedProbe.emitMessage({ t: 'join', name: 'probe', vehicle: '{"id":"mx5"}' });
      await flush();
    }
    assert.equal(spies.vehicleClassCalls, 0);
    assert.equal(spies.rebuildVehicleCalls, 0);
    assert.equal(preConnectedProbe.closed, true);
    assert.equal(preConnectedProbe.closeCode, 1013);
    assert.ok(
      preConnectedProbe.sent.some((m) => m.t === 'err' && String(m.msg).includes('full')),
      'expected full-room error before close',
    );

    // 2) Newly arriving 9th socket via Room.fetch on a full room is rejected immediately in fetch.
    const lateProbe = await connect(room);
    assert.equal(lateProbe.closed, true);
    assert.equal(lateProbe.closeCode, 1013);
    assert.ok(lateProbe.sent.some((m) => m.t === 'err' && String(m.msg).includes('full')));
    lateProbe.emitMessage({ t: 'join', name: 'late', vehicle: '{"id":"mx5"}' });
    await flush();
    assert.equal(spies.vehicleClassCalls, 0);
    assert.equal(spies.rebuildVehicleCalls, 0);
  });
});

test('Room caps failed pre-join attempts at 3, closes with 1008, gates invalid tracks before WASM, and cleans up map entries', async () => {
  const Room = await loadRoomClass();
  spies.vehicleClassCalls = 0;
  spies.rebuildVehicleCalls = 0;
  spies.nextClass = { pi: 420, class: 'C' };

  await withWebSocketShims(async (connect) => {
    const room = new Room({} as any, makeRoomEnv() as any);

    // 1) Empty room: malformed track JSON fails pre-join validation with zero WASM physics calls and closes on 3rd attempt.
    const badTrackWs = await connect(room);
    for (let i = 0; i < 2; i++) {
      badTrackWs.emitMessage({ t: 'join', name: 'BadTrack', track: '{not-json', vehicle: '{"id":"mx5"}' });
      await flush();
      assert.equal(badTrackWs.closed, false, `socket should remain open after attempt ${i + 1}`);
    }
    badTrackWs.emitMessage({ t: 'join', name: 'BadTrack', track: '{not-json', vehicle: '{"id":"mx5"}' });
    await flush();
    assert.equal(spies.vehicleClassCalls, 0);
    assert.equal(spies.rebuildVehicleCalls, 0);
    assert.equal(badTrackWs.closed, true);
    assert.equal(badTrackWs.closeCode, 1008);
    assert.equal(badTrackWs.sent.filter((m) => m.t === 'err').length, 3);
    assert.equal((room as any).joinAttempts.size, 0, 'joinAttempts entry must be cleaned up on close');

    // 2) Class-capped room: disallowed car gets clear error feedback on attempts 1-2 and closes with 1008 on attempt 3.
    const hostWs = await connect(room);
    hostWs.emitMessage({ t: 'join', name: 'Host', classCap: 'C', vehicle: '{"id":"mx5"}' });
    await flush();

    spies.nextClass = { pi: 750, class: 'S1' };
    const spamWs = await connect(room);
    for (let i = 0; i < 2; i++) {
      spamWs.emitMessage({ t: 'join', name: 'TooFast', car: 'mazda-mx5-nd2-sport-6mt', build: {} });
      await flush();
      assert.equal(spamWs.closed, false);
    }
    spamWs.emitMessage({ t: 'join', name: 'TooFast', car: 'mazda-mx5-nd2-sport-6mt', build: {} });
    await flush();
    assert.equal(spamWs.closed, true);
    assert.equal(spamWs.closeCode, 1008);
    assert.equal(
      spamWs.sent.filter((m) => m.t === 'err' && String(m.msg).includes('class C')).length,
      3,
    );
    assert.equal((room as any).joinAttempts.size, 0, 'joinAttempts entry must be cleaned up on close');
  });
});
