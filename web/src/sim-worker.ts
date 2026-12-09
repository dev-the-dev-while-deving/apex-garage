// The physics worker: runs the simulation on its own thread so drawing and the page never slow it down.
// Messages in: start (mode, optional vehicle and track JSON, or an endless road's seed), controls, wetness, pause, reset, mode, telemetry, stop, and garage requests.
// A start with `race` (a RaceConfig as JSON) puts computer drivers on the grid: the state message then carries the
// race's numbers too, and standings follow four times a second.
// Messages out: ready, state, standings, telemetry, and garage answers (same id as the request).
import init, { SimCore, parts_catalogue_json, stock_cars_json, upgrades_json, part_changes_json, check_part_json, test_drive_json, build_vehicle_json, performance_json, check_track_json, stock_tracks_json, pack_input, dyno_json, event_json, event_judge_json, event_ghost, cycle_json, drag_run } from './pkg/apex_web_sim.js';
import { poseOf } from './netcode.ts';

type In =
  | { type: 'start'; mode: string; vehicle?: string; track?: string; online?: boolean; startEpoch?: number; slot?: number; endless?: number; race?: string; assists?: string; wetness?: number; traffic?: number }
  | { type: 'traffic'; density: number }
  | { type: 'assists'; json: string }
  | { type: 'standings' }
  | { type: 'kick'; tick: number; k: number[] }
  | { type: 'clock'; startEpoch: number }
  | { type: 'check'; tick: number; x: number; y: number }
  | { type: 'controls'; throttle: number; brake: number; steer: number; handbrake: number; clutch: number; shiftUp: boolean; shiftDown: boolean }
  | { type: 'pause'; paused: boolean }
  | { type: 'wetness'; value: number }
  | { type: 'reset' }
  | { type: 'mode'; mode: string }
  | { type: 'telemetry' }
  | { type: 'stop' }
  | { type: 'flush' }
  | { type: 'garage'; id: number; op: 'catalogue' | 'upgrades' | 'cars' | 'changes' | 'check' | 'drive' | 'build' | 'performance' | 'tracks' | 'track-check' | 'dyno' | 'event' | 'event-judge' | 'event-ghost' | 'cycle' | 'drag'; a?: string; b?: string };

// The garage's calls: the parts catalogue, checking an uploaded part, fitting parts, and the comparison figures.
function garage(op: string, a = '', b = ''): string {
  switch (op) {
    case 'catalogue': return parts_catalogue_json();
    case 'upgrades': return upgrades_json(a);
    case 'cars': return stock_cars_json();
    case 'changes': return part_changes_json(a, b);
    case 'check': return check_part_json(a);
    case 'drive': return test_drive_json(a, b);
    case 'build': return build_vehicle_json(a, b);
    case 'performance': return performance_json(a);
    case 'tracks': return stock_tracks_json();
    case 'track-check': return check_track_json(a);
    case 'dyno': return dyno_json(a);
    case 'cycle': return cycle_json(a);
    // The drag strip's computer driver: b is "mode|distance".
    case 'drag': return JSON.stringify(Array.from(drag_run(a, b.split('|')[0], Number(b.split('|')[1])), (v) => Math.round(v * 1000) / 1000));
    // Events are named "kind:id": "daily:20793", "weekly:2970".
    case 'event': return event_json(a.split(':')[0], Number(a.split(':')[1]));
    case 'event-judge': return event_judge_json(a.split(':')[0], Number(a.split(':')[1]), Uint32Array.from(JSON.parse(b) as number[]));
    case 'event-ghost': {
      const g = event_ghost(a.split(':')[0], Number(a.split(':')[1]), Uint32Array.from(JSON.parse(b) as number[]));
      return JSON.stringify(Array.from(g, (v) => Math.round(v * 1000) / 1000));
    }
  }
  throw new Error(`unknown garage call ${op}`);
}

const ctx = self as unknown as DedicatedWorkerGlobalScope;
let core: SimCore | null = null;
let paused = false;
let last = 0;
let timer = 0;
let ready: Promise<unknown> | null = null;
let inRace = false;
/** Driving the endless road: its traffic goes out with every state. */
let inEndless = false;
let standingsAt = 0;

