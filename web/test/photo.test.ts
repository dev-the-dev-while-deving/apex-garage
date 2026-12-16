import { test } from 'node:test';
import assert from 'node:assert/strict';
import { photoGestures } from '../src/photo.ts';

/// A stand-in for the photo screen: records listeners and lets a test fire events at it.
function screen() {
  const on = new Map<string, ((e: any) => void)[]>();
  const el = {
    captured: [] as number[],
    addEventListener(type: string, fn: (e: any) => void) { on.set(type, [...(on.get(type) ?? []), fn]); },
    setPointerCapture(id: number) { el.captured.push(id); },
    classList: { has: new Set<string>(), toggle(n: string, v?: boolean) { if (v) this.has.add(n); else this.has.delete(n); } },
    fire(type: string, e: Record<string, unknown>) { for (const fn of on.get(type) ?? []) fn({ preventDefault() {}, target: null, ...e }); },
  };
  return el;
}

const button = { closest: (sel: string) => (sel.includes('button') ? {} : null) };

test('dragging across the photo screen turns the camera', () => {
  const el = screen();
  const turns: number[][] = [];
  photoGestures(el, () => true, (y, p, z) => turns.push([y, p, z]));
  el.fire('pointerdown', { pointerId: 1, clientX: 100, clientY: 100 });
  el.fire('pointermove', { pointerId: 1, clientX: 200, clientY: 120 });
  el.fire('pointerup', { pointerId: 1 });
  assert.equal(turns.length, 1);
  assert.ok(turns[0][0] < 0 && turns[0][1] > 0 && turns[0][2] === 1, `${turns[0]}`);
  assert.deepEqual(el.captured, [1]);
  assert.equal(el.classList.has.has('dragging'), false);
});

test('the wheel zooms, out when scrolling down', () => {
  const el = screen();
  const turns: number[][] = [];
  photoGestures(el, () => true, (y, p, z) => turns.push([y, p, z]));
  el.fire('wheel', { deltaY: 300 });
  assert.equal(turns.length, 1);
  assert.ok(turns[0][2] > 1);
});

test('two fingers pinching apart zoom in', () => {
  const el = screen();
  const zooms: number[] = [];
  photoGestures(el, () => true, (_y, _p, z) => zooms.push(z));
  el.fire('pointerdown', { pointerId: 1, clientX: 100, clientY: 100 });
  el.fire('pointerdown', { pointerId: 2, clientX: 200, clientY: 100 });
  el.fire('pointermove', { pointerId: 2, clientX: 210, clientY: 100 });
  el.fire('pointermove', { pointerId: 2, clientX: 300, clientY: 100 });
  assert.ok(zooms.at(-1)! < 1, `${zooms}`);
});

test('presses on the buttons and outside photo mode leave the camera alone', () => {
  const el = screen();
  let on = true;
  const turns: number[][] = [];
  photoGestures(el, () => on, (y, p, z) => turns.push([y, p, z]));
  el.fire('pointerdown', { pointerId: 1, clientX: 100, clientY: 100, target: button });
  el.fire('pointermove', { pointerId: 1, clientX: 200, clientY: 100 });
  el.fire('wheel', { deltaY: 100, target: button });
  on = false;
  el.fire('pointerdown', { pointerId: 2, clientX: 100, clientY: 100 });
  el.fire('pointermove', { pointerId: 2, clientX: 200, clientY: 100 });
  el.fire('wheel', { deltaY: 100 });
  assert.equal(turns.length, 0);
});
