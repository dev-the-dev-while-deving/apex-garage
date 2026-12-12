import { test } from 'node:test';
import assert from 'node:assert/strict';
import { setupSheet, pick, changes, partsFor, readSetup, figures, downforceKg } from '../src/garage.ts';

const ups = [
  { id: 'f1-wing-low', name: 'Low-downforce wings', group: 'wing' },
  { id: 'f1-wing-high', name: 'High-downforce wings', group: 'wing' },
  { id: 'f1-tyres-soft', name: 'Soft compound', group: 'tyres' },
  { id: 'mx5-wing', name: 'other', group: 'paint' },
];

test('the sheet lists each group with the car\'s own setting first', () => {
  const sheet = setupSheet(ups);
  assert.deepEqual(sheet.map((g) => g.group), ['wing', 'tyres']);
  assert.equal(sheet[0].options[0].id, '');
  assert.equal(sheet[0].options.length, 3);
});

test('one change a night: picking in a second group puts the first back', () => {
  const driven = { wing: 'f1-wing-low' };
  const a = pick(driven, 'tyres', 'f1-tyres-soft');
  assert.deepEqual(changes(driven, a), ['tyres']);
  const b = pick(driven, 'wing', 'f1-wing-high');
  assert.deepEqual(b, { wing: 'f1-wing-high' });
  assert.deepEqual(changes(driven, b), ['wing']);
  assert.deepEqual(pick(driven, 'wing', ''), {});
  assert.deepEqual(partsFor({ wing: 'f1-wing-high', tyres: 'f1-tyres-soft' }, ups).map((u) => u.id), ['f1-wing-high', 'f1-tyres-soft']);
});

test('a stored setup is checked before it is trusted', () => {
  assert.deepEqual(readSetup(null), {});
  assert.deepEqual(readSetup(['x']), {});
  assert.deepEqual(readSetup({ wing: 'f1-wing-low', paint: 'red', tyres: 3 }), { wing: 'f1-wing-low' });
});

test('before and after figures say which way is better', () => {
  const f = figures({ top_speed_kmh: 330, zero_to_100_kmh_s: 2.6, braking_100_0_m: 30, max_lateral_g: 4 },
    { top_speed_kmh: 345, zero_to_100_kmh_s: 2.6, braking_100_0_m: 31, max_lateral_g: 3.8 });
  assert.deepEqual(f.map((x) => x.better), [true, null, false, false]);
  assert.equal(f[0].after, '345 km/h');
});

test('downforce comes from the vehicle file\'s lift areas', () => {
  const car = JSON.stringify({ components: [{ type: 'aero', lift_area_front_m2: { v: -1.9 }, lift_area_rear_m2: { v: -2.6 } }] });
  assert.ok(Math.abs(downforceKg(car) - 1355) < 2);
  assert.equal(downforceKg('{}'), 0);
});
