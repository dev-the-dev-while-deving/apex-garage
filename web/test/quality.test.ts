import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Governor, pixelStep, effectsFor, shadowsAt, LEVELS, LOW_LEVEL } from '../src/quality.ts';

/// Feed `seconds` of frames at `fps` and answer the level afterwards.
function run(g: Governor, fps: number, seconds: number): number {
  for (let t = 0; t < seconds; t += 1 / fps) g.frame(1 / fps);
  return g.level;
}

test('each level down costs less, and pixels grow by at most one size, only at the bottom', () => {
  assert.equal(pixelStep(0), 0);
  for (let l = 1; l < LEVELS.length; l++) {
    assert.ok(pixelStep(l) >= pixelStep(l - 1));
    const cheaper = pixelStep(l) > pixelStep(l - 1) || LEVELS[l].effects < LEVELS[l - 1].effects || (shadowsAt(l - 1) && !shadowsAt(l));
    assert.ok(cheaper, `level ${l} changes nothing`);
  }
  assert.equal(pixelStep(LEVELS.length - 1), 1);
  for (let l = 0; l < LEVELS.length - 1; l++) assert.equal(pixelStep(l), 0, `level ${l} keeps the look's pixels`);
  assert.equal(pixelStep(LOW_LEVEL), 0, 'LOW keeps the look\'s pixels');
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
  // Fewer particles alone isn't judged: it goes on to dropping the tracing before deciding.
  run(g, 30, 2.1);
  assert.equal(g.level, 2);
  assert.ok(!g.frozen);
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
  assert.equal(new Governor('auto', 99).level, LEVELS.length - 1);
  assert.equal(new Governor('auto', 'x' as unknown as number).level, 0);
});