// Online races step in fixed 10 ms ticks with packed inputs, exactly as the server's referee replays them, and send
// those inputs to the page (which forwards them to the server) twenty times a second, with where the car is now so the
// server can show it to the others at once. The race clock is the server's (see netcode.ts): `onlineStart` is when
// tick 0 was, on the page's shared clock, so every player's tick N happens at the same moment.
const TICK_MS = 10;
/// Ticks per message to the server (50 ms). Fewer messages cost less on the server's free plan; more cut delay.
const SEND_EVERY = 5;
/// Clock corrections smaller than this are applied as they come; bigger ones (a long stall) are left as slips.
const MAX_CLOCK_FIX_MS = 250;
let online = false;
let onlineStart = 0;
let onlineTick = 0;
let sent = 0;
let pending: number[] = [];
let held = { throttle: 0, brake: 0, steer: 0, handbrake: 0 };
let shiftUp = false;
let shiftDown = false;
let resetCar = false;
/// Where the car was at recent ticks (position + rotation), to check against the server's copy.
const history = new Map<number, number[]>();

function stepOnline() {
  // Only a daily run pauses (an online race never sends a pause): its clock stops with it.
  if (paused) {
    onlineStart = performance.now() - onlineTick * TICK_MS;
    return;
  }
  const due = Math.floor((performance.now() - onlineStart) / TICK_MS);
  // Never more than half a second at once (e.g. after the tab was in the background).
  let budget = 50;
  while (onlineTick < due && budget-- > 0) {
    const input = pack_input(held.throttle, held.brake, held.steer, held.handbrake, shiftUp, shiftDown, resetCar);
    shiftUp = shiftDown = resetCar = false;
    core!.step_input(input);
    pending.push(input);
    onlineTick++;
    // Keyed by ticks done, as the server reports it.
    const s = core!.state();
    history.set(onlineTick, Array.from(s.subarray(0, 7)));
    history.delete(onlineTick - 600);
  }
  if (onlineTick < due) onlineStart += (due - onlineTick) * TICK_MS; // fell behind: the race clock slips for us
  if (pending.length >= SEND_EVERY) {
    const back = Math.min(SEND_EVERY, onlineTick);
    const pose = poseOf(history.get(onlineTick)!, history.get(onlineTick - back), back);
    ctx.postMessage({ type: 'inputs', from: sent, i: pending, pose: { tick: onlineTick, p: pose } });
    sent += pending.length;
    pending = [];
  }
}

/// Render-state posting cadence (~120 Hz): avoids flooding the main thread at 250 Hz while keeping motion silky.
const POST_MS = 8;
let lastPost = 0;

