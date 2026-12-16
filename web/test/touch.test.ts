import { test } from 'node:test';
import assert from 'node:assert/strict';
import { shapeSteer, slideSteer, TouchControls } from '../src/touch.ts';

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

function makeEl(opts: { dataset?: Record<string, string>; rect?: DOMRect; children?: Map<string, any[]> } = {}) {
  const listeners = new Map<string, ((e: any) => void)[]>();
  const classes = new Set<string>();
  const captured: number[] = [];
  let rectReads = 0;
  const el: any = {
    dataset: { ...(opts.dataset ?? {}) },
    hidden: false,
    style: {},
    captured,
    get rectReads() { return rectReads; },
    classList: {
      add: (c: string) => classes.add(c),
      remove: (c: string) => classes.delete(c),
      toggle: (c: string, on?: boolean) => (on === undefined ? (classes.has(c) ? classes.delete(c) : classes.add(c)) : on ? classes.add(c) : classes.delete(c)),
      contains: (c: string) => classes.has(c),
    },
    addEventListener: (t: string, fn: (e: any) => void) => {
      const list = listeners.get(t) ?? [];
      list.push(fn);
      listeners.set(t, list);
    },
    emit: (t: string, e: any) => {
      for (const fn of listeners.get(t) ?? []) fn(e);
    },
    setPointerCapture: (id: number) => captured.push(id),
    getBoundingClientRect: () => {
      rectReads++;
      return opts.rect ?? ({ left: 0, top: 0, right: 100, bottom: 100, width: 100, height: 100 } as DOMRect);
    },
    closest: (sel: string) => {
      if (sel === '[data-arrow]' && el.dataset.arrow) return el;
      if (sel === '[data-pedal]' && el.dataset.pedal) return el;
      if (sel === '[data-shift]' && el.dataset.shift) return el;
      return null;
    },
    querySelector: (sel: string) => (opts.children?.get(sel)?.[0] ?? null),
    querySelectorAll: (sel: string) => (opts.children?.get(sel) ?? []),
  };
  return el;
}

function makeTouchFixture() {
  const leftBtn = makeEl({ dataset: { arrow: 'left' } });
  const rightBtn = makeEl({ dataset: { arrow: 'right' } });
  const shiftDownBtn = makeEl({ dataset: { shift: 'down' } });
  const shiftUpBtn = makeEl({ dataset: { shift: 'up' } });
  const brakeBtn = makeEl({ dataset: { pedal: 'brake' }, rect: { left: 100, top: 200, right: 180, bottom: 330, width: 80, height: 130 } as DOMRect });
  const gasBtn = makeEl({ dataset: { pedal: 'gas' }, rect: { left: 200, top: 200, right: 280, bottom: 330, width: 80, height: 130 } as DOMRect });
  const ring = makeEl();
  const knob = makeEl();
  const steerZone = makeEl({
    children: new Map([
      ['[data-arrow]', [leftBtn, rightBtn]],
      ['.held', []],
    ]),
  });
  const pedals = makeEl({
    children: new Map([
      ['[data-pedal]', [brakeBtn, gasBtn]],
      ['.held', []],
    ]),
  });
  const root = makeEl({
    children: new Map([
      ['.t-steer', [steerZone]],
      ['.t-pedals', [pedals]],
      ['.t-ring', [ring]],
      ['.t-knob', [knob]],
      ['[data-shift]', [shiftDownBtn, shiftUpBtn]],
    ]),
  });
  pedals.parentElement = root;
  return { root, steerZone, pedals, leftBtn, rightBtn, shiftDownBtn, shiftUpBtn, brakeBtn, gasBtn };
}

function keyEv(key: string, target: any, extra: Record<string, any> = {}) {
  let prevented = false;
  let stopped = false;
  return {
    key,
    code: key === ' ' ? 'Space' : key,
    repeat: false,
    target,
    preventDefault() { prevented = true; },
    stopPropagation() { stopped = true; },
    get prevented() { return prevented; },
    get stopped() { return stopped; },
    ...extra,
  };
}

