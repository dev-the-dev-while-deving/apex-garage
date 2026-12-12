import { test } from 'node:test';
import assert from 'node:assert/strict';
import { NightMeter, physicsTopic, physicsLesson, RING_DOTS, type Sample } from '../src/lessons.ts';

const cruise: Sample = { kmh: 200, latG: 0, longG: 0, brake: 0, frontShare: 0.45 };

function drive(m: NightMeter, s: Sample, seconds: number) {
  for (let t = 0; t < seconds; t += 1 / 60) m.add(s, 1 / 60);
}

test('a hard stop is measured from its speed and deceleration', () => {
  const m = new NightMeter();
  drive(m, cruise, 2);
  // Brake from 200 km/h at 4 g until stopped.
  let kmh = 200;
  while (kmh > 2) {
    m.add({ kmh, latG: 0, longG: -4, brake: 1, frontShare: 0.6 }, 1 / 60);
    kmh -= 4 * 9.81 * 3.6 / 60;
  }
  drive(m, { ...cruise, kmh: 0 }, 0.5);
  const r = m.measures();
  assert.ok(r.stop, 'a stop was found');
  assert.ok(Math.abs(r.stop.g - 4) < 0.3, `g ${r.stop.g}`);
  // v²/2a: 55.6² / (2 × 39.2) ≈ 39 m.
  assert.ok(Math.abs(r.stop.metres - 39) < 5, `${r.stop.metres} m`);
  assert.equal(r.staticFront, 0.45);
  assert.equal(r.brakingFront, 0.6);
  assert.equal(physicsLesson('stop', r).title, 'HOW FAR IT TAKES TO STOP');
  assert.match(physicsLesson('weight', r).fact, /15% of the car moved forward/);
});

test('the grip ring counts braking and turning together, and keeps its dots bounded', () => {
  const m = new NightMeter();
  drive(m, cruise, 60);
  drive(m, { kmh: 150, latG: 1.5, longG: -1, brake: 0.6, frontShare: 0.5 }, 20);
  const r = m.measures();
  assert.ok(Math.abs(r.combinedShare - 0.25) < 0.02, `${r.combinedShare}`);
  assert.ok(Math.abs(r.peakG - Math.hypot(1.5, 1)) < 1e-9);
  drive(m, cruise, 3600);
  assert.ok(m.measures().dots.length < RING_DOTS);
});

test('topics take turns by night and skip one with nothing measured', () => {
  const m = new NightMeter();
  drive(m, cruise, 5);
  const r = m.measures();
  assert.equal(physicsTopic(1, r), 'ring');
  // Night 2 would be weight, night 3 the stop: neither was measured, so the ring again.
  assert.equal(physicsTopic(2, r), 'ring');
  assert.equal(physicsTopic(3, r), 'ring');
});
