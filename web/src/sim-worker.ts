// The physics worker: runs the simulation on its own thread so drawing and the page never slow it down.
// Messages in: start (mode, optional vehicle JSON), controls, pause, reset, mode, telemetry, stop. Messages out: ready, state, telemetry, laps.
import init, { SimCore } from './pkg/apex_web_sim.js';

type In =
  | { type: 'start'; mode: string; vehicle?: string }
  | { type: 'controls'; throttle: number; brake: number; steer: number; handbrake: number; clutch: number; shiftUp: boolean; shiftDown: boolean }
  | { type: 'pause'; paused: boolean }
  | { type: 'reset' }
  | { type: 'mode'; mode: string }
  | { type: 'telemetry' }
  | { type: 'stop' };

const ctx = self as unknown as DedicatedWorkerGlobalScope;
let core: SimCore | null = null;
let paused = false;
let last = 0;
let timer = 0;
let ready: Promise<unknown> | null = null;

function tick() {
  if (!core) return;
  const now = performance.now();
  const dt = Math.min((now - last) / 1000, 0.1);
  last = now;
  if (!paused) core.step(dt);
  const state = core.state();
  ctx.postMessage({ type: 'state', state }, [state.buffer]);
  timer = setTimeout(tick, 4) as unknown as number;
}

ctx.onmessage = async (e: MessageEvent<In>) => {
  const m = e.data;
  ready ??= init({ module_or_path: new URL('./pkg/apex_web_sim_bg.wasm', ctx.location.href) });
  await ready;
  switch (m.type) {
    case 'start':
      clearTimeout(timer);
      core?.free();
      try {
        core = new SimCore(m.mode, m.vehicle ?? '');
      } catch (err) {
        ctx.postMessage({ type: 'error', message: String(err) });
        core = new SimCore(m.mode, '');
      }
      paused = false;
      last = performance.now();
      ctx.postMessage({ type: 'ready', centreline: core.centreline(), sound: core.sound_profile_json() });
      tick();
      break;
    case 'controls':
      core?.set_controls(m.throttle, m.brake, m.steer, m.handbrake, m.clutch, m.shiftUp, m.shiftDown);
      break;
    case 'pause':
      paused = m.paused;
      last = performance.now();
      break;
    case 'reset':
      core?.reset_to_track();
      break;
    case 'mode':
      core?.set_mode(m.mode);
      break;
    case 'telemetry':
      if (core) ctx.postMessage({ type: 'telemetry', json: core.telemetry_json(), laps: Array.from(core.laps()) });
      break;
    case 'stop':
      clearTimeout(timer);
      core?.free();
      core = null;
      break;
  }
};
