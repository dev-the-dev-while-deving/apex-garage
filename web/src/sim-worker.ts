// The physics worker: runs the simulation on its own thread so drawing and the page never slow it down.
// Messages in: start (mode, optional vehicle JSON, and an endless road's seed), controls, wetness, pause, reset, fork,
// traffic, stop, and garage requests (the stock car files; the dawn garage's setup sheet, builds and figures).
// Messages out: ready, state (with the endless road's traffic), error, and garage answers (same id as the request).
import init, { SimCore, stock_cars_json, upgrades_json, build_vehicle_json, strip_performance_json } from './pkg/apex_web_sim.js';

type In =
  | { type: 'start'; mode: string; vehicle?: string; endless?: number; wetness?: number; traffic?: number }
  | { type: 'traffic'; density: number }
  | { type: 'controls'; throttle: number; brake: number; steer: number; handbrake: number; clutch: number; shiftUp: boolean; shiftDown: boolean }
  | { type: 'pause'; paused: boolean }
  | { type: 'wetness'; value: number }
  | { type: 'reset' }
  | { type: 'travel'; x: number; y: number }
  | { type: 'fork'; cell: number; right: boolean } // cell: the junction's id; right: its right-hand leg
  | { type: 'stop' }
  | { type: 'garage'; id: number; op: 'cars' | 'upgrades' | 'build' | 'perf'; a?: string; b?: string };

function garage(op: string, a = '', b = ''): string {
  if (op === 'cars') return stock_cars_json();
  // The dawn garage: the setup sheet that fits a car, a car built from its base file and upgrades, and the
  // before/after figures.
  if (op === 'upgrades') return upgrades_json(a);
  if (op === 'build') return build_vehicle_json(a, b);
  if (op === 'perf') return strip_performance_json(a);
  throw new Error(`unknown garage call ${op}`);
}

const ctx = self as unknown as DedicatedWorkerGlobalScope;
let core: SimCore | null = null;
let paused = false;
let last = 0;
let timer = 0;
let ready: Promise<unknown> | null = null;
/** Driving the endless road: its traffic goes out with every state. */
let inEndless = false;

/// Render-state posting cadence (~120 Hz): avoids flooding the main thread at 250 Hz while keeping motion silky.
const POST_MS = 8;
let lastPost = 0;

function postState(now: number) {
  if (!core) return;
  lastPost = now;
  const state = core.state();
  if (inEndless) {
    const traffic = new Float32Array(core.traffic_state());
    const news = core.take_news();
    ctx.postMessage({ type: 'state', state, traffic, news }, [state.buffer, traffic.buffer]);
  } else {
    ctx.postMessage({ type: 'state', state }, [state.buffer]);
  }
}

function tick() {
  timer = 0;
  if (!core || paused) return;
  const now = performance.now();
  const dt = Math.min((now - last) / 1000, 0.1);
  last = now;
  core.step(dt);
  if (lastPost === 0 || now - lastPost >= POST_MS) postState(now);
  timer = setTimeout(tick, POST_MS) as unknown as number;
}

async function ensureReady(): Promise<void> {
  if (!ready) {
    ready = init({ module_or_path: new URL('./pkg/apex_web_sim_bg.wasm', ctx.location.href) }).catch((err) => {
      ready = null;
      throw err;
    });
  }
  await ready;
}

// Start fetching and compiling the physics WASM as soon as the worker loads.
void ensureReady().catch(() => {});

ctx.onmessage = async (e: MessageEvent<In>) => {
  const m = e.data;
  try {
    await ensureReady();
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    if (m.type === 'garage') ctx.postMessage({ type: 'garage', id: m.id, error: message });
    else ctx.postMessage({ type: 'error', message });
    return;
  }
  switch (m.type) {
    case 'start':
      clearTimeout(timer);
      timer = 0;
      core?.free();
      core = null;
      inEndless = m.endless !== undefined;
      try {
        core = m.endless !== undefined ? SimCore.endless(m.mode, m.vehicle ?? '', m.endless) : new SimCore(m.mode, m.vehicle ?? '', '');
        if (m.traffic !== undefined) core.set_traffic_density(m.traffic);
        if (m.wetness) core.set_wetness(m.wetness);
      } catch (err) {
        ctx.postMessage({ type: 'error', message: String(err) });
        core?.free();
        core = new SimCore(m.mode, '', '');
      }
      paused = false;
      last = performance.now();
      lastPost = 0;
      ctx.postMessage({ type: 'ready', sound: core.sound_profile_json() });
      tick();
      break;
    case 'controls':
      core?.set_controls(m.throttle, m.brake, m.steer, m.handbrake, m.clutch, m.shiftUp, m.shiftDown);
      break;
    case 'wetness':
      // The endless road's weather changes as the road goes on.
      core?.set_wetness(m.value);
      break;
    case 'pause':
      if (paused === m.paused) break;
      paused = m.paused;
      last = performance.now();
      if (paused) {
        clearTimeout(timer);
        timer = 0;
      } else {
        lastPost = 0;
        if (core && !timer) tick();
      }
      break;
    case 'fork':
      // The endless road: the driver took a fork (the page decides, so the drawing and the physics agree).
      core?.choose_fork(m.cell, m.right);
      break;
    case 'reset':
      core?.reset_to_track();
      if (paused) postState(performance.now());
      break;
    case 'travel':
      core?.travel(m.x, m.y);
      postState(performance.now());
      break;
    case 'garage':
      try {
        ctx.postMessage({ type: 'garage', id: m.id, result: garage(m.op, m.a, m.b) });
      } catch (err) {
        ctx.postMessage({ type: 'garage', id: m.id, error: err instanceof Error ? err.message : String(err) });
      }
      last = performance.now();
      break;
    case 'traffic':
      core?.set_traffic_density(m.density);
      break;
    case 'stop':
      clearTimeout(timer);
      timer = 0;
      core?.free();
      core = null;
      break;
  }
};
