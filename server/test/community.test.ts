import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  parseToken, sameText, cleanName, Limiter, hubScore, voteRefusal, hubQuery, cleanPayload, buildFingerprint,
  sha256Hex, VOTE_AFTER_MS,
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
