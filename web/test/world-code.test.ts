import { test } from 'node:test';
import assert from 'node:assert/strict';
import { worldCode, parseWorldCode, worldFromUrl, worldLink, dailySeed } from '../src/world-code.ts';

test('every seed round-trips through its code', () => {
  for (const seed of [0, 1, 31, 32, 2024, 0x7fffffff, 0xffffffff, 123456789]) {
    const code = worldCode(seed);
    assert.match(code, /^[0-9A-Z]{3}-[0-9A-Z]{4}$/);
    assert.equal(parseWorldCode(code), seed);
  }
});

test('typed codes are read forgivingly, and junk is refused', () => {
  const code = worldCode(987654321);
  assert.equal(parseWorldCode(code.toLowerCase().replace('-', ' ')), 987654321);
  assert.equal(parseWorldCode('O00-0001'), 1);
  assert.equal(parseWorldCode('UUU-UUUU'), null);
  assert.equal(parseWorldCode('12'), null);
  assert.equal(parseWorldCode('ZZZ-ZZZZ'), null); // over 32 bits
});

test('the address can carry a world', () => {
  assert.equal(worldFromUrl('?world=' + worldCode(42)), 42);
  assert.equal(worldFromUrl('?x=1'), null);
  assert.equal(worldLink('https://a.b', '/', 42), 'https://a.b/?world=' + worldCode(42));
});

test('the daily road is the same all UTC day and changes the next', () => {
  const a = dailySeed(new Date('2026-12-15T00:05:00Z'));
  assert.equal(a, dailySeed(new Date('2026-12-15T23:55:00Z')));
  assert.notEqual(a, dailySeed(new Date('2026-12-16T00:05:00Z')));
  assert.equal(parseWorldCode(worldCode(a)), a);
});
