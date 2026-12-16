import { test } from 'node:test';
import assert from 'node:assert/strict';
import { GaragePerfCache, isPerfCancelled, setupCacheKey, type PerfSheet } from '../src/garage-perf.ts';

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

test('setupCacheKey is deterministic across entry order and ignores empty values', () => {
  const k1 = setupCacheKey('base-f1', { wing: 'f1-wing-low', tyres: 'f1-tyres-soft' });
  const k2 = setupCacheKey('base-f1', { tyres: 'f1-tyres-soft', wing: 'f1-wing-low', diff: '' });
  const k3 = setupCacheKey('base-other', { wing: 'f1-wing-low', tyres: 'f1-tyres-soft' });
  assert.equal(k1, k2);
  assert.notEqual(k1, k3);
  assert.equal(setupCacheKey('base-f1', {}), setupCacheKey('base-f1', { wing: '' }));
});

test('cache deduplicates concurrent in-flight and resolved baseline promises', async () => {
  const cache = new GaragePerfCache();
  let calls = 0;
  const d = deferred<PerfSheet>();
  const run = () => {
    calls += 1;
    return d.promise;
  };

  const p1 = cache.get('base-f1', {}, run);
  const p2 = cache.get('base-f1', { wing: '' }, run);
  assert.equal(p1, p2);
  assert.equal(calls, 1);

  d.resolve({ top_speed_kmh: 340 });
  assert.deepEqual(await p1, { top_speed_kmh: 340 });
  assert.deepEqual(await p2, { top_speed_kmh: 340 });

  const p3 = cache.get('base-f1', {}, run);
  assert.equal(calls, 1);
  assert.deepEqual(await p3, { top_speed_kmh: 340 });
});

test('failed promises are evicted so transient errors retry on next selection', async () => {
  const cache = new GaragePerfCache();
  let calls = 0;

  await assert.rejects(
    cache.get('base-f1', { wing: 'f1-wing-low' }, async () => {
      calls += 1;
      throw new Error('worker failed');
    }),
    /worker failed/,
  );
  assert.equal(cache.has('base-f1', { wing: 'f1-wing-low' }), false);

  const res = await cache.get('base-f1', { wing: 'f1-wing-low' }, async () => {
    calls += 1;
    return { top_speed_kmh: 350 };
  });
  assert.equal(calls, 2);
  assert.deepEqual(res, { top_speed_kmh: 350 });
});

test('latest-only coalescing runs at most one active and one latest pending perf call', async () => {
  const cache = new GaragePerfCache();
  const started: string[] = [];
  const gates = new Map<string, ReturnType<typeof deferred<PerfSheet>>>();
  const makeEval = (label: string) => () => {
    started.push(label);
    const d = deferred<PerfSheet>();
    gates.set(label, d);
    return d.promise;
  };

  const p0 = cache.get('base-f1', {}, makeEval('base'));
  const p1 = cache.get('base-f1', { wing: 'low' }, makeEval('low'));
  const p2 = cache.get('base-f1', { wing: 'high' }, makeEval('high'));
  const p3 = cache.get('base-f1', { tyres: 'soft' }, makeEval('soft'));
  const p4 = cache.get('base-f1', { gearing: 'short' }, makeEval('short'));

  // Only the first call is active; intermediate pending calls were superseded and evicted.
  assert.deepEqual(started, ['base']);
  await assert.rejects(p1, (e) => isPerfCancelled(e));
  await assert.rejects(p2, (e) => isPerfCancelled(e));
  await assert.rejects(p3, (e) => isPerfCancelled(e));
  assert.equal(cache.has('base-f1', { wing: 'low' }), false);
  assert.equal(cache.has('base-f1', { wing: 'high' }), false);
  assert.equal(cache.has('base-f1', { tyres: 'soft' }), false);

  // Completing base starts only the latest pending call ('short').
  gates.get('base')!.resolve({ top_speed_kmh: 330 });
  assert.deepEqual(await p0, { top_speed_kmh: 330 });
  assert.deepEqual(started, ['base', 'short']);

  gates.get('short')!.resolve({ top_speed_kmh: 315 });
  assert.deepEqual(await p4, { top_speed_kmh: 315 });
  assert.equal(started.length, 2);
});

test('opening garage, 4 rapid clicks, and returning to the first chip executes at most 2 perf calls', async () => {
  const cache = new GaragePerfCache();
  const started: string[] = [];
  const gates = new Map<string, ReturnType<typeof deferred<PerfSheet>>>();
  const makeEval = (label: string) => () => {
    started.push(label);
    const d = deferred<PerfSheet>();
    gates.set(label, d);
    return d.promise;
  };

  // Open garage (baseline finishes).
  const pBase = cache.get('base-f1', {}, makeEval('base'));
  gates.get('base')!.resolve({ top_speed_kmh: 330 });
  await pBase;

  // Click 4 chips rapidly while chip 1 is active, then return to chip 1.
  const p1 = cache.get('base-f1', { wing: 'low' }, makeEval('low'));
  const p2 = cache.get('base-f1', { wing: 'high' }, makeEval('high'));
  const p3 = cache.get('base-f1', { tyres: 'soft' }, makeEval('soft'));
  const p4 = cache.get('base-f1', { gearing: 'short' }, makeEval('short'));

  // Returning to chip 1 cancels the pending chip 4 and reuses the in-flight chip 1 promise.
  cache.cancelPending();
  const pBackTo1 = cache.get('base-f1', { wing: 'low' }, makeEval('low-dup'));
  assert.equal(pBackTo1, p1);

  await assert.rejects(p2, (e) => isPerfCancelled(e));
  await assert.rejects(p3, (e) => isPerfCancelled(e));
  await assert.rejects(p4, (e) => isPerfCancelled(e));

  gates.get('low')!.resolve({ top_speed_kmh: 345 });
  assert.deepEqual(await pBackTo1, { top_speed_kmh: 345 });
  assert.deepEqual(started, ['base', 'low']);
});

test('cancelPending discards queued request so driving does not wait on stale clicks', async () => {
  const cache = new GaragePerfCache();
  const started: string[] = [];
  const gates = new Map<string, ReturnType<typeof deferred<PerfSheet>>>();
  const makeEval = (label: string) => () => {
    started.push(label);
    const d = deferred<PerfSheet>();
    gates.set(label, d);
    return d.promise;
  };

  const pActive = cache.get('base-f1', { wing: 'low' }, makeEval('low'));
  const pQueued = cache.get('base-f1', { wing: 'high' }, makeEval('high'));

  // Clicking Drive or Back discards the queued request.
  cache.cancelPending();
  await assert.rejects(pQueued, (e) => isPerfCancelled(e));
  assert.equal(cache.has('base-f1', { wing: 'high' }), false);

  gates.get('low')!.resolve({ top_speed_kmh: 345 });
  await pActive;
  assert.deepEqual(started, ['low']);
});

test('clear resets cache when baseVehicle changes', async () => {
  const cache = new GaragePerfCache();
  let calls = 0;
  await cache.get('base-v1', {}, async () => {
    calls += 1;
    return { top_speed_kmh: 330 };
  });
  cache.clear();
  assert.equal(cache.size, 0);
  await cache.get('base-v1', {}, async () => {
    calls += 1;
    return { top_speed_kmh: 335 };
  });
  assert.equal(calls, 2);
});
