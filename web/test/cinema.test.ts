import { test } from 'node:test';
import assert from 'node:assert/strict';
import { letterbox, titleFor, swellAt, SWELL } from '../src/cinema.ts';

test('cinema: letterbox frames a 16:9 view to widescreen film, with thin bars on wider views', () => {
  const bar = letterbox(1920, 1080);
  assert.ok(Math.abs(1920 / (1080 - 2 * bar) - 2.39) < 0.02, `bar ${bar}`);
  assert.ok(letterbox(2560, 1080) > 0 && letterbox(2560, 1080) <= 1080 * 0.07);
  assert.ok(letterbox(390, 844) <= 844 * 0.16, 'a phone held upright keeps most of its picture');
});

test('cinema: titles name the region and how far in it is', () => {
  assert.deepEqual(titleFor('Ghat road', 0, ''), { title: 'GHAT ROAD', line: 'THE ROAD BEGINS' });
  assert.deepEqual(titleFor('Canyon', 12.34, 'RAIN AHEAD'), { title: 'CANYON', line: '12.3 KM IN · RAIN AHEAD' });
});

test('cinema: the music swell is gentle and never jumps', () => {
  const end = SWELL.rise + SWELL.hold + SWELL.fall;
  assert.equal(swellAt(-1), 1);
  assert.equal(swellAt(end + 0.1), 1);
  let worst = 0, top = 0;
  for (let t = 0; t <= end; t += 0.01) {
    const a = swellAt(t), b = swellAt(t + 0.01);
    worst = Math.max(worst, Math.abs(20 * Math.log10(b / a)));
    top = Math.max(top, a);
  }
  assert.ok(20 * Math.log10(top) <= 3.1, `peak +${(20 * Math.log10(top)).toFixed(1)} dB`);
  assert.ok(worst < 0.05, `steepest step ${worst.toFixed(3)} dB per 10 ms`);
});
