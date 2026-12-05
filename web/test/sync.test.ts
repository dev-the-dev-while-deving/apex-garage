import { test } from 'node:test';
import assert from 'node:assert/strict';
import { snapshot, merge, plan, apply, fingerprint, type Store, type Snapshot } from '../src/sync.ts';

function memory(init: Record<string, string> = {}): Store & { data: Record<string, string> } {
  const data = { ...init };
  return { data, get: (k) => data[k] ?? null, set: (k, v) => { data[k] = v; }, keys: () => Object.keys(data) };
}

const snap = (keys: Record<string, string>): Snapshot => ({ v: 1, keys });

test('only game keys travel, not the player id or caches', () => {
  const s = snapshot(memory({ 'apex.paint': '{}', 'apex.pid': 'x', 'apex.learned': '{}', 'apex.ghost.b1.fun': '{"time":50}', other: '1' }));
  assert.deepEqual(Object.keys(s.keys).sort(), ['apex.ghost.b1.fun', 'apex.paint']);
});

test('collections and tracks are put together, the newer copy of each kept', () => {
  const mine = snap({ 'apex.collection': JSON.stringify([{ id: 'a', at: 5, name: 'MINE A' }, { id: 'b', at: 1 }]) });
  const theirs = snap({ 'apex.collection': JSON.stringify([{ id: 'a', at: 9, name: 'THEIR A' }, { id: 'c', at: 2 }]) });
  const out = JSON.parse(merge(mine, theirs).keys['apex.collection']) as { id: string; name?: string }[];
  assert.deepEqual(out.map((x) => x.id).sort(), ['a', 'b', 'c']);
  assert.equal(out.find((x) => x.id === 'a')!.name, 'THEIR A');
});

test('the faster ghost and the longer endless run are kept; settings follow this device', () => {
  const mine = snap({ 'apex.ghost.b.fun': '{"time":61}', 'apex.endless.best': '1200', 'apex.settings': '{"fov":1}' });
  const theirs = snap({ 'apex.ghost.b.fun': '{"time":60}', 'apex.endless.best': '900', 'apex.settings': '{"fov":2}', 'apex.car': '"f1"' });
  const m = merge(mine, theirs).keys;
  assert.equal(m['apex.ghost.b.fun'], '{"time":60}');
  assert.equal(m['apex.endless.best'], '1200');
  assert.equal(m['apex.settings'], '{"fov":1}');
  assert.equal(m['apex.car'], '"f1"');
});

test('imported parts from both devices', () => {
  const m = merge(snap({ 'apex.parts': '{"p1":"a"}' }), snap({ 'apex.parts': '{"p2":"b"}' })).keys;
  assert.deepEqual(JSON.parse(m['apex.parts']), { p1: 'a', p2: 'b' });
});

test('the plan: take, send, merge or nothing', () => {
  const local = snap({ 'apex.car': '"a"' });
  const base = fingerprint(local);
  assert.equal(plan(local, null, '', 0, 0), 'send');
  assert.equal(plan(local, snap({}), base, 3, 3), 'none');
  assert.equal(plan(snap({ 'apex.car': '"b"' }), snap({}), base, 3, 3), 'send');
  assert.equal(plan(local, snap({}), base, 4, 3), 'take');
  assert.equal(plan(snap({ 'apex.car': '"b"' }), snap({}), base, 4, 3), 'merge');
});

test('applying a save writes only game keys and says whether anything changed', () => {
  const s = memory({ 'apex.car': '"a"' });
  assert.equal(apply(s, snap({ 'apex.car': '"a"' })), false);
  assert.equal(apply(s, snap({ 'apex.car': '"b"', 'apex.pid': 'evil' })), true);
  assert.equal(s.data['apex.car'], '"b"');
  assert.equal(s.data['apex.pid'], undefined);
});
