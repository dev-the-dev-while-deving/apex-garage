import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ReplayRecorder, frameIndex, sample, carsAt, tvSpots, mediaName, clipFormat, REPLAY_MAX_S } from '../src/replay.ts';

const state = (x: number, q: [number, number, number, number] = [0, 0, 0, 1]) => {
  const s = new Float32Array(64);
  s[0] = x; s.set(q, 3);
  return s;
};

test('the recorder keeps 30 frames a second, only while driving time passes', () => {
  const r = new ReplayRecorder();
  for (let i = 0; i < 120; i++) r.record(1 / 60, state(i), new Float32Array(10));
  assert.ok(Math.abs(r.frames.length - 60) <= 1, String(r.frames.length));
  assert.ok(Math.abs(r.duration - 2) < 0.05);
  r.record(0, state(0), new Float32Array(0));
  assert.ok(Math.abs(r.frames.length - 60) <= 1);
});

test('the recorder keeps only the last ten minutes', () => {
  const r = new ReplayRecorder();
  for (let i = 0; i < (REPLAY_MAX_S + 60) * 30; i++) r.record(1 / 30, state(0), new Float32Array(0));
  assert.ok(r.duration <= REPLAY_MAX_S + 0.1);
  assert.ok(r.start > 50);
});

test('frames are found and blended', () => {
  const frames = [0, 1, 2].map((t) => ({ t, state: state(t * 10), others: Float32Array.from([t * 10, 0, 0, 0, 0, 0, 1, 1, 1, 1]) }));
  assert.equal(frameIndex(frames, -1), 0);
  assert.equal(frameIndex(frames, 1.5), 1);
  assert.equal(frameIndex(frames, 9), 2);
  const s = sample(frames, 1.25)!;
  assert.ok(Math.abs(s.state[0] - 12.5) < 1e-4);
  assert.ok(Math.abs(s.others[0] - 12.5) < 1e-4);
  assert.equal(carsAt(frames, 1), 2);
  assert.equal(sample([], 0), null);
});

test('rotations blend the short way and stay unit length', () => {
  const a = state(0, [0, 0, 0, 1]);
  const b = state(0, [0, 0, -0.7071, -0.7071]); // same as +90° about z, written negated
  const s = sample([{ t: 0, state: a, others: new Float32Array(0) }, { t: 1, state: b, others: new Float32Array(0) }], 0.5)!;
  const n = Math.hypot(s.state[3], s.state[4], s.state[5], s.state[6]);
  assert.ok(Math.abs(n - 1) < 1e-5);
  assert.ok(s.state[6] > 0.9, `w ${s.state[6]}`); // 45°, not a flip through 180°
});

test('trackside cameras stand outside the bends', () => {
  // A circle of radius 100 driven anticlockwise (left turns): the outside is away from the centre.
  const c: number[] = [];
  for (let i = 0; i < 314; i++) { const a = (i / 314) * Math.PI * 2; c.push(100 * Math.cos(a), 100 * Math.sin(a)); }
  const spots = tvSpots(c, 140, 16);
  assert.ok(spots.length >= 4);
  for (let i = 0; i < spots.length; i += 2) assert.ok(Math.hypot(spots[i], spots[i + 1]) > 110, 'outside');
});

test('media names and clip formats', () => {
  assert.equal(mediaName('photo', 'png', new Date(2026, 11, 5, 9, 7, 3)), 'apex-garage-photo-20261205-090703.png');
  assert.deepEqual(clipFormat((m) => m === 'video/webm'), { mime: 'video/webm', ext: 'webm' });
  assert.equal(clipFormat(() => false), null);
});

import { TestBench, QUARTER_MILE_M } from '../src/testbench.ts';

