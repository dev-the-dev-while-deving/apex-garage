import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runBoot } from '../src/boot.ts';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (err: Error) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

test('startup initiates worker creation and car loading before Game.create settles', async () => {
  const renderer = deferred<{ set_vehicle: (v: string) => void }>();
  const car = deferred<string>();
  const events: string[] = [];
  let appliedVehicle: string | null = null;

  const bootPromise = runBoot({
    initRenderer: () => {
      events.push('initRenderer');
      return renderer.promise;
    },
    startWorkers: () => {
      events.push('startWorkers');
    },
    loadCar: () => {
      events.push('loadCar');
      return car.promise;
    },
    applyVehicle: (g, v) => {
      events.push('applyVehicle');
      g.set_vehicle(v);
    },
    clearPending: () => {
      events.push('clearPending');
    },
  });

  // Worker creation and stock car request must both have started while Game.create is still pending.
  assert.deepEqual(events, ['initRenderer', 'startWorkers', 'loadCar']);

  // Resolving car before renderer must not apply the vehicle yet.
  car.resolve('{"id":"f1"}');
  await Promise.resolve();
  assert.deepEqual(events, ['initRenderer', 'startWorkers', 'loadCar']);
  assert.equal(appliedVehicle, null);

  // Once renderer settles too, applyVehicle runs with the resolved Game and vehicle JSON.
  renderer.resolve({ set_vehicle: (v) => { appliedVehicle = v; } });
  const result = await bootPromise;
  assert.deepEqual(events, ['initRenderer', 'startWorkers', 'loadCar', 'applyVehicle']);
  assert.equal(appliedVehicle, '{"id":"f1"}');
  assert.equal(result.vehicle, '{"id":"f1"}');
});

test('startup falls back cleanly to standard car when loadCar resolves empty', async () => {
  let applied = false;
  const result = await runBoot({
    initRenderer: async () => ({ id: 'game' }),
    startWorkers: () => {},
    loadCar: async () => '',
    applyVehicle: () => { applied = true; },
    clearPending: () => {},
  });
  assert.equal(applied, false);
  assert.equal(result.vehicle, '');
});

test('startup clears pending worker requests if renderer setup fails', async () => {
  const renderer = deferred<{ id: string }>();
  const car = deferred<string>();
  let clearedWith: Error | null = null;

  const bootPromise = runBoot({
    initRenderer: () => renderer.promise,
    startWorkers: () => {},
    loadCar: () => car.promise,
    applyVehicle: () => {},
    clearPending: (err) => {
      clearedWith = err;
      car.reject(err);
    },
  });

  renderer.reject(new Error('no WebGPU or WebGL2'));
  await assert.rejects(bootPromise, /no WebGPU or WebGL2/);
  assert.ok(clearedWith instanceof Error);
  assert.match(clearedWith.message, /no WebGPU or WebGL2/);
});

test('startup clears pending worker requests if physics worker fails', async () => {
  const renderer = deferred<{ id: string }>();
  const car = deferred<string>();
  let clearedWith: Error | null = null;

  const bootPromise = runBoot({
    initRenderer: () => renderer.promise,
    startWorkers: () => {},
    loadCar: () => car.promise,
    applyVehicle: () => {},
    clearPending: (err) => {
      clearedWith = err;
    },
  });

  car.reject(new Error('The physics worker stopped: load failed'));
  await assert.rejects(bootPromise, /physics worker stopped/);
  assert.ok(clearedWith instanceof Error);
  renderer.resolve({ id: 'late' });
});

test('index.html preloads physics assets and loads Google Fonts without blocking render', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.match(html, /rel="preload"[^>]*as="style"[^>]*fonts\.googleapis\.com/);
  assert.match(html, /<noscript><link[^>]*fonts\.googleapis\.com[^>]*rel="stylesheet"/);
  assert.match(html, /rel="modulepreload"[^>]*href="sim-worker\.js"/);
  assert.match(html, /rel="modulepreload"[^>]*href="pkg\/apex_web_sim\.js"/);
  assert.match(html, /rel="preload"[^>]*href="pkg\/apex_web_sim_bg\.wasm"[^>]*as="fetch"[^>]*type="application\/wasm"[^>]*crossorigin/);
});

test('sim-worker eagerly invokes ensureReady() at module evaluation and main.ts uses runBoot', () => {
  const simWorker = readFileSync(new URL('../src/sim-worker.ts', import.meta.url), 'utf8');
  assert.match(simWorker, /^void ensureReady\(\)/m);

  const mainTs = readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8');
  assert.match(mainTs, /await runBoot\(/);
});
