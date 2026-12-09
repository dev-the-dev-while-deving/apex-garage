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
    closest: (sel: string) => (sel === '[data-arrow]' && el.dataset.arrow ? el : null),
    querySelector: (sel: string) => (opts.children?.get(sel)?.[0] ?? null),
    querySelectorAll: (sel: string) => (opts.children?.get(sel) ?? []),
  };
  return el;
}

function makeTouchFixture() {
  const leftBtn = makeEl({ dataset: { arrow: 'left' } });
  const rightBtn = makeEl({ dataset: { arrow: 'right' } });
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
      ['[data-shift]', []],
    ]),
  });
  pedals.parentElement = root;
  return { root, steerZone, pedals, leftBtn, rightBtn, brakeBtn, gasBtn };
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
