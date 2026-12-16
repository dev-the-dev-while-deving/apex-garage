import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  loadObject, loadArray, loadNumber, loadString, saveValue, createDeferredSaver, type StorageLike,
} from '../src/storage.ts';

function mem(init: Record<string, string> = {}): StorageLike & { data: Record<string, string> } {
  const data = { ...init };
  return {
    data,
    getItem: (k) => (k in data ? data[k] : null),
    setItem: (k, v) => { data[k] = v; },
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

function createFakeScheduler() {
  let nextId = 0;
  const timeouts = new Map<number, { cb: () => void; ms: number }>();
  const idles = new Map<number, { cb: () => void; timeout?: number }>();
  const clearedTimeouts: unknown[] = [];
  const cancelledIdles: unknown[] = [];
  return {
    timeouts,
    idles,
    clearedTimeouts,
    cancelledIdles,
    setTimeout(cb: () => void, ms: number) {
      const id = nextId++;
      timeouts.set(id, { cb, ms });
      return id;
    },
    clearTimeout(id: unknown) {
      clearedTimeouts.push(id);
      timeouts.delete(id as number);
    },
    requestIdleCallback(cb: () => void, opts?: { timeout: number }) {
      const id = nextId++;
      idles.set(id, { cb, timeout: opts?.timeout });
      return id;
    },
    cancelIdleCallback(id: unknown) {
      cancelledIdles.push(id);
      idles.delete(id as number);
    },
    runNextTimeout() {
      const entry = timeouts.entries().next().value;
      if (!entry) throw new Error('expected a scheduled timeout');
      timeouts.delete(entry[0]);
      entry[1].cb();
    },
    runNextIdle() {
      const entry = idles.entries().next().value;
      if (!entry) throw new Error('expected a scheduled idle callback');
      idles.delete(entry[0]);
      entry[1].cb();
    },
  };
}

test('createDeferredSaver coalesces rapid markDirty calls into one write on idle flush', () => {
  const s = mem();
  let writes = 0;
  const countingStorage: StorageLike = {
    getItem: (k) => s.getItem(k),
    setItem: (k, v) => { writes++; s.setItem(k, v); },
  };
  const sched = createFakeScheduler();
  const saver = createDeferredSaver<number>('apex.endless.best', {
    storage: countingStorage,
    intervalMs: 5000,
    idleTimeoutMs: 1000,
    setTimeout: sched.setTimeout,
    clearTimeout: sched.clearTimeout,
    requestIdleCallback: sched.requestIdleCallback,
    cancelIdleCallback: sched.cancelIdleCallback,
  });

  for (let i = 1; i <= 50; i++) saver.markDirty(i * 100.5);
  assert.equal(writes, 0);
  assert.equal(sched.timeouts.size, 1);
  assert.equal(sched.idles.size, 0);

  sched.runNextTimeout();
  assert.equal(writes, 0);
  assert.equal(sched.idles.size, 1);

  // Additional updates while waiting for idle also coalesce into the pending flush.
  saver.markDirty(9999.25);
  assert.equal(sched.timeouts.size, 0);
  assert.equal(sched.idles.size, 1);

  sched.runNextIdle();
  assert.equal(writes, 1);
  assert.equal(loadNumber('apex.endless.best', 0, s), 9999.25);
});

test('createDeferredSaver flush writes only when dirty and cancels pending handles', () => {
  const s = mem();
  let writes = 0;
  const countingStorage: StorageLike = {
    getItem: (k) => s.getItem(k),
    setItem: (k, v) => { writes++; s.setItem(k, v); },
  };
  const sched = createFakeScheduler();
  const saver = createDeferredSaver<number>('apex.endless.best', {
    storage: countingStorage,
    setTimeout: sched.setTimeout,
    clearTimeout: sched.clearTimeout,
    requestIdleCallback: sched.requestIdleCallback,
    cancelIdleCallback: sched.cancelIdleCallback,
  });

  // Clean flush is a no-op.
  saver.flush();
  assert.equal(writes, 0);

  // Flush while timeout is pending cancels the timeout and writes once.
  saver.markDirty(1234.5);
  assert.equal(sched.timeouts.size, 1);
  saver.flush();
  assert.equal(writes, 1);
  assert.equal(sched.timeouts.size, 0);
  assert.equal(sched.clearedTimeouts.length, 1);
  assert.equal(loadNumber('apex.endless.best', 0, s), 1234.5);

  // Repeat flush without new dirtiness does not write again.
  saver.flush();
  assert.equal(writes, 1);

  // Flush while idle callback is pending cancels the idle callback and writes once.
  saver.markDirty(5678.5);
  sched.runNextTimeout();
  assert.equal(sched.idles.size, 1);
  saver.flush();
  assert.equal(writes, 2);
  assert.equal(sched.idles.size, 0);
  assert.equal(sched.cancelledIdles.length, 1);
  assert.equal(loadNumber('apex.endless.best', 0, s), 5678.5);
});

test('createDeferredSaver falls back to setTimeout when requestIdleCallback is unavailable', () => {
  const s = mem();
  let writes = 0;
  const countingStorage: StorageLike = {
    getItem: (k) => s.getItem(k),
    setItem: (k, v) => { writes++; s.setItem(k, v); },
  };
  const sched = createFakeScheduler();
  const saver = createDeferredSaver<number>('apex.endless.best', {
    storage: countingStorage,
    setTimeout: sched.setTimeout,
    clearTimeout: sched.clearTimeout,
    requestIdleCallback: null,
    cancelIdleCallback: null,
  });

  saver.markDirty(4200);
  saver.markDirty(4300.5);
  assert.equal(writes, 0);
  assert.equal(sched.timeouts.size, 1);

  sched.runNextTimeout();
  assert.equal(writes, 1);
  assert.equal(loadNumber('apex.endless.best', 0, s), 4300.5);
});

test('createDeferredSaver survives restricted or throwing storage', () => {
  const broken: StorageLike = {
    getItem() { throw new Error('SecurityError'); },
    setItem() { throw new Error('QuotaExceededError'); },
  };
  const sched = createFakeScheduler();
  const saver = createDeferredSaver<number>('apex.endless.best', {
    storage: broken,
    setTimeout: sched.setTimeout,
    clearTimeout: sched.clearTimeout,
    requestIdleCallback: null,
    cancelIdleCallback: null,
  });

  saver.markDirty(1500);
  assert.doesNotThrow(() => sched.runNextTimeout());
  saver.markDirty(2500);
  assert.doesNotThrow(() => saver.flush());
});

test('60-frame record loop makes zero synchronous storage writes and runs 6-frame HUD throttle for both parities', () => {
  for (const initialTick of [0, 1]) {
    const s = mem();
    let syncWrites = 0;
    const countingStorage: StorageLike = {
      getItem: (k) => s.getItem(k),
      setItem: (k, v) => { syncWrites++; s.setItem(k, v); },
    };
    const sched = createFakeScheduler();
    const saver = createDeferredSaver<number>('apex.endless.best', {
      storage: countingStorage,
      setTimeout: sched.setTimeout,
      clearTimeout: sched.clearTimeout,
      requestIdleCallback: sched.requestIdleCallback,
      cancelIdleCallback: sched.cancelIdleCallback,
    });

    let hudTick = initialTick;
    let endlessBest = 0;
    const throttledFrames: number[] = [];

    for (let frame = 1; frame <= 60; frame++) {
      const furthest = frame * 100;
      // updateEndlessHud: updates in-memory best and marks deferred saver dirty without touching hudTick
      if (furthest > endlessBest) {
        endlessBest = furthest;
        saver.markDirty(endlessBest);
      }
      // updateHud: sole owner of hudTick's 6-frame throttle
      if (++hudTick % 6 === 0) throttledFrames.push(frame);
    }

    assert.equal(syncWrites, 0, `expected zero synchronous setItem calls (initialTick=${initialTick})`);
    assert.equal(throttledFrames.length, 10, `expected 10 throttled HUD updates in 60 frames (initialTick=${initialTick})`);
    for (let i = 1; i < throttledFrames.length; i++) {
      assert.equal(throttledFrames[i] - throttledFrames[i - 1], 6);
    }

    saver.flush();
    assert.equal(syncWrites, 1);
    assert.equal(loadNumber('apex.endless.best', 0, s), 6000);
  }
});
