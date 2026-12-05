import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Governor, pixelFloor, effectsFor, LOW_LEVEL } from '../src/quality.ts';

/// Feed `seconds` of frames at `fps` and answer the level afterwards.
function run(g: Governor, fps: number, seconds: number): number {
  for (let t = 0; t < seconds; t += 1 / fps) g.frame(1 / fps);
  return g.level;
}

test('the pixel floor keeps the world to the level lines', () => {
  assert.equal(pixelFloor(0, 1080), 1);
  assert.equal(pixelFloor(1, 1080), 3);
  assert.equal(pixelFloor(2, 1080), 4);
  assert.equal(pixelFloor(3, 720), 4);
  assert.equal(effectsFor(0, 2), 2);
  assert.equal(effectsFor(1, 2), 1);
  assert.equal(effectsFor(3, 2), 0);
  assert.equal(effectsFor(1, 0), 0);
});

test('a fast device stays at full quality', () => {
  const g = new Governor('auto');
  assert.equal(run(g, 60, 30), 0);
});

test('a slow device steps down while each step helps', () => {
  const g = new Governor('auto');
  assert.equal(run(g, 35, 2.1), 1);
  assert.equal(run(g, 44, 2.1), 2);
  assert.equal(run(g, 58, 7), 2, 'holds until it has had room for a while');
  assert.equal(run(g, 58, 3), 1);
});

test('when lowering buys nothing it goes back to full quality and stops', () => {
  // A 30 Hz screen: every level runs at 30.
  const g = new Governor('auto');
  run(g, 30, 2.1);
  assert.equal(g.level, 1);
  run(g, 30, 2.1);
  assert.equal(g.level, 0);
  assert.ok(g.frozen);
  assert.equal(run(g, 30, 20), 0);
});

test('with room to spare it tries a level up, and goes back if that was too much', () => {
  const g = new Governor('auto', 2);
  assert.equal(run(g, 59, 8.5), 1);
  assert.equal(run(g, 40, 2.1), 2);
  assert.ok(g.frozen);
  assert.equal(run(g, 59, 20), 2);
});

test('fixed settings never move, and long gaps are ignored', () => {
  assert.equal(run(new Governor('high'), 20, 10), 0);
  assert.equal(run(new Governor('low'), 60, 30), LOW_LEVEL);
  const g = new Governor('auto');
  for (let i = 0; i < 20; i++) g.frame(0.5);
  assert.equal(g.level, 0);
  assert.equal(new Governor('auto', 99).level, 3);
  assert.equal(new Governor('auto', 'x' as unknown as number).level, 0);
});
