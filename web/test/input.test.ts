// Controller curves, wheel mapping and calibration. Run: node --experimental-strip-types --test web/test/input.test.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { curve, stick, axisAmount, wheelSteer, Calibration, rumble, wheelForce, looksLikeWheel, DEFAULT_CURVES, type WheelMap } from '../src/input.ts';

test('sticks: nothing inside the dead zone, full at the edge, gentle in the middle', () => {
  const c = { ...DEFAULT_CURVES, deadzone: 0.1, linearity: 2 };
  assert.equal(stick(0.05, c), 0);
  assert.equal(stick(1, c), 1);
  assert.equal(stick(-1, c), -1);
  const half = stick(0.55, c);
  assert.ok(half > 0.2 && half < 0.3, `half travel ${half}`);
});

test('pedal curves keep the ends and soften the start', () => {
  assert.equal(curve(0, 2), 0);
  assert.equal(curve(1, 2), 1);
  assert.equal(curve(0.5, 2), 0.25);
  assert.equal(curve(1.5, 1), 1);
});

test('pedal axes map either way round', () => {
  assert.equal(axisAmount(1, { axis: 2, rest: 1, full: -1 }), 0);
  assert.equal(axisAmount(-1, { axis: 2, rest: 1, full: -1 }), 1);
  assert.equal(axisAmount(0, { axis: 2, rest: 1, full: -1 }), 0.5);
});

const wheel: WheelMap = {
  id: 'G29', rangeDeg: 900, carLockDeg: 540,
  steer: { axis: 0, rest: 0, full: -1 }, throttle: { axis: 2, rest: 1, full: -1 }, brake: { axis: 3, rest: 1, full: -1 }, clutch: null,
};

test("a wheel steers by its angle against the car's lock", () => {
  // Full left on a 900° wheel is 450°, past the car's 270° each way: full lock.
  assert.equal(wheelSteer(-1, wheel), 1);
  assert.equal(wheelSteer(1, wheel), -1);
  // 135° left (0.3 of the wheel's half range) is half the car's lock.
  assert.ok(Math.abs(wheelSteer(-0.3, wheel) - 0.5) < 1e-9);
  assert.equal(wheelSteer(0, wheel), 0);
});

test('calibration finds each axis by what moved most', () => {
  const c = new Calibration('G29');
  assert.equal(c.next([0, 0, 1, 1, 1]), null); // at rest
  assert.equal(c.next([-1, 0, 1, 1, 1]), null); // full left
  assert.equal(c.next([-0.02, 0, -1, 1, 1]), null); // throttle
  assert.ok(c.next([0, 0, 1, 1, 0.9]) !== null, 'too little movement is refused');
  assert.equal(c.next([0, 0, 1, -1, 1]), null); // brake
  assert.equal(c.next([0, 0, 1, 1, 1], true), null); // no clutch
  const w = c.result()!;
  assert.deepEqual([w.steer.axis, w.throttle.axis, w.brake.axis, w.clutch], [0, 2, 3, null]);
  assert.equal(w.throttle.full, -1);
});

test('rumble and wheel force stay in range and scale with strength', () => {
  const f = { pull: 1.4, road: 2, bump: 3, speed: 60, grip: [1.3, 1.2, 1, 1], abs: true };
  const r = rumble(f, 0.5);
  assert.ok(r.strong <= 0.5 && r.weak <= 0.5 && r.strong > 0);
  assert.ok(Math.abs(wheelForce(f, 0.5, 1, 0)) <= 1);
  assert.equal(wheelForce({ ...f, pull: 0, road: 0, bump: 0 }, 0, 1, 0), 0);
  // Parked with the wheel turned left: the centring spring pulls it right.
  assert.ok(wheelForce({ pull: 0, road: 0, bump: 0, speed: 0, grip: [0, 0, 0, 0], abs: false }, 0.5, 1, 0) < 0);
});

test('wheels are told apart from gamepads by name', () => {
  assert.ok(looksLikeWheel('Logitech G29 Driving Force Racing Wheel (Vendor: 046d Product: c24f)'));
  assert.ok(!looksLikeWheel('Xbox 360 Controller (XInput STANDARD GAMEPAD)'));
});
