import { test } from 'node:test';
import assert from 'node:assert/strict';
import { pickPlace, fromMap, zoomStep, spanText, toMap, plotLine, placeLabels, readMarks, SPANS } from '../src/world-map.ts';

test('zoom steps stay within the spans', () => {
  assert.equal(zoomStep(15000, 1), 50000);
  assert.equal(zoomStep(15000, -1), 5000);
  assert.equal(zoomStep(SPANS[0], -1), SPANS[0]);
  assert.equal(zoomStep(SPANS[SPANS.length - 1], 1), SPANS[SPANS.length - 1]);
});

test('scale text', () => {
  assert.equal(spanText(800), '800 M');
  assert.equal(spanText(15000), '15 KM');
});

test('north is up and the middle is the centre', () => {
  assert.deepEqual(toMap(100, 100, 1000, 200, 100, 100), [100, 100]);
  const [, y] = toMap(0, 0, 1000, 200, 0, 250);
  assert.ok(y < 100);
});

test('lines are drawn pixel by pixel and clipped', () => {
  const img = new Uint8ClampedArray(10 * 10 * 4);
  plotLine(img, 10, 10, 0, 0, 9, 9, [255, 0, 0]);
  assert.equal(img[(5 * 10 + 5) * 4], 255);
  plotLine(img, 10, 10, -50, -50, -40, -40, [0, 255, 0]);
  assert.ok(!img.some((v, i) => i % 4 === 1 && v === 255));
});

test('overlapping labels keep the city', () => {
  const kept = placeLabels([
    { x: 0.5, y: 0.5, text: 'TOWNY', big: false },
    { x: 0.5, y: 0.5, text: 'BIG CITY', big: true },
    { x: 0.1, y: 0.1, text: 'FAR', big: false },
  ], 560);
  assert.deepEqual(kept.map((k) => k.text), ['BIG CITY', 'FAR']);
});

test('marks are read six numbers at a time with their names', () => {
  const m = readMarks([2, 1, 2, 1, 2, 3, 0, 0, 0, 5, 5, 1], ['Ashford', '']);
  assert.equal(m.length, 2);
  assert.equal(m[0].name, 'Ashford');
  assert.equal(m[1].kind, 0);
});

test('a click picks the nearest place within reach', () => {
  const places = [{ x: 0, y: 0, name: 'A', kind: 'CITY' }, { x: 1000, y: 0, name: 'B', kind: 'TOWN' }];
  assert.equal(pickPlace(places, 900, 50, 300)?.name, 'B');
  assert.equal(pickPlace(places, 500, 500, 300), null);
});

test('fromMap undoes toMap', () => {
  const v = { cx: 300, cy: -200, span: 5000 };
  const [px, py] = toMap(v.cx, v.cy, v.span, 560, 1234, 567);
  const [x, y] = fromMap(v, 560, px, py);
  assert.ok(Math.abs(x - 1234) < 1e-6 && Math.abs(y - 567) < 1e-6);
});
