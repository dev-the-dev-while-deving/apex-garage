import { test } from 'node:test';
import assert from 'node:assert/strict';
import { loadObject, loadArray, loadNumber, loadString, saveValue, type StorageLike } from '../src/storage.ts';
import { snapshot, merge, apply, type Store } from '../src/sync.ts';

function mem(init: Record<string, string> = {}): StorageLike & Store & { data: Record<string, string> } {
  const data = { ...init };
  return {
    data,
    getItem: (k) => (k in data ? data[k] : null),
    setItem: (k, v) => { data[k] = v; },
    get: (k) => (k in data ? data[k] : null),
    set: (k, v) => { data[k] = v; },
    keys: () => Object.keys(data),
  };
}

test('loadObject merges saved fields over fallback without mutating fallback and rejects non-objects', () => {
  const s = mem({
    ok: JSON.stringify({ b: 9, c: 'hi' }),
    arr: JSON.stringify([1, 2, 3]),
    num: '42',
    str: '"hello"',
    nil: 'null',
    bad: '{broken',
  });
  const fallback = { a: 1, b: 2 };
  assert.deepEqual(loadObject('ok', fallback, s), { a: 1, b: 9, c: 'hi' });
  assert.deepEqual(fallback, { a: 1, b: 2 });
  assert.deepEqual(loadObject('arr', fallback, s), { a: 1, b: 2 });
  assert.deepEqual(loadObject('num', fallback, s), { a: 1, b: 2 });
  assert.deepEqual(loadObject('str', fallback, s), { a: 1, b: 2 });
  assert.deepEqual(loadObject('nil', fallback, s), { a: 1, b: 2 });
  assert.deepEqual(loadObject('bad', fallback, s), { a: 1, b: 2 });
  assert.deepEqual(loadObject('missing', fallback, s), { a: 1, b: 2 });
});

test('loadArray preserves apex.friends arrays and rejects corrupted objects from old storage bug', () => {
  const s = mem({
    corrupted: '{}',
    num: '123',
    bad: '[unclosed',
  });
  const list = [{ code: 'ABCDEFGH', name: 'Ana' }, { code: '12345678', name: 'Bo' }];
  saveValue('apex.friends', list, s);
  assert.deepEqual(loadArray('apex.friends', [], s), list);
  assert.deepEqual(loadArray('corrupted', [], s), []);
  assert.deepEqual(loadArray('num', [], s), []);
  assert.deepEqual(loadArray('bad', [], s), []);
  assert.deepEqual(loadArray('missing', [], s), []);
});

test('loadNumber preserves apex.endless.best and apex.qlevel and rejects {} / NaN / strings', () => {
  const s = mem({
    corrupted: '{}',
    str: '"500"',
    bool: 'true',
    nil: 'null',
    empty: '   ',
    bad: 'NaN',
  });
  saveValue('apex.endless.best', 18420.5, s);
  saveValue('apex.qlevel', 2, s);
  saveValue('zero', 0, s);
  assert.equal(loadNumber('apex.endless.best', 0, s), 18420.5);
  assert.equal(loadNumber('apex.qlevel', 0, s), 2);
  assert.equal(loadNumber('zero', 5, s), 0);
  assert.equal(loadNumber('corrupted', 0, s), 0);
  assert.equal(loadNumber('str', 0, s), 0);
  assert.equal(loadNumber('bool', 0, s), 0);
  assert.equal(loadNumber('nil', 0, s), 0);
  assert.equal(loadNumber('empty', 0, s), 0);
  assert.equal(loadNumber('bad', 0, s), 0);
  assert.equal(loadNumber('missing', 7, s), 7);
});

test('loadString reads raw strings and JSON-encoded strings for backwards compatibility', () => {
  const s = mem({
    rawNick: 'Driver1',
    numericNick: '12345',
    jsonNick: JSON.stringify('Driver2'),
    jsonEscaped: JSON.stringify('He said "go"'),
    jsonEmpty: '""',
    rawStyle: '{"name":"Arcade","pixel_size":2}',
    rawUnclosedQuote: '"notjson',
  });
  saveValue('apex.nick', 'Alex', s);
  saveValue('apex.track', 'hill-loop', s);
  assert.equal(loadString('apex.nick', '', s), 'Alex');
  assert.equal(s.data['apex.nick'], 'Alex');
  assert.equal(loadString('apex.track', '', s), 'hill-loop');
  assert.equal(loadString('rawNick', '', s), 'Driver1');
  assert.equal(loadString('numericNick', '', s), '12345');
  assert.equal(loadString('jsonNick', '', s), 'Driver2');
  assert.equal(loadString('jsonEscaped', '', s), 'He said "go"');
  assert.equal(loadString('jsonEmpty', 'fallback', s), '');
  assert.equal(loadString('rawStyle', '', s), '{"name":"Arcade","pixel_size":2}');
  assert.equal(loadString('rawUnclosedQuote', '', s), '"notjson');
  assert.equal(loadString('missing', 'default', s), 'default');
});

test('storage helpers survive restricted or throwing localStorage', () => {
  const broken: StorageLike = {
    getItem() { throw new Error('SecurityError'); },
    setItem() { throw new Error('QuotaExceededError'); },
  };
  assert.doesNotThrow(() => saveValue('apex.nick', 'Alex', broken));
  assert.doesNotThrow(() => saveValue('apex.nick', undefined, broken));
  assert.deepEqual(loadObject('a', { x: 1 }, broken), { x: 1 });
  assert.deepEqual(loadArray('b', [1], broken), [1]);
  assert.equal(loadNumber('c', 9, broken), 9);
  assert.equal(loadString('d', 'ok', broken), 'ok');
  assert.equal(loadString('d', 'ok', null), 'ok');
});

test('storage helpers stay 100% compatible with sync.ts snapshot, merge, and apply', () => {
  const devA = mem();
  saveValue('apex.friends', [{ code: 'AAAA2222', name: 'Ana' }], devA);
  saveValue('apex.endless.best', 4200, devA);
  saveValue('apex.nick', 'Alex', devA);
  saveValue('apex.track', 'hill-loop', devA);
  saveValue('apex.settings', { mph: true, volume: 0.5 }, devA);

  const devB = mem();
  saveValue('apex.friends', [{ code: 'BBBB3333', name: 'Bo' }], devB);
  saveValue('apex.endless.best', 9150, devB);
  saveValue('apex.nick', 'AlexOld', devB);
  saveValue('apex.track', 'test-loop', devB);

  const merged = merge(snapshot(devA), snapshot(devB));
  const out = mem();
  apply(out, merged);

  assert.equal(loadNumber('apex.endless.best', 0, out), 9150);
  assert.equal(loadString('apex.nick', '', out), 'Alex');
  assert.equal(loadString('apex.track', '', out), 'hill-loop');
  assert.deepEqual(loadObject('apex.settings', { mph: false, volume: 0.8 }, out), { mph: true, volume: 0.5 });
  const mergedFriends = loadArray<{ code: string; name: string }>('apex.friends', [], out);
  assert.deepEqual(mergedFriends.map((f) => f.code).sort(), ['AAAA2222', 'BBBB3333']);
});
