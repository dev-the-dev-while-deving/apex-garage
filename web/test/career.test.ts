import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  TIERS, ALL_EVENTS, MAX_STARS, cleanProgress, starsFor, record, totalStars, tierOpen, starsBefore, mergeProgress,
  classAllowed, eventSetup, emptyProgress, starText,
} from '../src/career.ts';
import { merge } from '../src/sync.ts';

test('every event has a unique id, a built-in track and a field to race', () => {
  const ids = new Set(ALL_EVENTS.map((e) => e.id));
  assert.equal(ids.size, ALL_EVENTS.length);
  for (const e of ALL_EVENTS) {
    assert.ok(['test-loop', 'hill-loop', 'proving-ground'].includes(e.track), e.id);
    assert.ok(e.opponents >= 1 && e.opponents <= 7 && e.laps >= 1, e.id);
    assert.ok(e.difficulty >= 0 && e.difficulty <= 1, e.id);
  }
  assert.equal(MAX_STARS, ALL_EVENTS.length * 3);
});

test('each tier can be opened with the stars the tiers before it offer', () => {
  let available = 0;
  let prevNeed = -1;
  for (const t of TIERS) {
    assert.ok(t.needStars <= available, `${t.id} needs ${t.needStars}, only ${available} on offer`);
    assert.ok(t.needStars > prevNeed, 'tiers open in order');
    prevNeed = t.needStars;
    available += t.events.length * 3;
  }
});

test('stars: a win 3, a podium 2, a finish 1, nothing for a DNF', () => {
  assert.equal(starsFor(1, true), 3);
  assert.equal(starsFor(3, true), 2);
  assert.equal(starsFor(8, true), 1);
  assert.equal(starsFor(2, false), 0);
  assert.equal(starsFor(null, true), 0);
  assert.equal(starText(2), '★★☆');
});

test('progress keeps the best result, and tiers open as stars come in', () => {
  const p = emptyProgress();
  assert.ok(tierOpen(p, TIERS[0]));
  assert.ok(!tierOpen(p, TIERS[1]));
  assert.ok(record(p, 'r1', 3));
  assert.ok(!record(p, 'r1', 1), 'a worse result changes nothing');
  assert.ok(!record(p, 'nope', 3), 'unknown events are ignored');
  record(p, 'r2', 2);
  assert.equal(totalStars(p), 5);
  assert.equal(starsBefore(p, TIERS[1]), 5);
  assert.ok(tierOpen(p, TIERS[1]));
  assert.ok(!tierOpen(p, TIERS[2]));
});

test('stored progress is cleaned, and two devices merge to the best of each', () => {
  assert.deepEqual(cleanProgress({ stars: { r1: 9, r2: -1, x: 3, r3: '2' } }), { stars: { r1: 3, r3: 2 } });
  assert.deepEqual(cleanProgress('junk'), { stars: {} });
  const m = mergeProgress({ stars: { r1: 1, r2: 3 } }, { stars: { r1: 3, c1: 2 } });
  assert.deepEqual(m.stars, { r1: 3, r2: 3, c1: 2 });
  const s = merge(
    { v: 1, keys: { 'apex.career': JSON.stringify({ stars: { r1: 1 } }) } },
    { v: 1, keys: { 'apex.career': JSON.stringify({ stars: { r1: 2, r2: 1 } }) } },
  );
  assert.deepEqual(JSON.parse(s.keys['apex.career']).stars, { r1: 2, r2: 1 });
});

test('class limits: a tier takes its own class and slower', () => {
  assert.ok(classAllowed('C', TIERS[0]));
  assert.ok(classAllowed('D', TIERS[0]));
  assert.ok(!classAllowed('B', TIERS[0]));
  assert.ok(classAllowed('X', TIERS[TIERS.length - 1]));
  assert.ok(!classAllowed('?', TIERS[0]));
  assert.deepEqual(eventSetup(TIERS[0].events[0]), { format: 'sprint', opponents: 5, difficulty: 0.25, laps: 2, grid: 'back' });
});
