import { test } from 'node:test';
import assert from 'node:assert/strict';
import { shapeSteer, slideSteer } from '../src/touch.ts';

test('a resting thumb does not steer', () => {
  assert.equal(slideSteer(0, 100), -0);
  assert.equal(slideSteer(3, 100), -0);
});

test('sliding right steers right, left steers left, in proportion', () => {
  const small = slideSteer(30, 100);
  const big = slideSteer(70, 100);
  assert.ok(small < 0 && big < small, `${small} ${big}`);
  assert.ok(slideSteer(-30, 100) > 0);
  assert.equal(slideSteer(100, 100), -1);
  assert.equal(slideSteer(500, 100), -1);
});

test('small inputs are finer than large ones', () => {
  assert.ok(shapeSteer(0.2) < 0.2);
  assert.equal(shapeSteer(1), 1);
  assert.equal(shapeSteer(-1), -1);
});
