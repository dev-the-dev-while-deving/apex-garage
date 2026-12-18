import { test } from 'node:test';
import assert from 'node:assert/strict';
import { zoomStep, spanText, toMap, plotLine, placeLabels, readMarks, SPANS } from '../src/world-map.ts';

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
