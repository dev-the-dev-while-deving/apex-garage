import { test } from 'node:test';
import assert from 'node:assert/strict';
import { notesAt } from '../src/menu-audio.ts';

test('the menu loop repeats every four bars and each bar opens on its chord', () => {
  for (let s = 0; s < 64; s++) assert.deepEqual(notesAt(s), notesAt(s + 64));
  const pads = [0, 16, 32, 48].map((s) => notesAt(s).filter((n) => n.voice === 'pad').map((n) => n.midi));
  assert.deepEqual(pads, [[57, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]]);
  assert.equal(notesAt(-1).length, notesAt(63).length);
});

test('the arpeggio sits out the first bar and stays in range', () => {
  for (let s = 0; s < 16; s++) assert.ok(!notesAt(s).some((n) => n.voice === 'arp'));
  const arp = Array.from({ length: 48 }, (_, i) => notesAt(16 + i)).flat().filter((n) => n.voice === 'arp');
  assert.ok(arp.length > 20);
  for (const n of arp) assert.ok(n.midi >= 60 && n.midi <= 88, String(n.midi));
});
