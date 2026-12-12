import { test } from 'node:test';
import assert from 'node:assert/strict';
import { skyFor, advanceNight, chapterAt, clockText, nightDone, NIGHT_MINUTES, sunElevation, weatherFade, stepWetness } from '../src/journey.ts';

test('the start keeps the chosen weather, later stretches follow their land', () => {
  assert.equal(skyFor(5, 0, 4, 'fog'), 'fog');
  const ghat = Array.from({ length: 400 }, (_, n) => skyFor(9, n + 1, 4, 'clear'));
  const desert = Array.from({ length: 400 }, (_, n) => skyFor(9, n + 1, 2, 'clear'));
  assert.ok(ghat.filter((s) => s === 'rain').length > 100, 'monsoon rain on the ghats');
  assert.equal(desert.filter((s) => s === 'rain' || s === 'fog').length, 0, 'no rain in the desert');
  assert.equal(skyFor(9, 3, 4, 'clear'), skyFor(9, 3, 4, 'clear'));
});

test('a night runs from 19:00 to 06:30 in about 25 minutes of driving, midnight longest', () => {
  assert.equal(NIGHT_MINUTES, 25);
  let h = 19, t = 0;
  const minutes: Record<string, number> = {};
  while (!nightDone(h) && t < 3600) {
    minutes[chapterAt(h).name] = (minutes[chapterAt(h).name] ?? 0) + 1 / 60;
    h = advanceNight(h, 1);
    t += 1;
  }
  assert.ok(Math.abs(t / 60 - 25) < 0.1, `night took ${t / 60} min`);
  assert.equal(clockText(h), '06:30');
  assert.ok(minutes.MIDNIGHT > 8.9 && minutes.MIDNIGHT >= Math.max(...Object.values(minutes)));
  // It stops at sunrise.
  assert.equal(advanceNight(h, 600), h);
  assert.equal(chapterAt(23.5).name, 'MIDNIGHT');
  assert.equal(chapterAt(5.5).name, 'DAWN');
});

test('the sun matches the renderer: golden hour at the start, sunrise just before the end', () => {
  assert.ok(Math.abs(sunElevation(6)) < 0.5 && Math.abs(sunElevation(20)) < 0.5);
  assert.ok(Math.abs(sunElevation(13) - 62) < 0.5 && sunElevation(1) < -20);
  assert.ok(sunElevation(19) > 10 && sunElevation(6.5) > 5);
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
