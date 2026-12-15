import { test } from 'node:test';
import assert from 'node:assert/strict';
import { GUIDE_DIST_M, GUIDE_MAX_S, GUIDE_MIN_S, GUIDE_RUNS, deviceFor, guideDue, guideRows, guideUp } from '../src/guide.ts';

test('the guide shows on the first few runs only', () => {
  assert.equal(guideDue(0), true);
  assert.equal(guideDue(GUIDE_RUNS - 1), true);
  assert.equal(guideDue(GUIDE_RUNS), false);
});

test('the guide stays long enough to read, leaves once under way, and never stays for good', () => {
  assert.equal(guideUp(1, 1000), true, 'kept up for the minimum time even when moving fast');
  assert.equal(guideUp(GUIDE_MIN_S + 1, 10), true, 'kept up while the car has barely moved');
  assert.equal(guideUp(GUIDE_MIN_S + 1, GUIDE_DIST_M + 1), false, 'gone once the car is under way');
  assert.equal(guideUp(GUIDE_MAX_S, 0), false, 'gone after the longest time even if parked');
});

test('the guide explains the device in hand', () => {
  assert.equal(deviceFor(true, true), 'touch');
  assert.equal(deviceFor(false, true), 'gamepad');
  assert.equal(deviceFor(false, false), 'keyboard');
  for (const d of ['keyboard', 'gamepad', 'touch'] as const) {
    const rows = guideRows(d);
    assert.ok(rows.some(([a]) => a === 'GO') && rows.some(([a]) => a === 'STEER') && rows.some(([a]) => a === 'PAUSE'), d);
  }
  assert.match(guideRows('touch', 'tilt').find(([a]) => a === 'STEER')![1], /TILT/);
});
