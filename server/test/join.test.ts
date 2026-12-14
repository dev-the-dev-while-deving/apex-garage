import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { resolveJoinVehicle, ratedField } from '../src/join.ts';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');

function modifiedMx5With400kgBody(): string {
  const mx5 = JSON.parse(fs.readFileSync(path.join(repoRoot, 'vehicles/mx5-nd2.json'), 'utf8'));
  for (const c of mx5.components) {
    if (c.kind === 'body') c.mass_kg.v = 400;
  }
  return JSON.stringify(mx5);
}

const stubRebuild = (payload: string) => {
  const p = JSON.parse(payload) as { car: string; build: Record<string, string>; parts: Record<string, string> };
  if (p.car !== 'mazda-mx5-nd2-sport-6mt') return JSON.stringify({ ok: false, error: `there is no car "${p.car}"` });
  const custom = Object.keys(p.parts ?? {}).length > 0;
  return JSON.stringify({
    ok: true,
    car: p.car,
    vehicle: `{"rebuilt":"${p.car}","parts":${Object.keys(p.build).length}}`,
    pi: 450,
    class: 'C',
    parts: Object.keys(p.build).length,
    custom,
  });
};

const stubMeasure = () => JSON.stringify({ pi: 620, class: 'A' });

test('raw vehicle JSON is always forced to custom=true even when client sends custom=false', () => {
  const customMx5 = modifiedMx5With400kgBody();
  let rebuildCalled = false;
  const resolved = resolveJoinVehicle(
    {
      t: 'join',
      name: 'Attacker',
      pid: 'a'.repeat(32),
      custom: false,
      vehicle: customMx5,
      laps: 1,
      mode: 'fun',
    },
    (p) => {
      rebuildCalled = true;
      return stubRebuild(p);
    },
    stubMeasure,
  );
  assert.equal(rebuildCalled, false);
  assert.equal(resolved.custom, true);
  assert.equal(resolved.vehicle, customMx5);
  assert.equal(resolved.pi, 620);
  assert.equal(resolved.cls, 'A');
});

test('structured stock/catalogue build rebuilds vehicle server-side and ignores m.vehicle and m.custom', () => {
  const tamperedVehicle = modifiedMx5With400kgBody();
  const resolved = resolveJoinVehicle(
    {
      t: 'join',
      name: 'Legit',
      pid: 'b'.repeat(32),
      custom: true, // client flag ignored in both directions
      car: 'mazda-mx5-nd2-sport-6mt',
      build: { engine: 'engine-v8-5000-crossplane' },
      parts: {},
      vehicle: tamperedVehicle,
    },
    stubRebuild,
    stubMeasure,
  );
  assert.equal(resolved.custom, false);
  assert.notEqual(resolved.vehicle, tamperedVehicle);
  assert.equal(resolved.vehicle, '{"rebuilt":"mazda-mx5-nd2-sport-6mt","parts":1}');
  assert.equal(resolved.pi, 450);
  assert.equal(resolved.cls, 'C');
  assert.equal(resolved.buildLabel, 'tuned');
});

test('structured build with custom parts forces custom=true even when client sends custom=false', () => {
  const customPart = fs
    .readFileSync(path.join(repoRoot, 'parts/engine-v6-3500.json'), 'utf8')
    .replace('engine-v6-3500', 'my-v6');
  const resolved = resolveJoinVehicle(
    {
      t: 'join',
      name: 'Modder',
      pid: 'c'.repeat(32),
      custom: false,
      car: 'mazda-mx5-nd2-sport-6mt',
      build: { engine: 'my-v6' },
      parts: { 'my-v6': customPart },
    },
    stubRebuild,
    stubMeasure,
  );
  assert.equal(resolved.custom, true);
});

test('invalid structured build or non-object parts throws', () => {
  assert.throws(
    () =>
      resolveJoinVehicle(
        { t: 'join', car: 'batmobile', build: {} },
        stubRebuild,
        stubMeasure,
      ),
    /no car/,
  );
  assert.throws(
    () =>
      resolveJoinVehicle(
        { t: 'join', car: 'mazda-mx5-nd2-sport-6mt', build: {}, parts: 'not-an-object' },
        stubRebuild,
        stubMeasure,
      ),
    /parts must be an object/,
  );
});

test('ratedField excludes custom players even if pid is non-empty (defense in depth)', () => {
  const players = [
    { id: 1, pid: 'a'.repeat(32), name: 'Attacker', racing: true, custom: true },
    { id: 2, pid: 'b'.repeat(32), name: 'Legit1', racing: true, custom: false },
    { id: 3, pid: 'c'.repeat(32), name: 'Legit2', racing: true, custom: false },
  ];
  const order = [
    { id: 1, finish: 45.0 },
    { id: 2, finish: 60.0 },
    { id: 3, finish: 61.0 },
  ];
  const field = ratedField(order, players);
  assert.equal(field.length, 2);
  assert.deepEqual(
    field.map((f) => f.pid),
    ['b'.repeat(32), 'c'.repeat(32)],
  );
});
