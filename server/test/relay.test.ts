// Live poses passed between players: what the room passes on and what it holds back.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { checkPose } from '../src/relay.ts';

const pose = (x = 10, y = 5) => [x, y, 0.3, 0, 0, 0, 1, 30, 0, 0, 0.2];

test('a sensible pose near the referee copy is passed on, rounded', () => {
  const p = checkPose([10.12345, 5, 0.3, 0, 0, 0, 1, 30, 0, 0, 0.2], 120, { tick: 110, x: 8, y: 5, z: 0.3 });
  assert.deepEqual(p, [10.123, 5, 0.3, 0, 0, 0, 1, 30, 0, 0, 0.2]);
});

test('a pose far from where the referee has the car is held back', () => {
  assert.equal(checkPose(pose(200), 120, { tick: 110, x: 8, y: 5, z: 0.3 }), null);
  // Further ahead of the referee's copy, the car may have gone further.
  assert.ok(checkPose(pose(80), 200, { tick: 110, x: 8, y: 5, z: 0.3 }));
});

test('broken poses are held back', () => {
  assert.equal(checkPose('x', 1, undefined), null);
  assert.equal(checkPose(pose().slice(0, 7), 1, undefined), null);
  assert.equal(checkPose([...pose().slice(0, 10), NaN], 1, undefined), null);
  assert.equal(checkPose([10, 5, 0, 0, 0, 0, 3, 30, 0, 0, 0], 1, undefined), null);
  assert.equal(checkPose([10, 5, 0, 0, 0, 0, 1, 900, 0, 0, 0], 1, undefined), null);
  assert.equal(checkPose(pose(), -1, undefined), null);
});
