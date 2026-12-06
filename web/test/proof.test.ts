import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { figuresOf, realFor, verdict, goalLine, shortName } from '../src/proof.ts';

const mx5 = readFileSync(new URL('../../vehicles/mx5-nd2.json', import.meta.url), 'utf8');

test('the MX-5 file carries its published 0-100 and quarter mile', () => {
  const f = figuresOf(mx5);
  assert.equal(realFor('0-100', f)?.v, 6.5);
  assert.ok(realFor('quarter', f));
  assert.equal(realFor('100-0', f), null);
  assert.equal(goalLine(f, 'MX-5'), 'THE REAL MX-5 DOES 0-100 IN 6.5 S');
});

test('a file without figures, or that does not parse, has none', () => {
  assert.deepEqual(figuresOf('{}'), []);
  assert.deepEqual(figuresOf('not json'), []);
  assert.equal(goalLine([], 'X'), 'SEE HOW QUICK IT REALLY IS');
});

test('the verdict says how close the time is', () => {
  assert.deepEqual(verdict(6.55, 6.5), { text: 'WITHIN 1% OF THE REAL CAR', close: true });
  assert.deepEqual(verdict(7.15, 6.5), { text: '10% SLOWER THAN THE REAL CAR', close: false });
  assert.deepEqual(verdict(6.0, 6.5), { text: '8% QUICKER THAN THE REAL CAR', close: false });
});

test('short names fit on one line', () => {
  assert.equal(shortName('Mazda MX-5 (ND2) 2.0 Sport, 6-speed manual'), 'Mazda MX-5 2.0 Sport');
  assert.equal(shortName('Hot hatch 2.0 turbo (Golf GTI Mk8 specs)'), 'Golf GTI Mk8');
  assert.equal(shortName('Formula car (2022-2025 F1 regulations)'), 'Formula car');
});
