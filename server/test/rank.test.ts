// Ratings and matchmaking. Run with `npm test` (Node 22 runs the TypeScript directly).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { raceDeltas, expected, pickRoom, checkGhost, validPid, kFactor, type PublicRoom, type Rated } from '../src/rank.ts';

const d = (pid: string, rating: number, place: number, races = 30): Rated => ({ pid, rating, place, races });

test('evenly matched: the winner gains what the loser drops', () => {
  const m = raceDeltas([d('a', 1500, 1), d('b', 1500, 2)]);
  assert.equal(m.get('a'), 12);
  assert.equal(m.get('b'), -12);
});

test('an upset moves ratings more than the expected result', () => {
  const upset = raceDeltas([d('weak', 1300, 1), d('strong', 1700, 2)]);
  const usual = raceDeltas([d('weak', 1300, 2), d('strong', 1700, 1)]);
  assert.ok(upset.get('weak')! > 15);
  assert.ok(usual.get('strong')! >= 0 && usual.get('strong')! < 5);
});

test('a full field: places order the changes and the total is about zero', () => {
  const field = Array.from({ length: 8 }, (_, i) => d(`p${i}`, 1500, i + 1));
  const m = raceDeltas(field);
  const deltas = field.map((p) => m.get(p.pid)!);
  for (let i = 1; i < deltas.length; i++) assert.ok(deltas[i] < deltas[i - 1]);
  assert.ok(Math.abs(deltas.reduce((a, b) => a + b, 0)) <= 4);
  // A win against seven equals is worth about one head-to-head win.
  assert.equal(deltas[0], 12);
});

test('ties share points, a lone driver keeps their rating', () => {
  const m = raceDeltas([d('a', 1500, 3), d('b', 1500, 3)]);
  assert.equal(m.get('a'), 0);
  assert.equal(raceDeltas([d('a', 1500, 1)]).get('a'), 0);
});

test('new drivers move faster than settled ones', () => {
  assert.ok(kFactor(0) > kFactor(50));
  assert.equal(expected(1500, 1500), 0.5);
});

const room = (o: Partial<PublicRoom>): PublicRoom => ({
  code: 'ABCDEF', trackName: 'T', mode: 'fun', laps: 3, players: 2, rating: 1500, phase: 'lobby', at: 1000, ...o,
});

test('matchmaking picks the closest open room in the same mode', () => {
  const now = 2000;
  const rooms = [
    room({ code: 'FAR', rating: 1800 }),
    room({ code: 'NEAR', rating: 1530 }),
    room({ code: 'REAL', rating: 1500, mode: 'realistic' }),
    room({ code: 'FULL', rating: 1500, players: 8 }),
    room({ code: 'OLD', rating: 1500, at: now - 60_000 }),
  ];
  assert.equal(pickRoom(rooms, { mode: 'fun', rating: 1500 }, now)?.code, 'NEAR');
  assert.equal(pickRoom(rooms, { mode: 'sandbox', rating: 1500 }, now), null);
  // Too far apart: open a new room instead.
  assert.equal(pickRoom([room({ rating: 2100 })], { mode: 'fun', rating: 1500 }, now), null);
});

test('matchmaking prefers a waiting room to one mid-race', () => {
  const rooms = [room({ code: 'RACING', phase: 'race' }), room({ code: 'WAITING', rating: 1560 })];
  assert.equal(pickRoom(rooms, { mode: 'fun', rating: 1500 }, 2000)?.code, 'WAITING');
});

test('ghosts must be well formed and cover the lap', () => {
  const samples = Array.from({ length: 200 }, (_, i) => [i * 0.05, i, 0, 0, 0, 0, 0, 1]);
  assert.ok(checkGhost({ samples }, 9.96));
  assert.equal(checkGhost({ samples }, 30), null, 'a ghost far shorter than its lap');
  assert.equal(checkGhost({ samples: samples.slice().reverse() }, 9.96), null, 'out of order');
  assert.equal(checkGhost({ samples: [[0, 1, 2]] }, 1), null);
  assert.equal(checkGhost({ samples: samples.map((s, i) => (i === 5 ? [...s.slice(0, 7), NaN] : s)) }, 9.96), null);
  assert.equal(checkGhost(null, 1), null);
});

