import { test } from 'node:test';
import assert from 'node:assert/strict';
import { runCardStats, routeLine } from '../src/run-card.ts';

test('run card numbers', () => {
  const s = runCardStats({ night: 2, km: 41.26, kmh: 98.6, nearMisses: 7, bestStreak: 4, regions: [], moments: [], code: 'ABC-DEFG', link: '', date: '', daily: false });
  assert.deepEqual(s, [['DISTANCE', '41.3 KM'], ['AVERAGE', '99 KM/H'], ['NEAR MISSES', '7'], ['BEST STREAK', '4']]);
});

test('route line drops repeats and cuts long routes', () => {
  assert.equal(routeLine(['CITY', 'CITY', 'FOREST']), 'CITY › FOREST');
  assert.equal(routeLine(['A', 'B', 'C', 'D', 'E', 'F', 'G'], 5), 'A › B › C › D › E › +2');
});