test('buttons mode captures pointer and releases cleanly on pointercancel', () => {
  const f = makeTouchFixture();
  const tc = new TouchControls(f.root);
  tc.setMode('buttons');
  f.steerZone.emit('pointerdown', { pointerId: 7, target: f.leftBtn, preventDefault() {} });
  assert.deepEqual(f.steerZone.captured, [7]);
  assert.ok(f.leftBtn.classList.contains('held'));
  assert.ok(tc.read(0.2).steer > 0);

  f.steerZone.emit('pointercancel', { pointerId: 7 });
  assert.ok(!f.leftBtn.classList.contains('held'));
  // Steering eases back to 0 once cancelled.
  assert.equal(tc.read(1.0).steer, 0);
});

test('pedals cache bounding rects on pointerdown instead of reflowing on every pointermove', () => {
  const f = makeTouchFixture();
  const tc = new TouchControls(f.root);
  f.pedals.emit('pointerdown', { pointerId: 3, clientX: 240, clientY: 250, preventDefault() {} });
  assert.equal(f.gasBtn.rectReads, 1);
  assert.equal(f.brakeBtn.rectReads, 1);
  assert.ok(tc.read(0.2).throttle > 0);

  // Slide thumb over to brake across many pointermove events: must not re-read layout rects.
  for (let i = 0; i < 10; i++) {
    f.pedals.emit('pointermove', { pointerId: 3, clientX: 140, clientY: 250, preventDefault() {} });
  }
  assert.equal(f.gasBtn.rectReads, 1);
  assert.equal(f.brakeBtn.rectReads, 1);
  const out = tc.read(0.2);
  assert.equal(out.throttle, 0);
  assert.ok(out.brake > 0);
});

test('keyboard Enter and Space engage and release brake and gas pedals without leaking events', () => {
  const f = makeTouchFixture();
  const tc = new TouchControls(f.root);

  const gasDown = keyEv('Enter', f.gasBtn);
  f.pedals.emit('keydown', gasDown);
  assert.ok(gasDown.prevented && gasDown.stopped);
  assert.ok(f.gasBtn.classList.contains('held'));
  assert.ok(tc.read(0.2).throttle > 0);

  const gasUp = keyEv('Enter', f.gasBtn);
  f.pedals.emit('keyup', gasUp);
  assert.ok(gasUp.prevented && gasUp.stopped);
  assert.ok(!f.gasBtn.classList.contains('held'));
  assert.equal(tc.read(0.2).throttle, 0);

  const brkDown = keyEv(' ', f.brakeBtn);
  f.pedals.emit('keydown', brkDown);
  assert.ok(brkDown.prevented && brkDown.stopped);
  assert.ok(f.brakeBtn.classList.contains('held'));
  assert.ok(tc.read(0.2).brake > 0);

  const brkUp = keyEv(' ', f.brakeBtn);
  f.pedals.emit('keyup', brkUp);
  assert.ok(brkUp.prevented && brkUp.stopped);
  assert.ok(!f.brakeBtn.classList.contains('held'));
  assert.equal(tc.read(0.2).brake, 0);
});

test('keyboard Enter and Space steer in buttons mode and ignore non-buttons modes', () => {
  const f = makeTouchFixture();
  const tc = new TouchControls(f.root);

  // Slide mode ignores arrow keydowns.
  const ignored = keyEv('Enter', f.leftBtn);
  f.steerZone.emit('keydown', ignored);
  assert.ok(!ignored.prevented && !ignored.stopped);
  assert.ok(!f.leftBtn.classList.contains('held'));

  tc.setMode('buttons');
  const leftDown = keyEv(' ', f.leftBtn);
  f.steerZone.emit('keydown', leftDown);
  assert.ok(leftDown.prevented && leftDown.stopped);
  assert.ok(f.leftBtn.classList.contains('held'));
  assert.ok(tc.read(0.2).steer > 0);

  const leftUp = keyEv(' ', f.leftBtn);
  f.steerZone.emit('keyup', leftUp);
  assert.ok(leftUp.prevented && leftUp.stopped);
  assert.ok(!f.leftBtn.classList.contains('held'));
  assert.equal(tc.read(1.0).steer, 0);

  const rightDown = keyEv('Enter', f.rightBtn);
  f.steerZone.emit('keydown', rightDown);
  assert.ok(f.rightBtn.classList.contains('held'));
  assert.ok(tc.read(0.2).steer < 0);

  f.steerZone.emit('keyup', keyEv('Enter', f.rightBtn));
  assert.ok(!f.rightBtn.classList.contains('held'));
});

