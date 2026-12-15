import { test } from 'node:test';
import assert from 'node:assert/strict';
import { tyreVoice, roadVoice, limitCue, shiftOf, squealOf } from '../src/drive-feel.ts';

const road = [0, 0, 0, 0];

test('tyres are quiet well inside their grip', () => {
  const v = tyreVoice([0.5, 0.5, 0.4, 0.4], [0.1, 0.1, 0.1, 0.1], road, 30);
  assert.equal(v.squealL, 0);
  assert.equal(v.squealR, 0);
  assert.equal(limitCue([0.5, 0.5, 0.4, 0.4], [0.1, 0.1, 0.1, 0.1], road, 30), 0);
});

test('a tyre sings quietly near its limit and squeals loudly in a slide', () => {
  const near = squealOf(0.97, 0.3, 0, 30);
  const slide = squealOf(1.1, 4, 0, 30);
  assert.ok(near > 0.05 && near <= 0.2, String(near));
  assert.ok(slide > 0.8, String(slide));
  // Louder the closer to the limit.
  assert.ok(squealOf(0.9, 0.3, 0, 30) < near);
});

test('the squeal comes from the side whose tyres are working', () => {
  // Turning left: the right-hand tyres carry the load and reach the limit first.
  const v = tyreVoice([0.6, 1.05, 0.6, 1.05], [0.3, 2.5, 0.3, 2.5], road, 30);
  assert.ok(v.squealR > v.squealL);
  assert.ok(v.squealL > 0, 'a little of the other side is heard too');
});

test('no squeal on grass or gravel, a crunch instead; kerbs rumble at the stripe rate', () => {
  const dirt = tyreVoice([1.1, 1.1, 1.1, 1.1], [5, 5, 5, 5], [2, 2, 3, 3], 20);
  assert.equal(dirt.squealL + dirt.squealR, 0);
  assert.ok(dirt.dirt > 0.9);
  const kerb = tyreVoice([0.5, 0.5, 0.5, 0.5], [0, 0, 0, 0], [1, 0, 1, 0], 20);
  assert.ok(kerb.kerb > 0.5);
  assert.equal(kerb.kerbHz, 20);
});

test('a bigger slide drops the note and roughens it', () => {
  const small = tyreVoice([1.0, 1.0, 1.0, 1.0], [1, 1, 1, 1], road, 30);
  const big = tyreVoice([1.2, 1.2, 1.2, 1.2], [10, 10, 10, 10], road, 30);
  assert.ok(big.pitch < small.pitch);
  assert.ok(big.rough > small.rough);
});

test('wheelspin from a standstill squeals, but the near-limit warning needs speed', () => {
  assert.ok(squealOf(1.2, 6, 0, 0) > 0.8);
  assert.equal(squealOf(0.97, 0.1, 0, 0), 0);
});

test('the screen cue is faint near the limit, firm in a slide, and off when stopped', () => {
  const near = limitCue([1.0, 1.0, 0.8, 0.8], [0.5, 0.5, 0.2, 0.2], road, 30);
  const slide = limitCue([1.2, 1.2, 1.2, 1.2], [8, 8, 8, 8], road, 30);
  assert.ok(near > 0.1 && near < 0.5, String(near));
  assert.ok(slide > 0.9, String(slide));
  assert.equal(limitCue([1.2, 1.2, 1.2, 1.2], [8, 8, 8, 8], road, 0), 0);
});

test('nonsense numbers never make noise', () => {
  assert.equal(squealOf(NaN, 3, 0, 20), 0);
  const v = tyreVoice([NaN, NaN, NaN, NaN], [NaN, NaN, NaN, NaN], road, 20);
  assert.ok(Number.isFinite(v.pitch));
});

test('gear changes: up, down, and not neutral, reverse or a restart', () => {
  assert.equal(shiftOf(2, 3), 1);
  assert.equal(shiftOf(4, 3), -1);
  assert.equal(shiftOf(3, 3), 0);
  assert.equal(shiftOf(0, 1), 0);
  assert.equal(shiftOf(1, -1), 0);
  assert.equal(shiftOf(5, 1), 0);
});

test('cobbles drum and gravel crunches, asphalt adds nothing', () => {
  const calm = tyreVoice([1, 1, 1, 1], [0, 0, 0, 0], [0, 0, 0, 0], 20);
  assert.deepEqual(roadVoice(calm, 0, 20), calm);
  const cob = roadVoice(calm, 4, 20);
  assert.ok(cob.kerb > 0.4 && cob.kerbHz > 30);
  assert.ok(roadVoice(calm, 3, 20).dirt > 0.5);
  // Parked, the surface is silent.
  assert.equal(roadVoice(tyreVoice([1, 1, 1, 1], [0, 0, 0, 0], [0, 0, 0, 0], 0), 4, 0).kerb, 0);
});
