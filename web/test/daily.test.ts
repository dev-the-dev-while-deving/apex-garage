import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cleanBests, recordBest, mergeBests, encodeInputs, RunRecorder, today, untilTomorrow, DAY_MS } from '../src/daily.ts';
import { decodeInputs } from '../../server/src/daily.ts';

test('the day number and the time to the next challenge', () => {
  assert.equal(today(20_000 * DAY_MS + 5), 20_000);
  assert.equal(untilTomorrow(20_000 * DAY_MS + DAY_MS - 90_000), '1 MIN');
  assert.equal(untilTomorrow(20_000 * DAY_MS), '24 H 0 MIN');
});

test('bests keep the faster time, drop old days and junk, and merge by day', () => {
  const b = cleanBests({ 100: 95.5, 60: 80, 101: -1, x: 3, 99: 'fast' }, 100);
  assert.deepEqual(b, { 100: 95.5 });
  assert.ok(!recordBest(b, 100, 96));
  assert.ok(recordBest(b, 100, 94.25));
  assert.ok(recordBest(b, 99, 120));
  assert.deepEqual(mergeBests({ 100: 90, 98: 70 }, { 100: 92, 99: 60 }), { 100: 90, 98: 70, 99: 60 });
});

test('inputs encode the way the server decodes them', () => {
  const inputs = [0, 0x0a7f00ff, 0xffffffff, 1 << 27];
  assert.deepEqual([...decodeInputs(encodeInputs(inputs))!], inputs.map((x) => x >>> 0));
});

test('the run recorder joins batches and notices a gap', () => {
  const r = new RunRecorder();
  r.add(0, [1, 2, 3]);
  r.add(3, [4]);
  r.add(4, []);
  assert.deepEqual(r.inputs, [1, 2, 3, 4]);
  assert.ok(!r.broken);
  r.add(9, [5]);
  assert.ok(r.broken);
});
