import { test } from 'node:test';
import assert from 'node:assert/strict';
import { lookOf } from '../src/look.ts';

test('a joining car keeps its paint and livery', () => {
  const livery = JSON.stringify({ pattern: 'twin_stripes', stripe: [1, 1, 1], width: 0.16, number: 7, roundel: [1, 1, 1] });
  assert.deepEqual(lookOf({ paint: [0.1, 0.2, 0.3], livery }), { paint: [0.1, 0.2, 0.3], livery });
});

test('a bad look falls back to plain red, and paint is kept in range', () => {
  assert.deepEqual(lookOf(undefined), { paint: [0.85, 0.16, 0.14], livery: '' });
  assert.deepEqual(lookOf({ paint: [2, -1, 'x'], livery: '{not json' }), { paint: [1, 0, 0], livery: '' });
  assert.equal(lookOf({ paint: [0, 0, 0], livery: 'x'.repeat(3000) }).livery, '');
});
