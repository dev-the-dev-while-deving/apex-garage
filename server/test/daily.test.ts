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
