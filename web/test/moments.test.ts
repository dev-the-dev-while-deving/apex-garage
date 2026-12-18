import { test } from 'node:test';
import assert from 'node:assert/strict';
import { momentAt, STRETCH_M } from '../src/moments.ts';
import { treeLayout } from '../src/tree.ts';

test('moments are rare, suit the land and sky, and are the same for the same world', () => {
  const count = (biome: number, sky: string) => {
    let n = 0;
    for (let i = 1; i <= 1000; i++) if (momentAt(42, i, biome, sky)) n++;
    return n;
  };
  assert.equal(momentAt(42, 0, 11, 'clear'), null, 'never in the first stretch');
  const meadow = count(0, 'clear');
  assert.ok(meadow > 200 && meadow < 360, `meadow ${meadow}`);
  assert.ok(count(11, 'clear') > meadow, 'the cold lands have the northern lights too');
  assert.equal(count(0, 'fog'), 0);
  for (let i = 1; i < 200; i++) {
    const m = momentAt(7, i, 7, 'clear');
    assert.ok(m === null || m === 'fireworks');
    assert.equal(m, momentAt(7, i, 7, 'clear'));
    const r = momentAt(7, i, 3, 'rain');
    assert.ok(r === null || r === 'lightning');
  }
  assert.ok(STRETCH_M >= 2000);
});

test('the dawn tree grows from dusk to dawn, with a stub for every road not taken', () => {
  const forks = [
    { biome: 3, other: 9, right: true },
    { biome: 5, other: 12, right: false },
    { biome: 7, other: 0, right: true },
    { biome: 1, other: 2, right: false },
    { biome: 13, other: 10, right: true },
  ];
  const { segments, labels } = treeLayout(0, forks, 560, 220);
  assert.equal(labels.length, forks.length);
  assert.equal(segments.filter((s) => !s.taken).length, forks.length);
  for (const s of segments) {
    for (const v of [s.y0, s.y1]) assert.ok(v >= 0 && v <= 220, `y ${v}`);
    for (const v of [s.x0, s.x1]) assert.ok(v >= 0 && v <= 560, `x ${v}`);
    assert.ok(s.y1 <= s.y0, 'every branch grows upwards');
  }
  assert.equal(segments[0].biome, 0);
  assert.equal(segments[segments.length - 1].biome, 13);
  assert.equal(treeLayout(4, [], 100, 100).segments.length, 1);
});
