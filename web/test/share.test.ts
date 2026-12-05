import { test } from 'node:test';
import assert from 'node:assert/strict';
import { encodeShare, decodeShare, cleanShared } from '../src/share.ts';
import { DEFAULT_PAINT } from '../src/livery.ts';
import { classOf, classCap } from '../src/classes.ts';

const build = {
  name: 'Track day', car: 'mazda-mx5-nd2-sport-6mt',
  build: { engine: 'my-engine', 'tyre.rear': 'example-sticky-rear-tyres' },
  paint: { ...DEFAULT_PAINT, pattern: 'twin_stripes' as const, number: 7 },
  parts: { 'my-engine': '{"id":"my-engine"}', unused: '{"id":"unused"}' },
};

test('a build survives a share code', async () => {
  const code = await encodeShare(build);
  assert.match(code, /^APX1\.[A-Za-z0-9_-]+$/);
  const back = await decodeShare(code);
  assert.equal(back.name, 'TRACK DAY');
  assert.equal(back.car, build.car);
  assert.deepEqual(back.build, build.build);
  assert.equal(back.paint.number, 7);
  // Only part files the build uses travel with it.
  assert.deepEqual(Object.keys(back.parts), ['my-engine']);
});

test('a wrapped code still reads, a damaged one is refused', async () => {
  const code = await encodeShare(build);
  const wrapped = code.match(/.{1,40}/g)!.join('\n  ');
  assert.equal((await decodeShare(wrapped)).car, build.car);
  await assert.rejects(decodeShare('hello'), /not an Apex Garage/);
  await assert.rejects(decodeShare(code.slice(0, 30)), /damaged/);
});

test('a code that unpacks to something huge is refused', async () => {
  const big = { ...build, parts: { 'my-engine': 'x'.repeat(300_000) } };
  await assert.rejects(encodeShare(big), /too big/);
});

test('bad fields are dropped and paint is cleaned', () => {
  const b = cleanShared({ car: 'mx5', name: '<b>hi</b>', build: { 'engine': 'ok-id', 'bad slot!': 'x', aero: 5 }, paint: { paint: 'red', number: 500 } });
  assert.deepEqual(b.build, { engine: 'ok-id' });
  assert.equal(b.name, 'BHIB');
  assert.equal(b.paint.paint, DEFAULT_PAINT.paint);
  assert.equal(b.paint.number, null);
  assert.throws(() => cleanShared({ build: {} }), /no car/);
});

test('classes follow the index', () => {
  assert.equal(classOf(100), 'D');
  assert.equal(classOf(421), 'C');
  assert.equal(classOf(633), 'A');
  assert.equal(classOf(999), 'X');
  assert.equal(classCap('B'), 599);
  assert.equal(classCap('X'), 999);
});