function postState(now: number) {
  if (!core) return;
  lastPost = now;
  const state = core.state();
  if (inRace) {
    const race = new Float32Array(core.race_state());
    ctx.postMessage({ type: 'state', state, race }, [state.buffer, race.buffer]);
    if (now - standingsAt > 250) {
      standingsAt = now;
      ctx.postMessage({ type: 'standings', json: core.race_json() });
    }
  } else if (inEndless) {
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
  if (online) stepOnline();
  else core.step(dt);
  if (lastPost === 0 || now - lastPost >= POST_MS) postState(now);
  // Online stays on a 4 ms wake cadence to keep 10 ms referee ticks crisp; offline steps at the 8 ms post cadence.
  timer = setTimeout(tick, online ? 4 : POST_MS) as unknown as number;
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
      inRace = false;
      inEndless = m.endless !== undefined;
      try {
        core = m.endless !== undefined
          ? SimCore.endless(m.mode, m.vehicle ?? '', m.endless)
          : new SimCore(m.mode, m.vehicle ?? '', m.track ?? '');
        online = !!m.online;
        // Online races, and the drag strip's lane, start from a place on the grid.
        if (online || m.slot !== undefined) core.grid_slot(m.slot ?? 0);
        if (m.assists) core.set_assists(m.assists);
        if (m.traffic !== undefined) core.set_traffic_density(m.traffic);
        // Weather only offline: online races are always dry, so every player's referee agrees.
        if (!online && m.wetness) core.set_wetness(m.wetness);
        if (m.race && !online) {
          // Computer drivers practise first if they haven't learnt this track and car (a second or two).
          try {
            const learned = core.start_race(m.race);
            inRace = true;
            ctx.postMessage({ type: 'learned', json: learned });
          } catch (err) {
            ctx.postMessage({ type: 'race-error', message: String(err) });
          }
        }
        // The server's start time (on the shared clock) when we know it, else now.
        onlineStart = m.startEpoch !== undefined ? m.startEpoch - performance.timeOrigin : performance.now();
        onlineTick = sent = 0;
        pending = [];
        history.clear();
      } catch (err) {
        ctx.postMessage({ type: 'error', message: String(err) });
        core?.free();
        core = new SimCore(m.mode, '', '');
      }
      paused = false;
      last = performance.now();
      lastPost = 0;
      ctx.postMessage({ type: 'ready', centreline: core.centreline(), sound: core.sound_profile_json(), racingLine: core.racing_line() });
      tick();
      break;
    case 'controls':
      if (online) {
        held = { throttle: m.throttle, brake: m.brake, steer: m.steer, handbrake: m.handbrake };
        shiftUp ||= m.shiftUp;
        shiftDown ||= m.shiftDown;
      } else {
        core?.set_controls(m.throttle, m.brake, m.steer, m.handbrake, m.clutch, m.shiftUp, m.shiftDown);
      }
      break;
    case 'kick': {
      // The server pushed our car after a contact: wind back, push, replay (all inside the physics).
      if (!core || !online) break;
      const before = core.state();
      core.kick(m.tick, Float64Array.from(m.k));
      // The picture slides to the new place rather than jumping (main.ts fades this out).
      ctx.postMessage({ type: 'nudge', before: Array.from(before.subarray(0, 3)), after: Array.from(core.state().subarray(0, 3)) });
      // Positions after that tick have changed; drop them rather than report false desyncs.
      for (const t of [...history.keys()]) if (t > m.tick) history.delete(t);
      break;
    }
    case 'check': {
      // The server's copy of our car at a tick: it must be where ours was.
      const h = history.get(m.tick);
      if (h && Math.hypot(h[0] - m.x, h[1] - m.y) > 0.01) ctx.postMessage({ type: 'desync', tick: m.tick, off: Math.hypot(h[0] - m.x, h[1] - m.y) });
      break;
    }
    case 'clock': {
      // A better reading of the server's clock: move the race clock to it (small fixes only).
      if (!online) break;
      const start = m.startEpoch - performance.timeOrigin;
      if (Math.abs(start - onlineStart) < MAX_CLOCK_FIX_MS) onlineStart = start;
      break;
    }
    case 'flush':
      // Send the inputs still held back (a daily run's last few ticks).
      ctx.postMessage({ type: 'inputs', from: sent, i: pending, flushed: true });
      sent += pending.length;
      pending = [];
      break;
    case 'wetness':
      // Endless mode's weather changes as the road goes on (never online).
      if (!online) core?.set_wetness(m.value);
      break;
    case 'pause':
      if (paused === m.paused) break;
      paused = m.paused;
      last = performance.now();
      if (paused) {
        clearTimeout(timer);
        timer = 0;
      } else {
        if (online) onlineStart = last - onlineTick * TICK_MS;
        lastPost = 0;
        if (core && !timer) tick();
      }
      break;
    case 'reset':
      // Online, the reset travels with the next tick's input so the server's copy resets too.
      if (online) resetCar = true;
      else {
        core?.reset_to_track();
        if (paused) postState(performance.now());
      }
      break;
    case 'mode':
      core?.set_mode(m.mode);
      break;
    case 'assists':
      try { core?.set_assists(m.json); } catch (err) { ctx.postMessage({ type: 'error', message: String(err) }); }
      break;
    case 'standings':
      if (core && inRace) ctx.postMessage({ type: 'standings', json: core.race_json() });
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
    case 'traffic':
      core?.set_traffic_density(m.density);
      break;
    case 'stop':
      online = false;
      inRace = false;
      clearTimeout(timer);
      timer = 0;
      core?.free();
      core = null;
      break;
  }
};