test('player ids are 32 hex digits', () => {
  assert.ok(validPid('0123456789abcdef0123456789abcdef'));
  assert.ok(!validPid('nope'));
  assert.ok(!validPid(42));
});

test('matchmaking only offers rooms the car is allowed in', async () => {
  const { pickRoom, classFits } = await import('../src/rank.ts');
  const now = 1_000_000;
  const room = (code: string, classCap: string) => ({ code, trackName: 't', mode: 'fun', laps: 3, players: 2, rating: 1500, phase: 'lobby' as const, at: now, classCap });
  assert.ok(classFits(room('A', ''), 'X'));
  assert.ok(classFits(room('A', 'B'), 'C'));
  assert.ok(!classFits(room('A', 'B'), 'A'));
  assert.ok(!classFits(room('A', 'B'), ''));
  assert.equal(pickRoom([room('ONLYB', 'B')], { mode: 'fun', rating: 1500, cls: 'S1' }, now), null);
  assert.equal(pickRoom([room('ONLYB', 'B'), room('ANY', '')], { mode: 'fun', rating: 1500, cls: 'S1' }, now)?.code, 'ANY');
});

test('board entries and ghosts key by stable driver id so shared names do not collide', async () => {
  const { recordBoardLap, planGhostKeep, ghostStorageKey, publicBoard, publicGhosts } = await import('../src/rank.ts');
  const pidA = 'a'.repeat(32);
  const pidB = 'b'.repeat(32);

  let board = recordBoardLap([], { driver: pidA, name: 'DRIVER', car: 'MX-5 (C)', build: 'stock', time: 52.0 }, 20, 1).list;
  board = recordBoardLap(board, { driver: pidB, name: 'DRIVER', car: 'MX-5 (C)', build: 'stock', time: 51.0 }, 20, 2).list;
  assert.equal(board.length, 2, 'two DRIVERs with different pids both stay on the board');
  assert.equal(board[0].time, 51.0);
  assert.equal(board[1].time, 52.0);

  // Same driver improving their lap updates in place, even after renaming.
  const improved = recordBoardLap(board, { driver: pidA, name: 'FAST', car: 'MX-5 (C)', build: 'stock', time: 50.5 }, 20, 3);
  assert.equal(improved.changed, true);
  assert.equal(improved.list.length, 2);
  assert.equal(improved.list[0].name, 'FAST');
  assert.equal(improved.list[0].time, 50.5);

  // Public board response keeps exact shape and strips internal driver key.
  const pub = publicBoard({ fun: improved.list });
  assert.deepEqual(Object.keys(pub.fun[0]).sort(), ['at', 'build', 'car', 'name', 'time']);

  // Ghosts for two DRIVERs with different pids keep distinct storage keys and don't overwrite each other.
  const g1 = planGhostKeep([], { driver: pidA, name: 'DRIVER', build: 'stock', car: 'MX-5 (C)', time: 52.0 }, 3, 1);
  assert.equal(g1.kept, true);
  const g2 = planGhostKeep(g1.list, { driver: pidB, name: 'DRIVER', build: 'stock', car: 'MX-5 (C)', time: 51.0 }, 3, 2);
  assert.equal(g2.kept, true);
  assert.equal(g2.list.length, 2);
  assert.notEqual(ghostStorageKey('fun', g2.list[0]), ghostStorageKey('fun', g2.list[1]));

  // Legacy ghost without `key` falls back to name.
  assert.equal(ghostStorageKey('fun', { name: 'LEGACY', build: 'stock' }), 'ghost:fun:LEGACY:stock');

  // Public ghost metadata strips internal driver key.
  const pubG = publicGhosts({ fun: g2.list });
  assert.deepEqual(Object.keys(pubG.fun[0]).sort(), ['at', 'build', 'car', 'name', 'time']);
});
