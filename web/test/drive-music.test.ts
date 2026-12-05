import { test } from 'node:test';
import assert from 'node:assert/strict';
import { MOODS, notesAt, intensityFor, degree } from '../src/drive-music.ts';

const bar = (m: number, i: number, seed = 7) =>
Array.from({ length: 64 }, (_, s) => notesAt(s, MOODS[m], i, seed)).flat();

test('endless music: has a mood for every biome', () => {
  assert.deepEqual(MOODS.map((m) => m.name), ['meadow', 'forest', 'desert', 'alpine', 'ghat', 'pass', 'canyon']);
});

test('endless music: adds layers as the car speeds up', () => {
  const voices = (i: number) => new Set(bar(0, i).map((n) => n.voice));
  assert.deepEqual([...voices(0)], ['pad']);
  assert.ok(voices(0.4).has('bass') && voices(0.4).has('kick'));
  assert.ok(!(voices(0.4).has('lead')));
  assert.ok(voices(0.7).has('lead'));
  assert.ok(voices(1).has('arp'));
  assert.equal(intensityFor(20), 0);
  assert.equal(intensityFor(250), 1);
});

test('endless music: plays in key: every pitched note is in the mood scale', () => {
  MOODS.forEach((m, k) => {
    const inKey = new Set(m.scale);
    for (const n of bar(k, 1)) {
      if (['kick', 'snare', 'hat', 'crash'].includes(n.voice)) continue;
      assert.ok(inKey.has((((n.midi - m.root) % 12) + 12) % 12), `${m.name} ${n.voice} ${n.midi}`);
    }
  });
});

test('endless music: ghats get a drone and tabla, others do not', () => {
  assert.ok(bar(4, 0.6).some((n) => n.voice === 'drone'));
  assert.ok(bar(4, 0.6).some((n) => n.voice === 'tom'));
  assert.ok(!(bar(0, 0.6).some((n) => n.voice === 'drone' || n.voice === 'tom')));
});

test('endless music: melodies differ between runs but repeat for the same seed', () => {
  const lead = (seed: number) => bar(0, 0.9, seed).filter((n) => n.voice === 'lead').map((n) => n.midi).join();
  assert.equal(lead(1), lead(1));
  assert.notEqual(lead(1), lead(2));
  assert.equal(degree(MOODS[0], 7), MOODS[0].root + 12);
});