/// Drive the bench with a constant acceleration (m/s²) from rest for `secs`, then optionally brake to a stop.
function drive(b: TestBench, accel: number, secs: number, decel = 0, t0 = 0, d0 = 0) {
  let t = t0, d = d0, v = 0;
  const dt = 0.01;
  for (let i = 0; i < 50; i++) { b.update(t, d, 0, 0, 0, 0); t += dt; }
  for (; t < t0 + 0.5 + secs; t += dt) { v += accel * dt; d += v * dt; b.update(t, d, v * 3.6, 1, 0, 0); }
  if (decel) for (; v > 0; t += dt) { v = Math.max(0, v - decel * dt); d += v * dt; b.update(t, d, v * 3.6, 0, 1, 0); }
  for (let i = 0; i < 50; i++) { b.update(t, d, 0, 0, 1, 0); t += dt; }
  return { t, d };
}

test('the bench times 0-100, 0-200 and the quarter mile from a standstill', () => {
  const b = new TestBench();
  drive(b, 5, 30); // 5 m/s²: 100 km/h in 5.56 s
  assert.ok(Math.abs(b.best.get('0-100')!.value - 100 / 3.6 / 5) < 0.05, String(b.best.get('0-100')!.value));
  assert.ok(Math.abs(b.best.get('0-200')!.value - 200 / 3.6 / 5) < 0.05);
  const q = Math.sqrt((2 * QUARTER_MILE_M) / 5);
  assert.ok(Math.abs(b.best.get('quarter')!.value - q) < 0.05, String(b.best.get('quarter')!.value));
  assert.ok(Math.abs(b.best.get('trap')!.value - 5 * q * 3.6) < 1.5);
});

test('the bench measures the stop from 100 km/h', () => {
  const b = new TestBench();
  drive(b, 6, 6, 10); // over 100 km/h, then 10 m/s²: 38.6 m from 100
  const d = b.best.get('100-0')!.value;
  assert.ok(Math.abs(d - (100 / 3.6) ** 2 / 20) < 1.0, String(d));
});

test('a stop still counts when automatic gears pick reverse at a crawl', () => {
  const b = new TestBench();
  let t = 0, d = 0, v = 110 / 3.6;
  b.update(t, d, v * 3.6, 0, 1, 0);
  // Brake hard; at 3 km/h the pedal turns into reverse throttle.
  for (; v > 3 / 3.6; t += 0.01) { v -= 10 * 0.01; d += v * 0.01; b.update(t, d, v * 3.6, 0, 1, 0); }
  b.update(t + 0.01, d, v * 3.6, 0.6, 0, 0);
  assert.ok(b.best.has('100-0'));
  // But stepping on the throttle at speed abandons it.
  const c = new TestBench();
  t = 0; d = 0; v = 110 / 3.6;
  c.update(t, d, v * 3.6, 0, 1, 0);
  for (; v > 60 / 3.6; t += 0.01) { v -= 10 * 0.01; d += v * 0.01; c.update(t, d, v * 3.6, 0, 1, 0); }
  c.update(t, d, v * 3.6, 1, 0, 0);
  for (; v > 0; t += 0.01) { v = Math.max(0, v - 10 * 0.01); d += v * 0.01; c.update(t, d, v * 3.6, 0, 1, 0); }
  assert.equal(c.best.get('100-0'), undefined);
});

test('a launch that lifts early or a rolling start does not count', () => {
  const b = new TestBench();
  let t = 0, d = 0;
  // Rolling at 30 km/h, then accelerating: no launch.
  for (let v = 30 / 3.6; v < 120 / 3.6; v += 0.05) { d += v * 0.01; t += 0.01; b.update(t, d, v * 3.6, 1, 0, 0); }
  assert.equal(b.best.get('0-100'), undefined);
});

test('cornering counts only grip held for a second', () => {
  const b = new TestBench();
  for (let i = 0; i < 300; i++) b.update(i * 0.01, i, 80, 0.3, 0, i < 50 ? 1.4 : 0.92); // a flick, then held
  assert.ok(Math.abs(b.best.get('lateral')!.value - 0.92) < 0.01, String(b.best.get('lateral')?.value));
});
