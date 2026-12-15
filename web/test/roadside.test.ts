import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Roadside, parsePlaces, Kind, START_L, TANK_L, albumKeys, stampLabel } from '../src/roadside.ts';

const places = parsePlaces([
  1000, Kind.Stall, 1, 0, 4,
  2000, Kind.Checkpoint, 1, 0, 4,
  3500, Kind.Fuel, -1, 0, 0,
  5000, Kind.Viewpoint, 1, 0, 5,
]);

/// Drive from `s0` to `s1` at `v` m/s, burning `lPerM` litres a metre; returns everything flashed.
function drive(r: Roadside, from: { s: number; burnt: number }, s1: number, v: number, lPerM = 0, biome = 4): string[] {
  const out: string[] = [];
  const dt = 0.1;
  while (from.s < s1) {
    from.s += v * dt;
    from.burnt += v * dt * lPerM;
    const said = r.update({ s: from.s, speed: v, burnt: from.burnt, dt, biome });
    if (said.flash) out.push(said.flash);
  }
  return out;
}

function stop(r: Roadside, at: { s: number; burnt: number }, seconds: number, biome = 4): string[] {
  const out: string[] = [];
  for (let t = 0; t < seconds; t += 0.1) {
    const said = r.update({ s: at.s, speed: 0, burnt: at.burnt, dt: 0.1, biome });
    if (said.flash) out.push(said.flash);
  }
  return out;
}

test('stopping at a chai stall pans the camera and stamps a postcard, once', () => {
  const r = new Roadside();
  r.setPlaces(places);
  const at = { s: 0, burnt: 0 };
  const ahead = drive(r, at, 990, 20);
  assert.ok(ahead.some((f) => f.startsWith('CHAI STALL AHEAD')), ahead.join('|'));
  const said = stop(r, at, 2);
  assert.ok(r.panning, 'the camera pans while stopped');
  assert.ok(said.some((f) => f.includes('POSTCARD STAMPED')), said.join('|'));
  assert.ok(r.stamps.has('chai:Ghat') && r.stamps.has('region:Ghat'));
  drive(r, at, 1100, 10);
  assert.equal(r.panning, null, 'driving on ends the pan');
});

test('checkpoints are counted, with no clock', () => {
  const r = new Roadside();
  r.setPlaces(places);
  const said = drive(r, { s: 0, burnt: 0 }, 2100, 25);
  assert.equal(r.checkpoints, 1);
  assert.ok(said.some((f) => f.startsWith('CHECKPOINT 1')));
});

test('fuel burns with the physics, runs dry into a limp, and a station fills the tank', () => {
  const r = new Roadside();
  r.setPlaces(places);
  const at = { s: 0, burnt: 0 };
  // Burn the whole start tank by 3000 m.
  const said = drive(r, at, 3000, 25, START_L / 2900);
  assert.ok(said.some((f) => f.startsWith('FUEL LOW')));
  assert.ok(r.dry, 'dry before the station');
  assert.ok(said.some((f) => f.startsWith('OUT OF FUEL')));
  drive(r, at, 3500, 8, 0);
  const pump = stop(r, at, 8, 0);
  assert.equal(r.fuel, TANK_L);
  assert.ok(!r.dry && pump.some((f) => f.startsWith('TANK FULL')), pump.join('|'));
  assert.ok(r.stamps.has('fuel'));
});

test('the album lists every region and its stops', () => {
  const keys = albumKeys();
  // 12 regions, and 3 stops in each but the city.
  assert.equal(keys.length, 45);
  assert.ok(keys.includes('region:City') && !keys.includes('village:City'));
  assert.ok(keys.includes('chai:Ghat') && keys.includes('dhaba:Desert'));
  assert.equal(stampLabel('view:Pass'), 'Viewpoint · Pass');
});
