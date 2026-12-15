import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFork, readPicked, lateral, takesRight, forkSign, record, fitter, type MapPoint } from '../src/forks.ts';

test('a fork reads from the game\'s numbers', () => {
  assert.equal(readFork([]), null);
  assert.deepEqual(readFork([3300, 3, 0, 7, 3160]), { s: 3300, id: 3, left: 0, right: 7, gantry: 3160 });
  assert.equal(readPicked([]), null);
  assert.deepEqual(readPicked([3, 1]), { id: 3, right: true });
});

test('the side of the road decides the way', () => {
  // Road heading +x: +y is left.
  assert.ok(Math.abs(lateral([10, 2], [10, 0], [15, 0]) - 2) < 1e-9);
  assert.ok(lateral([10, -3], [10, 0], [15, 0]) < 0);
  assert.equal(takesRight(-1), true);
  assert.equal(takesRight(1.5), false);
  assert.equal(lateral([1, 1], [], []), 0);
});

test('the sign counts down and names both ways', () => {
  assert.equal(forkSign(640), 'SPLIT 600 M');
  assert.equal(forkSign(40), 'PICK A ROAD');
});

test('the map keeps a point every so often and fits the route in its box', () => {
  const route: MapPoint[] = [];
  assert.ok(record(route, { x: 0, y: 0, biome: 0 }));
  assert.ok(!record(route, { x: 30, y: 0, biome: 0 }));
  assert.ok(record(route, { x: 100, y: 50, biome: 7 }));
  const f = fitter(route, 200, 100, 10);
  const [ax, ay] = f(0, 0);
  const [bx, by] = f(100, 50);
  assert.ok(ax >= 10 && bx <= 190 && by < ay, 'north is up');
  assert.ok(Math.abs((bx - ax) / (ay - by) - 2) < 1e-9, 'shape kept');
});
