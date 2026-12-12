import { test } from 'node:test';
import assert from 'node:assert/strict';
import { chaseOrbit, glide, headingOf, titleOrbit, turn } from '../src/title.ts';

test('the heading comes out of the car rotation', () => {
  const h = 1.2;
  assert.ok(Math.abs(headingOf(0, 0, Math.sin(h / 2), Math.cos(h / 2)) - h) < 1e-9);
});

test('the glide starts on the title shot, ends on the chase camera and takes the short way round', () => {
  const heading = 3.0;
  const from = titleOrbit(heading, 40);
  const to = chaseOrbit(heading);
  const a = glide(from, to, 0);
  const b = glide(from, to, 1);
  assert.deepEqual(a, from);
  assert.ok(Math.abs(turn(b.yaw, to.yaw)) < 1e-9 && Math.abs(b.pitch - to.pitch) < 1e-9 && Math.abs(b.dist - to.dist) < 1e-9);
  // Never more than half a turn, whatever the title shot has spun to.
  let swept = 0;
  let last = from.yaw;
  for (let t = 0.05; t <= 1.0001; t += 0.05) {
    const y = glide(from, to, t).yaw;
    swept += Math.abs(y - last);
    last = y;
  }
  assert.ok(swept <= Math.PI + 1e-6, `swept ${swept}`);
  // It lifts over the car on the way.
  assert.ok(glide(from, to, 0.5).pitch > (from.pitch + to.pitch) / 2);
});
