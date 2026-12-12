import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseFlow, nearMissLabel } from '../src/flow-hud.ts';

test('flow state parses with its events', () => {
  const f = parseFlow([0.5, 3, 7, 1, 2, 1, 0.8, 1, 2, 0, 0]);
  assert.equal(f.level, 0.5);
  assert.equal(f.streak, 3);
  assert.ok(f.drafting);
  assert.deepEqual(f.events, [
    { kind: 'near', close: 0.8, oncoming: true },
    { kind: 'crash', close: 0, oncoming: false },
  ]);
  assert.deepEqual(parseFlow([]).events, []);
});

test('near-miss call-outs grow with how close and count the streak', () => {
  assert.equal(nearMissLabel(0.1, false, 1), 'NEAR MISS');
  assert.equal(nearMissLabel(0.5, false, 2), 'CLOSE ×2');
  assert.equal(nearMissLabel(0.9, true, 5), 'ONCOMING WHISKER ×5');
});
