import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  parseToken, sameText, cleanName, Limiter, escapeLike, hubScore, voteRefusal, hubQuery, cleanPayload, buildFingerprint,
  sha256Hex, VOTE_AFTER_MS, cleanText, isRude, reportRefusal, MessageBudget, MAX_PART,
} from '../src/community.ts';

const id = 'a'.repeat(32);
const secret = 'b'.repeat(64);

test('tokens are an account id and a secret', () => {
  assert.deepEqual(parseToken(`${id}.${secret}`), { id, secret });
  assert.equal(parseToken(`${id}.${secret.slice(1)}`), null);
  assert.equal(parseToken(`${id.toUpperCase()}.${secret}`), null);
  assert.equal(parseToken(undefined), null);
});

test('secrets are hashed and compared safely', async () => {
  const h = await sha256Hex(secret);
  assert.equal(h.length, 64);
  assert.ok(sameText(h, await sha256Hex(secret)));
  assert.ok(!sameText(h, await sha256Hex('c'.repeat(64))));
  assert.ok(!sameText('ab', 'abc'));
});

test('names are cleaned', () => {
  assert.equal(cleanName('  Ayrton   <script>  '), 'Ayrton script');
  assert.equal(cleanName(''), 'DRIVER');
  assert.equal(cleanName('x'.repeat(40)).length, 16);
});

test('the limiter allows a number of hits per window', () => {
  const l = new Limiter();
  for (let i = 0; i < 3; i++) assert.ok(l.hit('k', 3, 1000, 0));
  assert.ok(!l.hit('k', 3, 1000, 500));
  assert.ok(l.hit('other', 3, 1000, 500));
  assert.ok(l.hit('k', 3, 1000, 1000));
});

test('limiter sweep preserves long-window keys when triggered by short-window calls', () => {
  const l = new Limiter();
  const dayMs = 86_400_000;
  assert.ok(l.hit('hub:1.2.3.4', 1, dayMs, 0));
  assert.equal(l.hit('hub:1.2.3.4', 1, dayMs, 1000), false);
  // Fill past the 10,000-entry sweep threshold with short-window keys, then trigger a sweep at t = 5,000.
  for (let i = 0; i < 10_005; i++) assert.ok(l.hit(`short:${i}`, 1, 1000, i < 10_000 ? 0 : 5000));
  // The 24-hour key must still be enforced after the short-window sweep!
  assert.equal(l.hit('hub:1.2.3.4', 1, dayMs, 5000), false);
  // Once its own window expires, it opens again.
  assert.equal(l.hit('hub:1.2.3.4', 1, dayMs, dayMs), true);
});

test('escapeLike escapes SQLite LIKE wildcards and backslashes', () => {
  assert.equal(escapeLike('MX5_100%\\GT'), 'MX5\\_100\\%\\\\GT');
  assert.equal(escapeLike('PLAIN'), 'PLAIN');
});

test('a few votes are pulled to the middle', () => {
  assert.equal(hubScore(0, 0), 3);
  // One 5-star vote ranks below twenty 4.5-star votes.
  assert.ok(hubScore(5, 1) < hubScore(90, 20));
  assert.ok(hubScore(100, 20) > hubScore(5, 1));
});

test('votes: not your own, not from a brand new account, 1 to 5 stars', () => {
  const now = 10 * VOTE_AFTER_MS;
  const old = { id, created: 0 };
  assert.equal(voteRefusal(old, 'someone', 4, now), null);
  assert.match(voteRefusal(old, id, 4, now)!, /own/);
  assert.match(voteRefusal({ id, created: now - 1000 }, 'someone', 4, now)!, /hour/);
  assert.match(voteRefusal(old, 'someone', 6, now)!, /1 to 5/);
  assert.match(voteRefusal(old, 'someone', 2.5, now)!, /1 to 5/);
});

