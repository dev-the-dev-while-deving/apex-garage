import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dayOpen, decodeInputs, encodeInputs, DAY_MS, MAX_TICKS } from '../src/daily.ts';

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
