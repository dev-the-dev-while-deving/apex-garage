import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readWonders, landAreas, arrowTo, hint, parseFound, markFound, nearestUnfound, wonderKey } from '../src/wonders.ts';

test('wonders are read five numbers at a time', () => {
  assert.deepEqual(readWonders([]), []);
  assert.deepEqual(readWonders([2, -1, 5200, -2400, 6, 3, 0, 7000, 100, 1]), [
    { i: 2, j: -1, x: 5200, y: -2400, kind: 6 },
    { i: 3, j: 0, x: 7000, y: 100, kind: 1 },
  ]);
});

test('the arrow points the way relative to the car', () => {
  assert.equal(arrowTo(0, 100, 0), '↑');
  assert.equal(arrowTo(0, 0, 100), '←');
  assert.equal(arrowTo(0, 0, -100), '→');
  assert.equal(arrowTo(Math.PI / 2, 0, 100), '↑');
  assert.equal(arrowTo(0, -100, 1), '↓');
  assert.equal(hint(1840, '↖'), '? SOMETHING 1.8 KM ↖');
  assert.equal(hint(420, '↑'), '? SOMETHING 400 M ↑');
});

test('finding a wonder counts once, and a new kind joins the collection', () => {
  const f = parseFound('nonsense');
  const w = { i: 1, j: 2, x: 0, y: 0, kind: 4 };
  assert.deepEqual(markFound(f, 'ABC-1234', w), { fresh: true, newKind: true });
  assert.deepEqual(markFound(f, 'ABC-1234', w), { fresh: false, newKind: false });
  assert.deepEqual(markFound(f, 'XYZ-0000', w), { fresh: true, newKind: false });
  assert.deepEqual(parseFound(JSON.stringify(f)), f);
  assert.equal(f.places[0], wonderKey('ABC-1234', w));
});

test('the HUD points at the nearest wonder not yet found', () => {
  const list = [{ i: 0, j: 1, x: 300, y: 0, kind: 0 }, { i: 2, j: 0, x: 900, y: 0, kind: 1 }, { i: 9, j: 9, x: 9000, y: 0, kind: 2 }];
  const f = parseFound(null);
  assert.equal(nearestUnfound(list, f, 'W', 0, 0)?.w.i, 0);
  markFound(f, 'W', list[0]);
  assert.equal(nearestUnfound(list, f, 'W', 0, 0)?.d, 900);
  markFound(f, 'W', list[1]);
  assert.equal(nearestUnfound(list, f, 'W', 0, 0), null);
});

test('the map finds each connected area of land and its middle', () => {
  // 3 x 3: a meadow column on the left, desert elsewhere.
  const areas = landAreas([0, 2, 2, 0, 2, 2, 0, 2, 2], 3);
  assert.equal(areas.length, 2);
  assert.deepEqual(areas[0], { biome: 0, cells: 3, i: 0, j: 1 });
  assert.equal(areas[1].cells, 6);
  assert.equal(areas[1].i, 1.5);
});