test('hub queries are made safe', () => {
  const q = hubQuery(new URLSearchParams('sort=drop&class=Z&car=../x&q=<v8>&offset=-4'));
  assert.deepEqual(q, { sort: 'top', cls: '', car: '', q: 'V8', offset: 0 });
  assert.equal(hubQuery(new URLSearchParams('sort=new&class=S1')).cls, 'S1');
  assert.equal(hubQuery(new URLSearchParams('sort=efficient&class=C')).sort, 'efficient');
});

test('uploads keep only what a build is', async () => {
  const p = cleanPayload({
    name: 'Mine!', car: 'mx5', build: { engine: 'my-v6', 'x y': 'z' }, paint: { paint: 'blue', number: 7, evil: 1 },
    parts: { 'my-v6': '{}', other: '{}' }, extra: 'dropped',
  })!;
  assert.deepEqual(p.build, { engine: 'my-v6' });
  assert.deepEqual(Object.keys(p.parts), ['my-v6']);
  assert.equal(p.paint.paint, '#d92924');
  assert.equal(p.paint.number, 7);
  assert.equal('evil' in p.paint, false);
  assert.equal(p.name, 'MINE');
  assert.equal(cleanPayload({ build: {} }), null);
  // The same build with another name and paint is the same build.
  const q = cleanPayload({ ...p, name: 'other', paint: {} })!;
  assert.equal(await buildFingerprint(p), await buildFingerprint(q));
  const r = cleanPayload({ ...p, build: {} })!;
  assert.notEqual(await buildFingerprint(p), await buildFingerprint(r));
});

test('rude names are refused, ordinary ones kept', () => {
  for (const bad of ['FUCK', 'f u c k', 'Sh1tBox', 'B1TCH', 'ass', 'big dick', 'Hitler88', 'assHOLE', 'r4pe', 'cunty']) {
    assert.ok(isRude(bad), bad);
  }
  for (const ok of ['Scunthorpe', 'Class A', 'Mitsubishi Turbo', 'Grape Racer', 'Torpedo', 'Canal St', 'Sussex',
    'Dickens', 'Peacock', 'Cucumber', 'Assen', 'Essex GT', 'Therapeutic', 'Sky Speed', 'Spa-Francorchamps']) {
    assert.ok(!isRude(ok), ok);
  }
  assert.equal(cleanName('fuck you'), 'DRIVER');
  assert.equal(cleanName('fuck you', 'OLD NAME'), 'OLD NAME');
});

test('text other players see can carry no markup', () => {
  assert.equal(cleanText('<img src=x onerror=alert(1)>', 40, 'T'), 'img srcx onerroralert1');
  assert.equal(cleanText('"><script>', 40, 'T'), 'script');
  assert.equal(cleanText('', 40, 'Track'), 'Track');
  assert.equal(cleanText("Driver's (MX-5)", 40, 'T', "'+()"), "Driver's (MX-5)");
  assert.equal(cleanText('x'.repeat(500), 40, 'T').length, 40);
});

test('reports: not your own, not from a brand new account', () => {
  const now = 10 * VOTE_AFTER_MS;
  assert.ok(reportRefusal({ id, created: 0 }, id, now));
  assert.ok(reportRefusal({ id: 'c'.repeat(32), created: now - 1000 }, id, now));
  assert.equal(reportRefusal({ id: 'c'.repeat(32), created: 0 }, id, now), null);
});

test('shared builds with huge part files are refused', () => {
  const build = { car: 'mx5', build: { 'engine.turbo': 'my-turbo' }, parts: { 'my-turbo': 'x'.repeat(MAX_PART + 1) } };
  assert.equal(cleanPayload(build), null);
  build.parts['my-turbo'] = '{}';
  assert.ok(cleanPayload(build));
});

test('a connection that floods a room runs out of messages', () => {
  const b = new MessageBudget(60, 1000);
  for (let i = 0; i < 60; i++) assert.ok(b.take(1000 + i));
  assert.equal(b.take(1100), false);
  assert.ok(b.take(2100));
});
