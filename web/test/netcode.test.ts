// Online timing: reading the server's clock, and drawing other cars where they are now.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ClockSync, RemoteCarView, Nudge, poseOf, yawOf } from '../src/netcode.ts';

test('the clock offset comes from the ping with the shortest round trip', () => {
  const c = new ClockSync();
  assert.equal(c.ready, false);
  // Server 5000 ms ahead. A slow, lopsided ping misleads; the quick one is close.
  c.add(1000, 6000 + 150, 1200); // 200 ms round trip, reply held up on the way out
  c.add(2000, 7000 + 10, 2020); // 20 ms round trip
  assert.equal(c.ready, true);
  assert.equal(c.offset, 5000);
  assert.equal(c.toLocal(c.toServer(1234)), 1234);
  c.add(3000, 0, 2000); // back before it was sent: ignored
  assert.equal(c.offset, 5000);
});

const yawQ = (a: number) => [0, 0, Math.sin(a / 2), Math.cos(a / 2)];

test('a remote car is carried forward from its latest pose by its speed and turn', () => {
  const v = new RemoteCarView();
  v.update(100, [0, 0, 0, ...yawQ(0), 20, 0, 0, 1], 100, 0);
  const p = v.frame(110, 0); // 0.1 s later
  assert.ok(Math.abs(p[0] - 2) < 1e-9);
  assert.ok(Math.abs(yawOf(p.slice(3)) - 0.1) < 1e-9);
  // Never further than 0.3 s past the latest pose.
  assert.ok(Math.abs(v.frame(1000, 0)[0] - 6) < 1e-9);
  // Older poses are ignored.
  v.update(90, [50, 0, 0, ...yawQ(0), 0, 0, 0, 0], 110, 0);
  assert.ok(Math.abs(v.predict(100)[0]) < 1e-9);
});

test('a correction fades in instead of jumping', () => {
  const v = new RemoteCarView();
  v.update(0, [0, 0, 0, ...yawQ(0), 0, 0, 0, 0], 0, 0);
  assert.equal(v.frame(0, 0.016)[0], 0);
  v.update(5, [1, 0, 0, ...yawQ(0), 0, 0, 0, 0], 5, 50);
  const first = v.frame(5, 0.016)[0];
  assert.ok(first > 0 && first < 0.3, `moved ${first}`);
  let x = first;
  for (let i = 0; i < 60; i++) x = v.frame(5, 0.016)[0];
  assert.ok(Math.abs(x - 1) < 0.01);
  // A huge correction (a reset) is shown at once.
  v.update(10, [100, 0, 0, ...yawQ(0), 0, 0, 0, 0], 10, 100);
  assert.equal(v.frame(10, 0.016)[0], 100);
});

test('the pose sent carries velocity and rate of turn', () => {
  const p = poseOf([1, 0, 0, ...yawQ(0.05)], [0, 0, 0, ...yawQ(0)], 5);
  assert.equal(p.length, 11);
  assert.ok(Math.abs(p[7] - 20) < 1e-9);
  assert.ok(Math.abs(p[10] - 1) < 1e-6);
  assert.deepEqual(poseOf([1, 2, 3, 0, 0, 0, 1], undefined, 5).slice(7), [0, 0, 0, 0]);
});

test('our own car slides after a push and settles', () => {
  const n = new Nudge();
  assert.equal(n.active, false);
  n.add([0, 0, 0], [0.5, 0, 0]);
  assert.ok(n.active);
  const d = n.step(0.016);
  assert.ok(d[0] < 0 && d[0] > -0.5);
  for (let i = 0; i < 100; i++) n.step(0.016);
  assert.equal(n.active, false);
});