test('shift buttons activate via keyboard Enter/Space and synthetic click without duplicating pointer taps', () => {
  const f = makeTouchFixture();
  const tc = new TouchControls(f.root);

  const upKey = keyEv('Enter', f.shiftUpBtn);
  f.shiftUpBtn.emit('keydown', upKey);
  assert.ok(upKey.prevented && upKey.stopped);
  assert.equal(tc.read(0.016).shiftUp, true);

  // Held key repeat must not fire duplicate shifts.
  const upRepeat = keyEv('Enter', f.shiftUpBtn, { repeat: true });
  f.shiftUpBtn.emit('keydown', upRepeat);
  assert.ok(upRepeat.prevented && upRepeat.stopped);
  assert.equal(tc.read(0.016).shiftUp, false);

  const downKey = keyEv(' ', f.shiftDownBtn);
  f.shiftDownBtn.emit('keydown', downKey);
  assert.ok(downKey.prevented && downKey.stopped);
  assert.equal(tc.read(0.016).shiftDown, true);

  // Pointer tap shifts once on pointerdown; trailing pointer click (detail >= 1) does not duplicate.
  f.shiftUpBtn.emit('pointerdown', { preventDefault() {} });
  assert.equal(tc.read(0.016).shiftUp, true);
  f.shiftUpBtn.emit('click', { detail: 1 });
  assert.equal(tc.read(0.016).shiftUp, false);

  // Programmatic / assistive-tech click (detail === 0) still shifts.
  f.shiftDownBtn.emit('click', { detail: 0 });
  assert.equal(tc.read(0.016).shiftDown, true);
});

test('blur and release clear keyboard-held pedals and arrows, and pointer release keeps keyboard holds active', () => {
  const f = makeTouchFixture();
  const tc = new TouchControls(f.root);
  tc.setMode('buttons');

  // Hold gas via keyboard and pointer simultaneously; pointer release must not cancel keyboard hold.
  f.pedals.emit('keydown', keyEv('Space', f.gasBtn, { key: ' ', code: 'Space' }));
  f.pedals.emit('pointerdown', { pointerId: 9, clientX: 240, clientY: 250, preventDefault() {} });
  f.pedals.emit('pointerup', { pointerId: 9 });
  assert.ok(f.gasBtn.classList.contains('held'));
  assert.ok(tc.read(0.2).throttle > 0);

  // Blur clears the keyboard-held pedal.
  f.gasBtn.emit('blur', {});
  assert.ok(!f.gasBtn.classList.contains('held'));
  assert.equal(tc.read(0.2).throttle, 0);

  // Blur clears keyboard-held steering arrow.
  f.steerZone.emit('keydown', keyEv('Enter', f.leftBtn));
  assert.ok(f.leftBtn.classList.contains('held'));
  f.leftBtn.emit('blur', {});
  assert.ok(!f.leftBtn.classList.contains('held'));
  assert.equal(tc.read(1.0).steer, 0);

  // release() clears all keyboard holds at once.
  f.pedals.emit('keydown', keyEv('Enter', f.brakeBtn));
  f.steerZone.emit('keydown', keyEv(' ', f.rightBtn));
  assert.ok(f.brakeBtn.classList.contains('held'));
  assert.ok(f.rightBtn.classList.contains('held'));
  tc.release();
  assert.ok(!f.brakeBtn.classList.contains('held'));
  assert.ok(!f.rightBtn.classList.contains('held'));
  const out = tc.read(0.2);
  assert.equal(out.brake, 0);
  assert.equal(out.steer, 0);
});
