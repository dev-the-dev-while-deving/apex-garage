import { test } from 'node:test';
import assert from 'node:assert/strict';
import { skyFor, advanceClock, clockPace, sunElevation, weatherFade, stepWetness } from '../src/journey.ts';

test('the start keeps the chosen weather, later stretches follow their land', () => {
  assert.equal(skyFor(5, 0, 4, 'fog'), 'fog');
  const ghat = Array.from({ length: 400 }, (_, n) => skyFor(9, n + 1, 4, 'clear'));
  const desert = Array.from({ length: 400 }, (_, n) => skyFor(9, n + 1, 2, 'clear'));
  assert.ok(ghat.filter((s) => s === 'rain').length > 100, 'monsoon rain on the ghats');
  assert.equal(desert.filter((s) => s === 'rain' || s === 'fog').length, 0, 'no rain in the desert');
  assert.equal(skyFor(9, 3, 4, 'clear'), skyFor(9, 3, 4, 'clear'));
});

test('the clock runs with distance and wraps at midnight', () => {
  assert.equal(advanceClock(12, 0), 12);
  // Midday runs at the normal pace: 0.3 h a kilometre.
  assert.ok(Math.abs(advanceClock(12, 2) - 12.6) < 1e-9);
  const late = advanceClock(23, 10);
  assert.ok(late > 0 && late < 12, `wrapped past midnight to ${late}`);
});

test('the sun matches the renderer and the clock lingers at sunset, hurries at night', () => {
  assert.ok(Math.abs(sunElevation(6)) < 0.5 && Math.abs(sunElevation(20)) < 0.5);
  assert.ok(Math.abs(sunElevation(13) - 62) < 0.5 && sunElevation(1) < -20);
  assert.equal(clockPace(12), 1);
  assert.ok(clockPace(20) < 0.7, 'sunset lingers');
  assert.ok(clockPace(1) > 2.9, 'the dead of night hurries');
  // From noon, nightfall (sun 9 degrees down) and the next sunrise, km driven.
  let h = 12, km = 0, dark = -1, dawn = -1;
  while (km < 100 && dawn < 0) {
    h = advanceClock(h, 0.1);
    km += 0.1;
    if (dark < 0 && sunElevation(h) < -9) dark = km;
    if (dark >= 0 && sunElevation(h) > 0) dawn = km;
  }
  assert.ok(dawn - dark < 18, `night lasts ${(dawn - dark).toFixed(1)} km`);
});

test('a new sky rolls in over about 20 s', () => {
  assert.equal(weatherFade(0), 1);
  assert.ok(weatherFade(10000) > 0.3 && weatherFade(10000) < 0.7);
  assert.equal(weatherFade(20000), 0);
});

test('the road soaks and dries gradually', () => {
  let w = 0;
  for (let i = 0; i < 10; i++) w = stepWetness(w, 1, 1);
  assert.ok(Math.abs(w - 0.5) < 1e-9);
  for (let i = 0; i < 100; i++) w = stepWetness(w, 0, 1);
  assert.equal(w, 0);
});
