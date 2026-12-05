import { test } from 'node:test';
import assert from 'node:assert/strict';
import { skyFor, hourAt, stepWetness } from '../src/journey.ts';

test('the start keeps the chosen weather, later stretches follow their land', () => {
  assert.equal(skyFor(5, 0, 4, 'fog'), 'fog');
  const ghat = Array.from({ length: 400 }, (_, n) => skyFor(9, n + 1, 4, 'clear'));
  const desert = Array.from({ length: 400 }, (_, n) => skyFor(9, n + 1, 2, 'clear'));
  assert.ok(ghat.filter((s) => s === 'rain').length > 100, 'monsoon rain on the ghats');
  assert.equal(desert.filter((s) => s === 'rain' || s === 'fog').length, 0, 'no rain in the desert');
  assert.equal(skyFor(9, 3, 4, 'clear'), skyFor(9, 3, 4, 'clear'));
});

test('the clock runs with distance and wraps at midnight', () => {
  assert.equal(hourAt(12, 0), 12);
  assert.ok(Math.abs(hourAt(12, 20) - 18) < 1e-9);
  assert.ok(Math.abs(hourAt(22, 10) - 1) < 1e-9);
});

test('the road soaks and dries gradually', () => {
  let w = 0;
  for (let i = 0; i < 10; i++) w = stepWetness(w, 1, 1);
  assert.ok(Math.abs(w - 0.5) < 1e-9);
  for (let i = 0; i < 100; i++) w = stepWetness(w, 0, 1);
  assert.equal(w, 0);
});
