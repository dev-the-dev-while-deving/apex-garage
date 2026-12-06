// The drag strip's timing, tree and friend links.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { slipOf, timeAt, at, treeAt, greenAt, encodeRun, decodeRun, trimPath, verdictOf, runSlip, QUARTER, FOOT, type Path } from '../src/drag.ts';

/// A steady 4 m/s² launch, sampled every 0.05 s past the quarter mile.
function launch(): Path {
  const p: Path = [];
  for (let t = 0; t < 16; t += 0.05) p.push([t, 2 * t * t, 4 * t * 3.6]);
  return p;
}

test('the slip times from a one-foot rollout and traps over the last 66 ft', () => {
  const s = slipOf(launch(), 0.2, 'quarter');
  const roll = Math.sqrt(FOOT / 2);
  assert.ok(Math.abs(s.quarter! - (Math.sqrt(QUARTER / 2) - roll)) < 0.01);
  assert.ok(Math.abs(s.sixty! - (Math.sqrt((60 * FOOT) / 2) - roll)) < 0.01);
  const ta = Math.sqrt((QUARTER - 66 * FOOT) / 2), tb = Math.sqrt(QUARTER / 2);
  assert.ok(Math.abs(s.trapKmh! - ((66 * FOOT) / (tb - ta)) * 3.6) < 0.5);
  assert.equal(s.total, s.rt + s.et!);
  assert.equal(s.redLight, false);
  assert.equal(slipOf(launch(), 0.2, 'eighth').quarter, null);
});

test('reaction plus ET decides it, and a red light always loses', () => {
  const p = launch();
  const quick = slipOf(p, 0.1, 'quarter'), slow = slipOf(p, 0.3, 'quarter');
  assert.equal(verdictOf(quick, slow).won, true);
  assert.match(verdictOf(slow, quick).text, /LOST BY 0\.200/);
  assert.equal(verdictOf(slipOf(p, 0.05, 'quarter', true), slow).won, false);
});

test('paths interpolate and keep rolling past the end', () => {
  const p: Path = [[0, 0, 0], [1, 10, 36], [2, 30, 36]];
  assert.equal(timeAt(p, 20), 1.5);
  assert.equal(timeAt(p, 31), null);
  assert.equal(at(p, 3).d, 40);
});

test('the tree runs prestage, stage, three ambers, green', () => {
  assert.equal(treeAt(0.1, 1), 'prestage');
  assert.equal(treeAt(1.0, 1), 'stage');
  assert.equal(treeAt(1.7, 1), 'amber1');
  assert.equal(treeAt(2.65, 1), 'amber3');
  assert.equal(treeAt(greenAt(1), 1), 'green');
});

test('a friend link carries the run', () => {
  const run = { name: 'ALICE', car: 'MX-5', mode: 'fun', distance: 'quarter' as const, lead: 0.123, path: trimPath(launch(), 'quarter') };
  const back = decodeRun(encodeRun(run))!;
  assert.equal(back.name, 'ALICE');
  assert.equal(back.lead, 0.123);
  assert.ok(Math.abs(runSlip(back).et! - runSlip(run).et!) < 0.002);
  assert.ok(Math.abs(runSlip(back).rt - (0.123 + Math.sqrt(FOOT / 2))) < 0.01);
  assert.equal(decodeRun('nonsense'), null);
  assert.ok(encodeRun(run).length < 4000);
});

test('a trimmed run still reaches the line, however finely it was sampled', () => {
  const fine: Path = [];
  for (let t = -0.5; t < 15; t += 0.016) fine.push([t, t > 0 ? 2 * t * t : 0, 0]);
  const cut = fine.filter((p) => p[1] < QUARTER + 0.5);
  const run = { name: 'YOU', car: '', mode: 'fun', distance: 'quarter' as const, lead: 0, path: trimPath(cut, 'quarter') };
  assert.ok(timeAt(run.path, QUARTER) !== null);
  assert.ok(decodeRun(encodeRun(run)));
});
