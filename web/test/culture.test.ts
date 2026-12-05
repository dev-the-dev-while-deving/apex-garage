import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cleanPaint, hexToRgb, rgbToHex, liveryJson, DEFAULT_PAINT, swatchCss } from '../src/livery.ts';
import { LapTraces, deltaTrace, chartSvg } from '../src/telemetry.ts';
import { Collection } from '../src/collection.ts';

test('paint colours round-trip and bad saves fall back to defaults', () => {
  assert.equal(rgbToHex(hexToRgb('#1f4fbf')), '#1f4fbf');
  const p = cleanPaint({ paint: 'red', pattern: 'zebra' as never, number: 120, width: 9 });
  assert.equal(p.paint, DEFAULT_PAINT.paint);
  assert.equal(p.pattern, 'plain');
  assert.equal(p.number, null);
  assert.equal(p.width, 0.4);
  assert.equal(cleanPaint(null).stripe, DEFAULT_PAINT.stripe);
});

test('plain paint sends no livery; a pattern or number does', () => {
  assert.equal(liveryJson(DEFAULT_PAINT), '');
  const j = JSON.parse(liveryJson({ ...DEFAULT_PAINT, number: 7 }));
  assert.equal(j.number, 7);
  assert.equal(j.pattern, 'plain');
  assert.deepEqual(j.stripe.map((x: number) => Math.round(x * 255)), [242, 242, 242]);
  assert.match(swatchCss({ ...DEFAULT_PAINT, pattern: 'twin_stripes' }), /linear-gradient/);
});

function drive(t: LapTraces, lapS: number, kmh: (d: number) => number, from = 0) {
  let d = 0;
  for (let s = 0; s <= lapS; s += 0.05) {
    const v = kmh(d);
    t.push(from + s, v, 1, 0, 3);
    d += (v / 3.6) * 0.05;
  }
}

test('laps are traced by distance and the best valid lap is kept', () => {
  const t = new LapTraces();
  drive(t, 60, () => 72); // 20 m/s for 60 s: 1200 m
  t.endLap(1, 60, true);
  assert.ok(t.last && Math.abs(t.last.samples.at(-1)!.d - 1200) < 10);
  assert.equal(t.best, t.last);
  drive(t, 50, () => 90, 100);
  t.endLap(2, 50, false); // cut the track: not a best
  assert.equal(t.best!.lap, 1);
  assert.equal(t.last!.lap, 2);
  drive(t, 55, () => 80, 200);
  t.endLap(3, 55, true);
  assert.equal(t.best!.lap, 3);
});

test('the delta trace shows where a lap lost time', () => {
  const a = new LapTraces();
  drive(a, 60, () => 72);
  a.endLap(1, 60, true);
  const b = new LapTraces();
  drive(b, 66, (d) => (d < 600 ? 72 : 60));
  b.endLap(1, 66, true);
  const dt = deltaTrace(b.last!, a.last!);
  assert.ok(Math.abs(dt[Math.floor(dt.length / 4)].dt) < 0.3, 'level over the first half');
  assert.ok(dt.at(-1)!.dt > 4, `about 5 s lost by the end: ${dt.at(-1)!.dt}`);
  const svg = chartSvg([{ points: dt.map((p) => ({ x: p.d, y: p.dt })), color: '#f00', label: 'delta' }], { w: 300, h: 80, xMax: 1200, yMin: -1, yMax: 6, unit: 's' });
  assert.match(svg, /^<svg/);
  assert.match(svg, /stroke-dasharray/);
});

test('the collection saves, renames, replaces and removes builds', () => {
  const store = new Map<string, string>();
  const c = new Collection({ get: (k) => store.get(k) ?? null, set: (k, v) => void store.set(k, v) });
  const a = c.save({ name: 'Track day', car: 'mx5-nd2', build: { tyre: 'semi-slick' }, paint: DEFAULT_PAINT, buildId: 'b1' });
  c.save({ name: 'Stock', car: 'mx5-nd2', build: {}, paint: DEFAULT_PAINT, buildId: 'stock' });
  assert.equal(c.list().length, 2);
  assert.equal(c.list()[0].name, 'STOCK', 'newest first, names in capitals');
  c.save({ ...a, name: 'Track day v2' });
  assert.equal(c.list().length, 2, 'same id replaces');
  assert.equal(c.get(a.id)!.name, 'TRACK DAY V2');
  const again = new Collection({ get: (k) => store.get(k) ?? null, set: (k, v) => void store.set(k, v) });
  assert.equal(again.list().length, 2, 'kept between visits');
  again.remove(a.id);
  assert.equal(again.list().length, 1);
  assert.equal(c.save({ name: '', car: 'x', build: {}, paint: DEFAULT_PAINT, buildId: 's' }).name, 'UNTITLED BUILD');
});
