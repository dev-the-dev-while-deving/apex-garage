// The sound worker: bakes the engine sound for a car (crates/web-sim/src/bake.rs) off the main thread and away
// from the physics, and keeps the last few bakes so swapping parts back and forth in the garage is instant.
// In: { id, vehicle } (vehicle file JSON; empty means the standard car). Out: { id, data } or { id, error }.
import init, { bake_engine_sound } from './pkg/apex_web_sim.js';

const ctx = self as unknown as DedicatedWorkerGlobalScope;
let ready: Promise<unknown> | null = null;
const cache = new Map<string, Float32Array>();

ctx.onmessage = async (e: MessageEvent<{ id: number; vehicle: string }>) => {
  const { id, vehicle } = e.data;
  try {
    if (!ready) {
      ready = init({ module_or_path: new URL('./pkg/apex_web_sim_bg.wasm', ctx.location.href) }).catch((err) => {
        ready = null;
        throw err;
      });
    }
    await ready;
    let data = cache.get(vehicle);
    if (!data) {
      data = bake_engine_sound(vehicle);
      cache.set(vehicle, data);
      if (cache.size > 4) cache.delete(cache.keys().next().value as string);
    }
    const copy = data.slice();
    ctx.postMessage({ id, data: copy }, [copy.buffer]);
  } catch (err) {
    ctx.postMessage({ id, error: err instanceof Error ? err.message : String(err) });
  }
};
