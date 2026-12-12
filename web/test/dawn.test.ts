import { test } from 'node:test';
import assert from 'node:assert/strict';
import { booksFromState, whereItWent, dawnCard, judge, pickTopic, readMemory, topicShare, type NightBooks } from '../src/dawn.ts';

const night: NightBooks = { fuel: 400, crank: 120, drag: 60, rolling: 8, brakes: 30, tyres: 10, drivetrain: 6, engineBraking: 3, other: 1, km: 90 };

test('the books come out of the physics state at 68', () => {
  const s = new Float32Array(81);
  [400, 120, 60, 8, 30, 10, 6, 3, 1, 90, 2, 3].forEach((v, i) => { s[68 + i] = v; });
  assert.deepEqual(booksFromState(s), { ...night, harvest: 2, electric: 3 });
});

test('where the energy went adds up to the whole, biggest first', () => {
  const slices = whereItWent(night);
  assert.equal(slices[0].key, 'engine');
  assert.ok(Math.abs(slices.reduce((t, s) => t + s.share, 0) - 1) < 1e-9);
  assert.ok(slices.some((s) => s.key === 'kept'), '2 MJ still in the car');
  assert.deepEqual(whereItWent({ ...night, fuel: 0, crank: 0, drag: 0, rolling: 0, brakes: 0, tyres: 0, drivetrain: 0, engineBraking: 0, other: 0 }), []);
});

test('the first night is about the biggest loss a driver can change', () => {
  const card = dawnCard(night, 12, 25, 1, null);
  assert.equal(card.lesson.topic, 'drag');
  assert.equal(card.judgement, null);
  assert.ok(card.lesson.fact.includes('50%'));
  assert.ok(Math.abs(card.kmh - 216) < 1e-9);
  assert.deepEqual(card.memory, { topic: 'drag', share: 0.5, kmh: 216 });
});

test('the same experiment comes back until it works, then the next topic', () => {
  const last = { topic: 'drag' as const, share: 0.5, kmh: 216 };
  assert.equal(pickTopic(night, last, false), 'drag');
  assert.equal(pickTopic(night, last, true), 'brakes');
});

test('dawn judges the change and names its cost', () => {
  const last = { topic: 'brakes' as const, share: 0.3, kmh: 200 };
  assert.equal(judge(last, 0.29, 200).worked, false);
  const free = judge(last, 0.2, 199);
  assert.ok(free.worked && free.text.includes('no pace'));
  const costly = judge(last, 0.2, 180);
  assert.ok(costly.worked && costly.text.includes('10% slower') && costly.text.includes('trade-off'));
  const card = dawnCard({ ...night, brakes: 10 }, 12, 25, 2, last);
  assert.ok(card.judgement?.worked);
  assert.notEqual(card.lesson.topic, 'brakes');
  assert.ok(Math.abs(topicShare(night, 'tyres') - 10 / 120) < 1e-9);
});

test('a stored memory is checked before it is trusted', () => {
  assert.equal(readMemory(null), null);
  assert.equal(readMemory({ topic: 'paint', share: 1, kmh: 1 }), null);
  assert.deepEqual(readMemory({ topic: 'tyres', share: 0.1, kmh: 150 }), { topic: 'tyres', share: 0.1, kmh: 150 });
});

test('the hybrid line shows what the MGU-K caught and gave, and only for a hybrid', async () => {
  const { hybridLine } = await import('../src/dawn.ts');
  const base = booksFromState([100, 40, 15, 3, 6, 2, 1, 1, 0.5, 30], 0);
  assert.equal(hybridLine(base), '');
  const line = hybridLine({ ...base, harvest: 2, electric: 3 });
  assert.match(line, /caught 2\.0 MJ/);
  assert.match(line, /25%/);
  assert.match(line, /gave 3\.0 MJ/);
});
