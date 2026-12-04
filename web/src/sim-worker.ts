// The physics worker: runs the simulation on its own thread so drawing and the page never slow it down.
// Messages in: start (mode, optional vehicle and track JSON), controls, pause, reset, mode, telemetry, stop, and garage requests.
// Messages out: ready, state, telemetry, and garage answers (same id as the request).
import init, { SimCore, parts_catalogue_json, stock_cars_json, part_changes_json, check_part_json, build_vehicle_json, performance_json, check_track_json, stock_tracks_json } from './pkg/apex_web_sim.js';

type In =
  | { type: 'start'; mode: string; vehicle?: string; track?: string }
  | { type: 'controls'; throttle: number; brake: number; steer: number; handbrake: number; clutch: number; shiftUp: boolean; shiftDown: boolean }
  | { type: 'pause'; paused: boolean }
  | { type: 'reset' }
  | { type: 'mode'; mode: string }
  | { type: 'telemetry' }
  | { type: 'stop' }
  | { type: 'garage'; id: number; op: 'catalogue' | 'cars' | 'changes' | 'check' | 'build' | 'performance' | 'tracks' | 'track-check'; a?: string; b?: string };

// The garage's calls: the parts catalogue, checking an uploaded part, fitting parts, and the comparison figures.
function garage(op: string, a = '', b = ''): string {
  switch (op) {
    case 'catalogue': return parts_catalogue_json();
    case 'cars': return stock_cars_json();
    case 'changes': return part_changes_json(a, b);
    case 'check': return check_part_json(a);
    case 'build': return build_vehicle_json(a, b);
    case 'performance': return performance_json(a);
    case 'tracks': return stock_tracks_json();
    case 'track-check': return check_track_json(a);
  }
  throw new Error(`unknown garage call ${op}`);
}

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
        core = new SimCore(m.mode, m.vehicle ?? '', m.track ?? '');
      } catch (err) {
        ctx.postMessage({ type: 'error', message: String(err) });
        core = new SimCore(m.mode, '', '');
      }
      paused = false;
      last = performance.now();
      ctx.postMessage({ type: 'ready', centreline: core.centreline(), sound: core.sound_profile_json(), racingLine: core.racing_line() });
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
    case 'garage':
      try {
        ctx.postMessage({ type: 'garage', id: m.id, result: garage(m.op, m.a, m.b) });
      } catch (err) {
        ctx.postMessage({ type: 'garage', id: m.id, error: err instanceof Error ? err.message : String(err) });
      }
      last = performance.now();
      break;
    case 'stop':
      clearTimeout(timer);
      core?.free();
      core = null;
      break;
  }
};
