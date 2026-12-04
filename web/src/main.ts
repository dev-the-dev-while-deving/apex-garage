// The page: screens, input, the HUD, and the frame loop. The physics runs in sim-worker.ts; the renderer is
// the apex-web wasm module. Everything here is plain DOM, so menus cost nothing while driving.
import { inject } from '@vercel/analytics';
import init, { Game } from './pkg/apex_web.js';
import { EngineAudio, type SoundProfile } from './audio';
import { Ghost } from './ghost';
import { LiveLine } from './racing-line';
import { Garage, type Fitted } from './garage';
import { TrackEditor } from './editor';
import { OnlineRoom, newRoomCode, paintFor, serverUrl, type Standing, type Board } from './online';
import { type TrackFile, loadSaved, storeSaved, newTrack, shapeKey, shareLink, decodeShare } from './tracks';

// Initialize Vercel Web Analytics
inject();

// ---------- Small helpers ----------

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const all = <T extends Element = HTMLElement>(sel: string, root: ParentNode = document) =>
  Array.from(root.querySelectorAll(sel)) as T[];
const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));
const SVG = 'http://www.w3.org/2000/svg';

function fmtTime(s: number): string {
  if (!(s >= 0)) return '-';
  const m = Math.floor(s / 60);
  const rest = s - m * 60;
  return `${m}:${rest.toFixed(2).padStart(5, '0')}`;
}

function store<T>(key: string, fallback: T): T {
  try {
    const v = localStorage.getItem(key);
    return v ? { ...fallback, ...JSON.parse(v) } : fallback;
  } catch {
    return fallback;
  }
}

function save(key: string, value: unknown) {
  try {
    localStorage.setItem(key, typeof value === 'string' ? value : JSON.stringify(value));
  } catch {
    /* private mode: settings just won't persist */
  }
}

// ---------- Settings ----------

interface Settings {
  mph: boolean;
  fps: boolean;
  touch: boolean;
  steer: number;
  view: number;
  mode: string;
  sound: boolean;
  volume: number;
  ghost: boolean;
  line: boolean;
}

const isTouch = matchMedia('(pointer: coarse)').matches;
const settings: Settings = store('apex.settings', { mph: false, fps: false, touch: isTouch, steer: 1, view: 0, mode: 'fun', sound: true, volume: 0.8, ghost: true, line: true });
const saveSettings = () => save('apex.settings', settings);

// ---------- State layout from the worker (see crates/web-sim/src/session.rs) ----------

const S = {
  speed: 27, rpm: 28, gear: 29, lap: 30, lapTime: 31, best: 32, last: 33, simTime: 34, l100: 35, fuel: 36,
  top: 37, valid: 38, grip: 39, throttle: 43, brake: 44, abs: 45, tc: 46, redline: 47, road: 48, furthest: 49,
} as const;
/// Laps in a race: 3 for a time trial, or what the online room's host chose.
let LAPS = 3;

// ---------- Elements ----------

const canvas = $<HTMLCanvasElement>('view');
const screens = ['loading', 'title', 'setup', 'hud', 'pause', 'results', 'controls', 'garage', 'tracks', 'online'];
let screen = 'loading';
let controlsReturn = 'title';

function show(name: string) {
  if (screen === 'tracks' && name !== 'tracks') leaveTracks();
  const opening = name === 'tracks' && screen !== 'tracks';
  if (name === 'garage') showPreview();
  else if (screen === 'garage') game?.clear_showroom();
  screen = name;
  for (const id of screens) $(id).hidden = id !== name && !(name === 'pause' && id === 'hud');
  // After unhiding, so the editor can measure its canvas to frame the track.
  if (opening) openTracks();
  if (name === 'online' && !room) openOnline();
  if (name !== 'hud' && name !== 'pause') closeDrawers();
  const first = $(name).querySelector<HTMLElement>('.btn.primary, button:not([disabled])');
  if (name !== 'hud' && first && !isTouch) first.focus({ preventScroll: true });
}

// ---------- Engine start-up ----------

let game: Game | null = null;
let worker: Worker | null = null;
let state: Float32Array | null = null;
let centreline: number[] = [];
let racing = false;
let paused = false;
let finished = false;
const audio = new EngineAudio();
const ghost = new Ghost();
/// Identifies the car build, so each build keeps its own ghost. The garage changes it.
let buildId = 'stock';
/// The fitted car's vehicle file; empty until the garage has built it (the worker then uses the standard car).
let vehicle = '';

// The engine sound is baked from the car in its own worker, whenever the car changes.
let soundWorker: Worker | null = null;
let bakeSeq = 0;
let bakedFor: string | null = null;
function bakeSound(v: string) {
  if (!soundWorker || v === bakedFor) return;
  bakedFor = v;
  soundWorker.postMessage({ id: ++bakeSeq, vehicle: v });
}

// Garage requests go to the physics worker, which has the validator and the physics.
let garageSeq = 0;
const garageWaiting = new Map<number, { ok: (s: string) => void; fail: (e: Error) => void }>();
function garageCall(op: string, a = '', b = ''): Promise<string> {
  return new Promise((ok, fail) => {
    const id = ++garageSeq;
    garageWaiting.set(id, { ok, fail });
    worker!.postMessage({ type: 'garage', id, op, a, b });
  });
}
const garage = new Garage(garageCall, (f: Fitted) => {
  const changed = f.vehicle !== vehicle;
  vehicle = f.vehicle;
  buildId = f.buildId;
  $('car-name').textContent = f.name;
  $('car-line').textContent = f.summary;
  $('setup-car').textContent = f.buildId === 'stock' ? 'MX-5 (ND) 2.0' : 'MX-5 (ND) MODIFIED';
  try { game?.set_vehicle(vehicle); } catch (e) { console.warn('could not show this build:', e); }
  // Restart the demo car with the new build so its sound and behaviour match.
  if (changed && !racing) worker?.postMessage({ type: 'start', mode: 'fun', vehicle, track: trackJson });
});

// The garage turntable: the car being looked at is drawn behind the garage screen's preview window.
let previewCar = '';
garage.onPreviewCar = (car, name) => {
  previewCar = car;
  $('g-show-name').textContent = name.toUpperCase();
  if (screen === 'garage') showPreview();
};
function showPreview() {
  if (!game || !previewCar) return;
  try { game.set_showroom(previewCar); } catch (e) { console.warn('could not show this car:', e); }
}
function framePreview() {
  const r = $('g-show').getBoundingClientRect();
  const W = canvas.clientWidth || 1, H = canvas.clientHeight || 1;
  game?.frame_showroom((r.left + r.width / 2) / W, (r.top + r.height / 2) / H, r.width / W, r.height / H);
}
{
  const show = $('g-show');
  let drag: { x: number; y: number } | null = null;
  show.addEventListener('pointerdown', (e) => {
    if ((e.target as HTMLElement).closest('button')) return;
    drag = { x: e.clientX, y: e.clientY };
    show.setPointerCapture(e.pointerId);
  });
  show.addEventListener('pointermove', (e) => {
    if (!drag || !game) return;
    game.turn_showroom((e.clientX - drag.x) * 0.01, (e.clientY - drag.y) * 0.008);
    drag = { x: e.clientX, y: e.clientY };
  });
  const end = () => { drag = null; };
  show.addEventListener('pointerup', end);
  show.addEventListener('pointercancel', end);
  for (const b of Array.from(show.querySelectorAll<HTMLButtonElement>('[data-yaw]'))) {
    b.onclick = () => game?.view_showroom(Number(b.dataset.yaw), Number(b.dataset.pitch));
  }
}

async function boot() {
  const text = $('loading-text');
  try {
    await init();
    sizeCanvas();
    game = await Game.create(canvas);
    game.set_view(settings.view);
    const saved = localStorage.getItem('apex.style');
    if (saved) {
      try { game.set_style(saved); } catch { /* a bad saved style falls back to the default */ }
    }
    $('backend-tag').textContent = `PROTOTYPE · ${game.backend()}`;
    worker = new Worker(new URL('./sim-worker.js', import.meta.url), { type: 'module' });
    worker.onmessage = onWorker;
    worker.onerror = (e) => fail(`The physics worker stopped: ${e.message}`);
    soundWorker = new Worker(new URL('./sound-worker.js', import.meta.url), { type: 'module' });
    soundWorker.onmessage = (e) => {
      if (e.data.error) console.warn('engine sound bake failed:', e.data.error);
      else if (e.data.id === bakeSeq) audio.setBank(e.data.data as Float32Array);
    };
    // Start a quiet demo session so the title screen has a car on track behind it.
    worker.postMessage({ type: 'start', mode: 'fun' });
    void initTracks();
    garage.init().catch((e) => console.warn('garage unavailable:', e));
    show('title');
    if (/^#room=/.test(location.hash)) show('online');
    requestAnimationFrame(loop);
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }
  text.textContent = '';
}

function fail(message: string) {
  show('loading');
  $('loading-text').textContent = `This browser couldn't start the game: ${message}. It needs WebGPU or WebGL2.`;
}

// ---------- Worker messages ----------

let laps: number[] = [];

function onWorker(e: MessageEvent) {
  const m = e.data;
  if (m.type === 'state') {
    state = m.state as Float32Array;
  } else if (m.type === 'garage') {
    const w = garageWaiting.get(m.id);
    garageWaiting.delete(m.id);
    if (m.error !== undefined) w?.fail(new Error(m.error));
    else w?.ok(m.result);
  } else if (m.type === 'ready') {
    centreline = Array.from(m.centreline as Float32Array);
    liveLine = new LiveLine(m.racingLine as Float32Array);
    game?.set_racing_line(liveLine.points);
    drawMaps();
    if (m.sound) audio.setProfile(JSON.parse(m.sound) as SoundProfile);
    bakeSound(vehicle);
  } else if (m.type === 'inputs') {
    room?.send({ t: 'in', from: m.from, i: m.i });
  } else if (m.type === 'desync') {
    console.warn(`out of step with the server at tick ${m.tick} (${m.off.toFixed(3)} m)`);
    if (!desyncShown) { desyncShown = true; flash('OUT OF STEP WITH THE SERVER: ITS TIMES COUNT', 3000); }
  } else if (m.type === 'telemetry') {
    laps = m.laps;
    const t = JSON.parse(m.json);
    if (finished) fillResults(t);
    else fillTelemetry(t);
  }
}

// ---------- Input ----------

const keys = new Set<string>();
const touchHeld = new Set<string>();
let steer = 0;
let shiftUp = false;
let shiftDown = false;
let lastShiftPad = { up: false, down: false, view: false, pause: false, look: false };

const isDriving = () => screen === 'hud' && racing && !paused;

window.addEventListener('keydown', (e) => {
  if (e.target instanceof HTMLInputElement && e.target.type === 'range') return;
  const k = e.code;
  if (k === 'Escape' && (!$('look').hidden || !$('telemetry').hidden)) { closeDrawers(); return; }
  if (screen === 'hud' || screen === 'pause') {
    if (k === 'Escape' || k === 'KeyP') { e.preventDefault(); togglePause(); return; }
  }
  if (isDriving()) {
    if (!e.repeat) {
      if (k === 'KeyE') shiftUp = true;
      if (k === 'KeyQ') shiftDown = true;
      if (k === 'KeyV') cycleView();
      if (k === 'KeyR') resetCar();
      if (k === 'KeyL') toggleDrawer('look');
      if (k === 'KeyT') toggleDrawer('telemetry');
    }
    if (k.startsWith('Arrow') || k === 'Space') e.preventDefault();
    keys.add(k);
  } else if (screen === 'title' && k === 'Enter' && document.activeElement === document.body) {
    pickEndless(false);
    show('setup');
  } else if (screen === 'tracks' && (k === 'Delete' || k === 'Backspace') && !(e.target instanceof HTMLInputElement)) {
    editor.removeSelected();
  } else if ((screen === 'setup' || screen === 'controls' || screen === 'results' || screen === 'garage' || screen === 'tracks') && k === 'Escape') {
    if (screen === 'controls') $('controls-back').click();
    else show('title');
  } else if (k === 'Escape') {
    closeDrawers();
  }
});
window.addEventListener('keyup', (e) => keys.delete(e.code));
window.addEventListener('blur', () => { keys.clear(); touchHeld.clear(); });

for (const b of all('.tbtn')) {
  const name = b.dataset.touch!;
  const down = (e: Event) => { e.preventDefault(); touchHeld.add(name); b.classList.add('held'); };
  const up = (e: Event) => { e.preventDefault(); touchHeld.delete(name); b.classList.remove('held'); };
  b.addEventListener('pointerdown', down);
  b.addEventListener('pointerup', up);
  b.addEventListener('pointercancel', up);
  b.addEventListener('pointerleave', up);
  b.addEventListener('contextmenu', (e) => e.preventDefault());
}

function pad(): Gamepad | null {
  for (const p of navigator.getGamepads?.() ?? []) if (p && p.connected) return p;
  return null;
}

function readControls(dt: number) {
  const down = (...codes: string[]) => codes.some((c) => keys.has(c));
  let throttle = down('KeyW', 'ArrowUp') || touchHeld.has('throttle') ? 1 : 0;
  let brake = down('KeyS', 'ArrowDown') || touchHeld.has('brake') ? 1 : 0;
  const left = down('KeyA', 'ArrowLeft') || touchHeld.has('left');
  const right = down('KeyD', 'ArrowRight') || touchHeld.has('right');
  let handbrake = down('Space') ? 1 : 0;
  let clutch = down('KeyC') ? 1 : -1;

  // Keyboard steering eases in and snaps back faster, like letting go of a wheel.
  const target = (left ? 1 : 0) - (right ? 1 : 0);
  const rate = (target === 0 || Math.sign(target) !== Math.sign(steer) ? 5 : 2.6) * settings.steer;
  steer += clamp(target - steer, -rate * dt, rate * dt);

  let steerOut = steer;
  const p = pad();
  if (p) {
    const b = (i: number) => p.buttons[i]?.value ?? 0;
    const pressed = (i: number) => !!p.buttons[i]?.pressed;
    const stick = p.axes[0] ?? 0;
    const dead = Math.abs(stick) < 0.08 ? 0 : (stick - Math.sign(stick) * 0.08) / 0.92;
    if (Math.abs(dead) > 0) steerOut = -Math.sign(dead) * Math.pow(Math.abs(dead), 1.4);
    throttle = Math.max(throttle, b(7));
    brake = Math.max(brake, b(6));
    if (pressed(0)) handbrake = 1;
    if (pressed(2)) clutch = 1;
    const edge = (now: boolean, key: keyof typeof lastShiftPad) => {
      const hit = now && !lastShiftPad[key];
      lastShiftPad[key] = now;
      return hit;
    };
    if (edge(pressed(5), 'up')) shiftUp = true;
    if (edge(pressed(4), 'down')) shiftDown = true;
    if (edge(pressed(3), 'view')) cycleView();
    if (edge(pressed(9), 'pause')) togglePause();
    if (edge(pressed(8), 'look')) toggleDrawer('look');
  }
  const out = { type: 'controls', throttle, brake, steer: clamp(steerOut, -1, 1), handbrake, clutch, shiftUp, shiftDown };
  shiftUp = shiftDown = false;
  return out;
}

const idleControls = { type: 'controls', throttle: 0, brake: 1, steer: 0, handbrake: 1, clutch: -1, shiftUp: false, shiftDown: false };

// Pause button on a gamepad also works from the pause menu.
function pollPadMenus() {
  const p = pad();
  if (!p) return;
  const now = !!p.buttons[9]?.pressed;
  if (now && !lastShiftPad.pause && screen === 'pause') togglePause();
  lastShiftPad.pause = now;
}

// ---------- Endless mode ----------

/// Endless mode is picked on the setup screen (START then drives the endless road instead of the track).
let endlessPicked = false;
/// The endless road being driven: its seed, or null on a circuit.
let endlessSeed: number | null = null;
/// Furthest anyone has driven on an endless road in this browser, m.
let endlessBest = store<number>('apex.endless.best', 0);
let endlessRecordShown = false;
let trackCard = { name: '', line: '' };

function pickEndless(on: boolean) {
  if (on && !endlessPicked) trackCard = { name: $('setup-track').textContent ?? '', line: $('setup-track-line').textContent ?? '' };
  if (!on && endlessPicked) {
    $('setup-track').textContent = trackCard.name;
    $('setup-track-line').textContent = trackCard.line;
  }
  endlessPicked = on;
  if (on) {
    $('setup-track').textContent = 'ENDLESS ROAD';
    $('setup-track-line').textContent = 'A new road every run, built as you drive: meadows, forest hills, desert and mountain passes. '
      + (endlessBest > 0 ? `Your furthest: ${(endlessBest / 1000).toFixed(1)} km.` : 'How far can you go?');
  }
  ($('setup-map') as unknown as SVGElement).style.visibility = on ? 'hidden' : '';
  $('setup-type').textContent = on ? 'ENDLESS' : 'TIME TRIAL';
  $('setup-laps-label').textContent = on ? 'FINISH' : 'LAPS';
  $('setup-laps').textContent = on ? 'NONE' : '3';
}

function startEndless() {
  if (!worker) return;
  if (onlineRace) endOnlineRace();
  finished = false;
  paused = false;
  racing = true;
  lastLap = 0;
  laps = [];
  steer = 0;
  endlessRecordShown = endlessBest <= 0;
  if (settings.sound) void audio.start();
  endlessSeed = (Math.random() * 0xffffffff) >>> 0;
  game?.set_ghost(new Float32Array(0));
  game?.set_endless(endlessSeed);
  worker.postMessage({ type: 'start', mode, vehicle, endless: endlessSeed });
  const label = mode.toUpperCase();
  $('hud-mode').textContent = `${label} MODE`;
  $('p-mode').textContent = label;
  $('hud-assists').hidden = mode !== 'fun';
  $('hud-delta').textContent = '';
  $('hud-lap-label').textContent = 'KM';
  $('hud-laps').textContent = '';
  $('hud-map-box').hidden = true;
  $('hud-offtrack').hidden = true;
  $('p-lap-label').textContent = 'DISTANCE';
  $('p-best-label').textContent = 'FURTHEST';
  flash('ENDLESS ROAD · HOW FAR CAN YOU GO?', 3500);
  show('hud');
}

/// Back from the endless road to the track: the renderer draws the track again.
function leaveEndless() {
  if (endlessSeed === null) return;
  endlessSeed = null;
  game?.clear_endless();
  $('hud-lap-label').textContent = 'LAP';
  $('hud-map-box').hidden = false;
  $('p-lap-label').textContent = 'LAP';
  $('p-best-label').textContent = 'BEST LAP';
}

function updateEndlessHud(s: Float32Array) {
  const km = Math.max(0, s[S.road]) / 1000;
  $('hud-lap').textContent = km.toFixed(km < 10 ? 2 : 1);
  $('hud-time').textContent = fmtTime(s[S.simTime]);
  const furthest = s[S.furthest];
  if (furthest > endlessBest) {
    endlessBest = furthest;
    if (!endlessRecordShown) { endlessRecordShown = true; flash('NEW RECORD! KEEP GOING', 2500); }
    if (++hudTick % 60 === 0) save('apex.endless.best', endlessBest);
  }
  $('hud-best').textContent = `FURTHEST ${(endlessBest / 1000).toFixed(1)} KM`;
}

const start = () => (endlessPicked ? startEndless() : startRace());

// ---------- Race flow ----------

let mode = settings.mode;
let lastLap = 0;
let messageUntil = 0;

function setMode(m: string) {
  mode = m;
  settings.mode = m;
  saveSettings();
  for (const c of all('.mode-card')) c.setAttribute('aria-checked', String(c.dataset.mode === m));
  $('setup-gearbox').textContent = m === 'fun' ? 'AUTOMATIC' : 'MANUAL (E / Q)';
}

function startRace() {
  if (!worker) return;
  if (onlineRace) endOnlineRace();
  leaveEndless();
  LAPS = 3;
  $('hud-laps').textContent = `/${LAPS}`;
  finished = false;
  paused = false;
  racing = true;
  lastLap = 0;
  laps = [];
  steer = 0;
  if (settings.sound) void audio.start();
  ghost.use(buildId, mode, trackKey);
  ghostClock = { lap: 0, lastT: 0, base: 0, start: 0 };
  game?.set_ghost(new Float32Array(0));
  worker.postMessage({ type: 'start', mode, vehicle, track: trackJson });
  const label = mode.toUpperCase();
  $('hud-mode').textContent = `${label} MODE`;
  $('p-mode').textContent = label;
  $('hud-assists').hidden = mode !== 'fun';
  $('hud-delta').textContent = '';
  flash(mode === 'fun' ? 'GO! CROSS THE LINE TO START THE CLOCK' : 'GO! E SHIFTS UP, Q SHIFTS DOWN', 3500);
  show('hud');
}

function togglePause() {
  if (!racing || finished) return;
  paused = !paused;
  // An online race can't be paused: the menu opens and the car brakes, but the clock keeps running.
  if (!onlineRace) worker?.postMessage({ type: 'pause', paused });
  if (paused) {
    closeDrawers();
    fillPause();
    show('pause');
  } else {
    show('hud');
  }
}

function quit() {
  racing = false;
  paused = false;
  finished = false;
  if (endlessSeed !== null) save('apex.endless.best', endlessBest);
  leaveEndless();
  worker?.postMessage({ type: 'start', mode: 'fun', vehicle, track: trackJson });
  if (onlineRace) {
    endOnlineRace();
    show('online');
    return;
  }
  show('title');
}

function resetCar() {
  worker?.postMessage({ type: 'reset' });
  flash(endlessSeed !== null ? 'BACK ON THE ROAD' : 'BACK ON TRACK · THIS LAP WON\'T COUNT', 2000);
}

function cycleView() {
  settings.view = (settings.view + 1) % 3;
  game?.set_view(settings.view);
  saveSettings();
  syncSettings();
  flash(['CHASE CAMERA', 'FAR CAMERA', 'BONNET CAMERA'][settings.view], 1000);
}

function flash(text: string, ms: number) {
  const el = $('hud-message');
  el.textContent = text;
  el.hidden = false;
  messageUntil = performance.now() + ms;
}

function finishRace() {
  finished = true;
  racing = false;
  worker?.postMessage({ type: 'pause', paused: true });
  worker?.postMessage({ type: 'telemetry' });
  $('r-mode').textContent = `TIME TRIAL COMPLETE · ${mode.toUpperCase()}`;
  $('r-track').textContent = $('setup-track').textContent ?? '';
  show('results');
}

// ---------- HUD ----------

const rpmBars: HTMLElement[] = [];
{
  const rpm = $('hud-rpm');
  for (let i = 0; i < 24; i++) {
    const b = document.createElement('i');
    b.style.height = `${8 + i * 0.75}px`;
    rpm.append(b);
    rpmBars.push(b);
  }
}
const tyreEls = all('#hud-tyres i');
let carDot: SVGCircleElement | null = null;
let mapTransform = (x: number, y: number) => [x, y];

function drawMaps() {
  if (centreline.length < 4) return;
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (let i = 0; i < centreline.length; i += 2) {
    minX = Math.min(minX, centreline[i]); maxX = Math.max(maxX, centreline[i]);
    minY = Math.min(minY, centreline[i + 1]); maxY = Math.max(maxY, centreline[i + 1]);
  }
  const scale = 88 / Math.max(maxX - minX, maxY - minY);
  const ox = 50 - ((minX + maxX) / 2) * scale;
  const oy = 50 + ((minY + maxY) / 2) * scale;
  mapTransform = (x, y) => [ox + x * scale, oy - y * scale];
  const pts: string[] = [];
  for (let i = 0; i < centreline.length; i += 2) {
    const [x, y] = mapTransform(centreline[i], centreline[i + 1]);
    pts.push(`${x.toFixed(1)},${y.toFixed(1)}`);
  }
  for (const id of ['setup-map', 'hud-map']) {
    const svg = $(id) as unknown as SVGSVGElement;
    svg.replaceChildren();
    const line = document.createElementNS(SVG, 'polygon');
    line.setAttribute('points', pts.join(' '));
    line.setAttribute('fill', 'none');
    line.setAttribute('stroke', id === 'hud-map' ? '#E8EAF0' : '#FF8A4C');
    line.setAttribute('stroke-width', id === 'hud-map' ? '4' : '5');
    line.setAttribute('stroke-linejoin', 'round');
    svg.append(line);
    const [sx, sy] = mapTransform(centreline[0], centreline[1]);
    const start = document.createElementNS(SVG, 'rect');
    start.setAttribute('x', String(sx - 3)); start.setAttribute('y', String(sy - 3));
    start.setAttribute('width', '6'); start.setAttribute('height', '6');
    start.setAttribute('fill', '#8FE0A8');
    svg.append(start);
    if (id === 'hud-map') {
      carDot = document.createElementNS(SVG, 'circle');
      carDot.setAttribute('r', '5');
      carDot.setAttribute('fill', '#FF8A4C');
      carDot.setAttribute('stroke', '#12142E');
      carDot.setAttribute('stroke-width', '2');
      svg.append(carDot);
    }
  }
}

let hudTick = 0;
function updateHud(s: Float32Array, now: number) {
  const lap = s[S.lap];
  const speed = settings.mph ? s[S.speed] * 0.621371 : s[S.speed];
  $('hud-speed').textContent = Math.round(Math.abs(speed)).toString();
  const gear = s[S.gear];
  $('hud-gear').textContent = gear === 0 ? 'N' : gear < 0 ? 'R' : String(gear);
  const rpm = s[S.rpm];
  const redline = s[S.redline] || 7500;
  const lit = Math.round((rpm / redline) * rpmBars.length);
  rpmBars.forEach((b, i) => {
    const zone = i >= rpmBars.length - 3 ? 'red' : i >= rpmBars.length - 7 && i < lit ? 'hi' : '';
    b.className = `${i < lit ? 'on' : ''} ${zone}`;
  });
  $('hud-rpm-text').textContent = `${Math.round(rpm / 50) * 50} RPM`;

  if (endlessSeed !== null) {
    updateEndlessHud(s);
  } else {
  // Lap and times.
  $('hud-lap').textContent = lap > 0 ? String(Math.min(lap, LAPS)) : '-';
  $('hud-time').textContent = lap > 0 ? fmtTime(s[S.lapTime]) : '0:00.00';
  $('hud-best').textContent = `BEST ${s[S.best] > 0 ? fmtTime(s[S.best]) : '-'}`;
  if (lap !== lastLap) {
    if (lastLap > 0 && s[S.last] > 0) {
      const best = s[S.best];
      const last = s[S.last];
      const d = $('hud-delta');
      const newGhost = ghost.lapFinished(last, Math.abs(last - best) < 1e-3);
      if (Math.abs(last - best) < 1e-3) {
        d.textContent = newGhost ? `NEW GHOST ${fmtTime(last)}` : lastLap === 1 ? `LAP ${fmtTime(last)}` : `NEW BEST ${fmtTime(last)}`;
        d.className = 'good small';
      } else {
        d.textContent = `+${(last - best).toFixed(2)} VS BEST`;
        d.className = 'warn small';
      }
    } else if (lastLap > 0) {
      ghost.lapFinished(s[S.last], false);
      $('hud-delta').textContent = 'LAP NOT COUNTED';
      $('hud-delta').className = 'warn small';
    }
    if (lastLap === 0 && lap === 1) flash('CLOCK RUNNING', 1200);
    lastLap = lap;
    if (racing && lap > LAPS) {
      if (onlineRace) flash('FINISHED! WAITING FOR THE OTHERS', 4000);
      else finishRace();
    }
  }
  $('hud-offtrack').hidden = !(lap > 0 && s[S.valid] < 0.5);
  }

  // Every few frames is plenty for the rest.
  if (++hudTick % 6) return;
  const l100 = s[S.l100];
  $('hud-fuel').textContent = l100 > 0 && l100 < 200 ? `${l100.toFixed(1)} L/100` : '-';
  tyreEls.forEach((el, i) => {
    const g = s[S.grip + i];
    el.className = g > 1.0 ? 'over' : g > 0.8 ? 'hi' : '';
  });
  if (mode === 'fun') {
    $('as-abs').className = `chip ${s[S.abs] > 0.5 ? 'active' : 'on'}`;
    $('as-tc').className = `chip ${s[S.tc] > 0.5 ? 'active' : 'on'}`;
    $('as-esc').className = 'chip on';
  }
  if (carDot) {
    const [x, y] = mapTransform(s[0], s[1]);
    carDot.setAttribute('cx', x.toFixed(1));
    carDot.setAttribute('cy', y.toFixed(1));
  }
  if (now > messageUntil) $('hud-message').hidden = true;
}

function fillPause() {
  if (!state) return;
  const s = state;
  if (endlessSeed !== null) {
    $('p-lap').textContent = `${(Math.max(0, s[S.road]) / 1000).toFixed(2)} KM`;
    $('p-best').textContent = `${(endlessBest / 1000).toFixed(1)} KM`;
  } else {
    $('p-lap').textContent = s[S.lap] > 0 ? `${Math.min(s[S.lap], LAPS)} / ${LAPS}` : '-';
    $('p-best').textContent = s[S.best] > 0 ? fmtTime(s[S.best]) : '-';
  }
  const top = settings.mph ? s[S.top] * 0.621371 : s[S.top];
  $('p-top').textContent = `${Math.round(top)} ${settings.mph ? 'MPH' : 'KM/H'}`;
  $('p-fuel').textContent = `${s[S.fuel].toFixed(2)} L`;
}

// ---------- Telemetry drawer and results ----------

interface Ledger {
  fuel_j: number; crank_work_j: number; engine_braking_j: number; clutch_j: number; drivetrain_j: number;
  tyre_slip_j: number; rolling_j: number; aero_drag_j: number; brakes_j: number; dampers_j: number; distance_m: number;
}
interface Telemetry {
  long_accel_g: number; lat_accel_g: number; energy: Ledger; litres_per_100km: number | null;
  wheels: { load_n: number; slip_ratio: number; slip_angle_deg: number; compression_m: number }[];
  balance_error_j: number; engine_efficiency: number | null;
}

const LOSSES: [keyof Ledger, string, string][] = [
  ['aero_drag_j', 'AIR DRAG', '#4CC2FF'],
  ['brakes_j', 'BRAKES', '#D8412F'],
  ['rolling_j', 'ROLLING', '#B6F04C'],
  ['tyre_slip_j', 'TYRE SLIP', '#F2B45A'],
  ['drivetrain_j', 'DRIVETRAIN', '#9E7BFF'],
  ['clutch_j', 'CLUTCH', '#FFB088'],
  ['dampers_j', 'DAMPERS', '#4FB3A5'],
];

function el(tag: string, cls = '', text = ''): HTMLElement {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

function fillTelemetry(t: Telemetry) {
  $('tele-g').textContent = `WHEELS · ${t.long_accel_g.toFixed(2)} G LONG · ${t.lat_accel_g.toFixed(2)} G LAT`;
  const names = ['FRONT LEFT', 'FRONT RIGHT', 'REAR LEFT', 'REAR RIGHT'];
  const wheels = t.wheels.map((w, i) => {
    const hi = Math.abs(w.slip_ratio) > 0.1 || Math.abs(w.slip_angle_deg) > 6;
    const box = el('div', `wheel${hi ? ' hi' : ''}`);
    box.append(
      el('span', 'label', names[i]),
      el('span', '', `LOAD ${(w.load_n / 1000).toFixed(2)} KN`),
      el('span', '', `SLIP ${(w.slip_ratio * 100).toFixed(1)}% · ${w.slip_angle_deg.toFixed(1)}°`),
      el('span', '', `TRAVEL ${(w.compression_m * 1000).toFixed(0)} MM`),
    );
    return box;
  });
  $('tele-wheels').replaceChildren(...wheels);
  const e = t.energy;
  const rows: [string, number, string][] = [['FUEL IN', e.fuel_j, '#E8EAF0'], ['CRANK WORK', e.crank_work_j, '#FF8A4C']];
  for (const [k, label, colour] of LOSSES) rows.push([label, e[k], colour]);
  const max = Math.max(1, ...rows.map((r) => Math.abs(r[1])));
  $('tele-energy').replaceChildren(...rows.map(([label, j, colour]) => {
    const row = el('div', 'energy-row');
    const track = el('div', 'bar-track');
    const fill = el('div', 'bar-fill');
    fill.style.width = `${clamp((Math.abs(j) / max) * 100, 0, 100)}%`;
    fill.style.background = colour;
    track.append(fill);
    row.append(el('span', '', label), track, el('span', 'right', (j / 1000).toFixed(1)));
    return row;
  }));
  const err = t.balance_error_j;
  const ok = Math.abs(err) < Math.max(50, e.fuel_j * 1e-4);
  $('tele-balance').textContent = `${ok ? 'CLOSES' : 'OFF'} · ${err.toFixed(1)} J`;
  $('tele-balance').className = ok ? 'good' : 'warn';
}

function fillResults(t: Telemetry) {
  const counted = laps.filter((l) => l > 0);
  const best = counted.length ? Math.min(...counted) : -1;
  const rows = [el('div', 'lap-row head')];
  rows[0].append(el('span', '', 'LAP'), el('span', '', 'TIME'), el('span', 'right', ''));
  laps.slice(0, LAPS).forEach((l, i) => {
    const r = el('div', `lap-row${l < 0 ? ' bad' : l === best ? ' best' : ''}`);
    r.append(el('span', '', String(i + 1)), el('span', '', fmtTime(Math.abs(l))),
      el('span', 'label right', l < 0 ? 'NOT COUNTED' : l === best ? 'BEST' : `+${(l - best).toFixed(2)}`));
    rows.push(r);
  });
  $('r-laps').replaceChildren(...rows);
  const total = laps.slice(0, LAPS).reduce((a, b) => a + Math.abs(b), 0);
  $('r-total').textContent = fmtTime(total);

  const e = t.energy;
  $('r-fuel').textContent = state ? `${state[S.fuel].toFixed(2)} L` : '-';
  $('r-l100').textContent = t.litres_per_100km ? `${t.litres_per_100km.toFixed(1)} L` : '-';
  $('r-eff').textContent = t.engine_efficiency ? `${(t.engine_efficiency * 100).toFixed(0)}%` : '-';

  // Where the fuel went: engine heat, then each loss downstream of the crank.
  const parts: [string, number, string][] = [['ENGINE HEAT', Math.max(0, e.fuel_j - e.crank_work_j - e.engine_braking_j), '#4A5268']];
  for (const [k, label, colour] of LOSSES) parts.push([label, Math.max(0, e[k]), colour]);
  const sum = parts.reduce((a, p) => a + p[1], 0) || 1;
  $('r-split').replaceChildren(...parts.filter((p) => p[1] / sum > 0.002).map(([label, j, colour]) => {
    const seg = el('i');
    seg.style.flex = String(j / sum);
    seg.style.background = colour;
    seg.title = `${label} ${((j / sum) * 100).toFixed(1)}%`;
    return seg;
  }));
  $('r-split').setAttribute('aria-label', parts.map(([l, j]) => `${l} ${((j / sum) * 100).toFixed(0)}%`).join(', '));
  $('r-legend').replaceChildren(...parts.map(([label, j, colour]) => {
    const s = el('span');
    const sw = el('i');
    sw.style.background = colour;
    s.append(sw, `${label} ${((j / sum) * 100).toFixed(1)}%`);
    return s;
  }));
  const losses = LOSSES.map(([k, label]) => [label, e[k]] as [string, number]).sort((a, b) => b[1] - a[1]);
  $('r-hint').textContent = `Most of the work at the wheels went to ${losses[0][0].toLowerCase()}, then ${losses[1][0].toLowerCase()}. ` +
    'Smoother braking and less wheelspin keep more of the fuel moving the car.';
}

// ---------- Drawers: look and telemetry ----------

let teleTimer = 0;
function toggleDrawer(name: 'look' | 'telemetry') {
  const d = $(name);
  const open = d.hidden;
  closeDrawers();
  if (!open) return;
  d.hidden = false;
  if (name === 'look') fillLook();
  if (name === 'telemetry') {
    worker?.postMessage({ type: 'telemetry' });
    teleTimer = window.setInterval(() => worker?.postMessage({ type: 'telemetry' }), 250);
  }
}

function closeDrawers() {
  $('look').hidden = true;
  $('telemetry').hidden = true;
  clearInterval(teleTimer);
}

$('look-close').onclick = closeDrawers;
$('tele-close').onclick = closeDrawers;

type Dial = [key: string, label: string, min: number, max: number, step: number];
const DIALS: Dial[] = [
  ['pixel_size', 'PIXEL SIZE', 1, 12, 1],
  ['dither', 'DITHER', 0, 1, 0.05],
  ['outline', 'OUTLINE', 0, 2, 1],
  ['outline_strength', 'OUTLINE DARKNESS', 0, 1, 0.05],
  ['light_steps', 'LIGHT STEPS', 0, 8, 1],
  ['ambient', 'SHADOW LIGHT', 0, 1, 0.05],
  ['sun_elevation_deg', 'SUN HEIGHT', 2, 89, 1],
  ['sun_azimuth_deg', 'SUN DIRECTION', 0, 359, 1],
  ['fog_density', 'FOG', 0, 0.01, 0.0005],
  ['saturation', 'SATURATION', 0, 2, 0.05],
  ['contrast', 'CONTRAST', 0.5, 1.5, 0.05],
  ['fov_deg', 'FIELD OF VIEW', 35, 90, 1],
];

let style: Record<string, unknown> = {};

function applyStyle() {
  if (!game) return;
  try {
    game.set_style(JSON.stringify(style));
    save('apex.style', game.style_json());
  } catch (e) {
    console.warn('style rejected', e);
  }
}

function fillLook() {
  if (!game) return;
  style = JSON.parse(game.style_json());
  const presets = Game.preset_names();
  $('look-presets').replaceChildren(...presets.map((name) => {
    const b = el('button', 'chip-btn', name.toUpperCase()) as HTMLButtonElement;
    b.setAttribute('aria-pressed', String(String(style.name).toLowerCase() === name));
    b.onclick = () => {
      const json = Game.preset(name);
      if (!json) return;
      style = JSON.parse(json);
      applyStyle();
      fillLook();
    };
    return b;
  }));
  const palette = (style.palette as string[]) ?? [];
  $('look-swatches').replaceChildren(...palette.map((c) => {
    const i = el('i');
    i.style.background = c;
    return i;
  }));
  $('look-count').textContent = palette.length ? String(palette.length) : 'FULL';
  $('look-dials').replaceChildren(...DIALS.map(([key, label, min, max, step]) => {
    const row = el('div', 'row gap-10 dial');
    const id = `dial-${key}`;
    const lab = el('label', 'w112', label) as HTMLLabelElement;
    lab.htmlFor = id;
    const input = document.createElement('input');
    Object.assign(input, { type: 'range', id, min: String(min), max: String(max), step: String(step), value: String(style[key] ?? min) });
    input.style.flex = '1';
    const out = el('span', 'w44 right', fmtDial(Number(style[key] ?? min), step));
    input.oninput = () => {
      style[key] = Number(input.value);
      style.name = 'Custom';
      out.textContent = fmtDial(Number(input.value), step);
      applyStyle();
      for (const b of all('#look-presets .chip-btn')) b.setAttribute('aria-pressed', 'false');
    };
    row.append(lab, input, out);
    return row;
  }));
}

function fmtDial(v: number, step: number) {
  return step >= 1 ? String(Math.round(v)) : step < 0.001 ? v.toFixed(4) : v.toFixed(2);
}

$('look-reset').onclick = () => {
  style = JSON.parse(Game.preset('arcade') ?? '{}');
  applyStyle();
  fillLook();
};
$('look-save').onclick = () => {
  if (!game) return;
  const blob = new Blob([JSON.stringify(JSON.parse(game.style_json()), null, 2)], { type: 'application/json' });
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = 'apex-style.json';
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
};

// ---------- Controls and settings screen ----------

const KEYMAP: Record<string, [string, string][]> = {
  keyboard: [['THROTTLE', 'W / UP'], ['BRAKE', 'S / DOWN'], ['STEER', 'A D / LEFT RIGHT'], ['HANDBRAKE', 'SPACE'],
    ['SHIFT UP', 'E'], ['SHIFT DOWN', 'Q'], ['CLUTCH (HOLD)', 'C'], ['CAMERA', 'V'], ['BACK ON TRACK', 'R'],
    ['LOOK PANEL', 'L'], ['TELEMETRY', 'T'], ['PAUSE', 'ESC']],
  gamepad: [['THROTTLE', 'RIGHT TRIGGER'], ['BRAKE', 'LEFT TRIGGER'], ['STEER', 'LEFT STICK'], ['HANDBRAKE', 'A'],
    ['SHIFT UP', 'RIGHT BUMPER'], ['SHIFT DOWN', 'LEFT BUMPER'], ['CLUTCH (HOLD)', 'X'], ['CAMERA', 'Y'],
    ['LOOK PANEL', 'SELECT'], ['PAUSE', 'START']],
};

function showKeymap(device: string) {
  for (const b of all('[data-device]')) b.setAttribute('aria-pressed', String(b.dataset.device === device));
  $('keymap').replaceChildren(...KEYMAP[device].map(([action, key]) => {
    const r = el('div', 'kv line');
    r.append(el('span', '', action), el('span', 'keycap', key));
    return r;
  }));
}

function syncSettings() {
  for (const b of all('[data-view]')) b.setAttribute('aria-pressed', String(Number(b.dataset.view) === settings.view));
  $<HTMLInputElement>('set-steer').value = String(settings.steer);
  $('set-steer-v').textContent = `${settings.steer.toFixed(2)}x`;
  $<HTMLInputElement>('set-mph').checked = settings.mph;
  $<HTMLInputElement>('set-fps').checked = settings.fps;
  $<HTMLInputElement>('set-touch').checked = settings.touch;
  $('hud-unit').textContent = settings.mph ? 'MPH' : 'KM/H';
  $('fps').hidden = !settings.fps;
  $('touch').hidden = !settings.touch;
  $<HTMLInputElement>('set-sound').checked = settings.sound;
  $<HTMLInputElement>('set-ghost').checked = settings.ghost;
  $<HTMLInputElement>('set-line').checked = settings.line;
  $<HTMLInputElement>('set-volume').value = String(settings.volume);
  audio.setVolume(settings.volume);
}

for (const b of all('[data-device]')) b.onclick = () => showKeymap(b.dataset.device!);
for (const b of all('[data-view]')) b.onclick = () => {
  settings.view = Number(b.dataset.view);
  game?.set_view(settings.view);
  saveSettings();
  syncSettings();
};
$<HTMLInputElement>('set-steer').oninput = (e) => {
  settings.steer = Number((e.target as HTMLInputElement).value);
  saveSettings();
  syncSettings();
};
$<HTMLInputElement>('set-volume').oninput = (e) => {
  settings.volume = Number((e.target as HTMLInputElement).value);
  saveSettings();
  syncSettings();
};
// Browsers only allow sound after a click or key press, so turning it on is a good moment to start it.
$('set-sound').addEventListener('change', () => {
  if (settings.sound) void audio.start();
});
$('clear-ghost').onclick = () => {
  ghost.use(buildId, mode, trackKey);
  ghost.clear();
  $('clear-ghost').textContent = 'GHOST CLEARED';
};
for (const [id, key] of [['set-mph', 'mph'], ['set-fps', 'fps'], ['set-touch', 'touch'], ['set-sound', 'sound'], ['set-ghost', 'ghost'], ['set-line', 'line']] as const) {
  $<HTMLInputElement>(id).onchange = (e) => {
    settings[key] = (e.target as HTMLInputElement).checked;
    saveSettings();
    syncSettings();
  };
}
$('controls-back').onclick = () => show(controlsReturn);

// ---------- Buttons ----------

for (const b of all('[data-go]')) {
  b.addEventListener('click', () => {
    const to = b.dataset.go!;
    if (to === 'look-menu') {
      toggleDrawer('look');
      return;
    }
    if (to === 'controls') controlsReturn = screen === 'pause' ? 'pause' : 'title';
    if (to === 'setup' && finished) quit();
    if (to === 'setup' && screen === 'title') pickEndless(false);
    if (to === 'garage') { garage.mode = mode; garage.open(); }
    show(to);
  });
}
for (const b of all('[data-action]')) {
  b.addEventListener('click', () => {
    switch (b.dataset.action) {
      case 'resume': togglePause(); break;
      case 'restart': if (endlessSeed !== null) startEndless(); else startRace(); break;
      case 'quit': quit(); break;
      case 'look': toggleDrawer('look'); break;
      case 'telemetry': toggleDrawer('telemetry'); break;
    }
  });
}
for (const c of all('.mode-card')) c.addEventListener('click', () => setMode(c.dataset.mode!));
$('start').onclick = start;
$('title-endless').onclick = () => { pickEndless(true); show('setup'); };
$('g-fit').onclick = () => void garage.fit();
$('g-stock').onclick = () => garage.stock();
const fileInput = $<HTMLInputElement>('g-file');
$('g-import').onclick = () => fileInput.click();
$('title-import').onclick = () => { garage.mode = mode; garage.open(); show('garage'); fileInput.click(); };
fileInput.onchange = () => {
  if (fileInput.files?.length) void garage.import(fileInput.files);
  fileInput.value = '';
};
$('pause-btn').onclick = togglePause;

// ---------- Tracks: pick, edit, save and share ----------

/// The track being driven, as a track file; empty means the built-in test loop.
let trackJson = '';
/// The track layout's fingerprint for ghosts; empty for the test loop.
let trackKey = '';
let stockTracks: TrackFile[] = [];
let savedTracks = loadSaved();
/// The track open in the editor, and whether it is one of the built-in tracks (edits then make a copy).
let editing: TrackFile | null = null;
let editingOk = false;
let tracksDirty = false;
const editor = new TrackEditor($<HTMLCanvasElement>('t-canvas'));

const isStock = (t: TrackFile) => stockTracks.some((s) => s.id === t.id);
const currentId = () => store<string>('apex.track', '');

async function checkTrack(t: TrackFile): Promise<{ ok: boolean; problems: string[]; length_m: number }> {
  return JSON.parse(await garageCall('track-check', JSON.stringify(t)));
}

/// Drive on `t` from now on (the built-in test loop when it is the stock track).
async function useTrack(t: TrackFile) {
  const r = await checkTrack(t);
  if (!r.ok) return false;
  pickEndless(false);
  const stock = stockTracks[0] && t.id === stockTracks[0].id;
  trackJson = stock ? '' : JSON.stringify(t);
  trackKey = stock ? '' : shapeKey(t);
  save('apex.track', t.id);
  try { game?.set_track(JSON.stringify(t)); } catch (e) { console.warn('could not draw this track:', e); }
  $('setup-track').textContent = t.name.toUpperCase();
  $('setup-track-line').textContent = stock
    ? 'About 1.1 km, 11 m wide, kerbs on every tight corner. Asphalt, kerbs and grass each grip differently.'
    : `${(r.length_m / 1000).toFixed(2)} km, ${t.width_m} m wide, ${t.control_points.length} corners. Your track: kerbs go on the tight corners.`;
  if (!racing) worker?.postMessage({ type: 'start', mode: 'fun', vehicle, track: trackJson });
  return true;
}

async function initTracks() {
  try {
    stockTracks = JSON.parse(await garageCall('tracks')) as TrackFile[];
    const id = currentId();
    const pick = savedTracks.find((t) => t.id === id);
    if (pick) await useTrack(pick);
    const m = location.hash.match(/^#track=(.+)$/);
    if (m) {
      history.replaceState(null, '', location.pathname + location.search);
      const t = await decodeShare(m[1]);
      const have = savedTracks.find((s) => shapeKey(s) === shapeKey(t));
      const add = have ?? t;
      if (!have) { savedTracks.push(t); storeSaved(savedTracks); }
      if (await useTrack(add)) {
        editing = add;
        trackNote = `Shared track "${add.name}" loaded. Press DRIVE THIS TRACK to race it.`;
        show('tracks');
      } else {
        show('tracks');
        setTrackStatus('That shared track has problems and cannot be driven.', true);
      }
    }
  } catch (e) {
    console.warn('tracks unavailable:', e);
  }
}

function setTrackStatus(text: string, bad: boolean) {
  const el = $('t-status');
  el.textContent = text;
  el.classList.toggle('bad', bad);
}

function openTracks() {
  if (!editing) {
    const id = currentId();
    editing = savedTracks.find((t) => t.id === id) ?? stockTracks[0] ?? null;
  }
  fillTrackList();
  if (editing) openInEditor(editing);
}

function leaveTracks() {
  if (tracksDirty && editing && editingOk && editing.id === currentId()) void useTrack(editing);
  tracksDirty = false;
}

function openInEditor(t: TrackFile) {
  editing = t;
  editor.open(isStock(t) ? structuredClone(t) : t);
  $<HTMLInputElement>('t-name').value = t.name;
  $<HTMLInputElement>('t-width').value = String(t.width_m);
  $('t-width-val').textContent = `${t.width_m} M`;
  $<HTMLButtonElement>('t-delete').disabled = isStock(t);
  fillTrackList();
  void validateEditing();
}

function fillTrackList() {
  const list = $('t-list');
  list.replaceChildren();
  for (const t of [...stockTracks, ...savedTracks]) {
    const b = el('button', 'chip-btn', t.name.toUpperCase() + (isStock(t) ? ' · BUILT IN' : ''));
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-pressed', String(t === editing));
    b.onclick = () => openInEditor(t);
    list.append(b);
  }
}

let checkSeq = 0;
/// Shown instead of the usual "ready" line after the next check, e.g. when a shared track was just loaded.
let trackNote = '';
async function validateEditing() {
  const t = editing;
  if (!t) return;
  const seq = ++checkSeq;
  const r = await checkTrack(t);
  if (seq !== checkSeq) return;
  editingOk = r.ok;
  $<HTMLButtonElement>('t-drive').disabled = !r.ok;
  $<HTMLButtonElement>('t-share').disabled = !r.ok;
  if (r.ok) setTrackStatus(trackNote || `${(r.length_m / 1000).toFixed(2)} km round. Ready to drive.`, false);
  else setTrackStatus(`Can't drive this yet: ${r.problems.join('; ')}.`, true);
  trackNote = '';
}

/// An edit to a built-in track makes it your own copy first (the editor already holds a copy of it).
function ownEditing(): TrackFile | null {
  if (!editing || !editor.track) return null;
  if (isStock(editing)) {
    const copy = editor.track;
    copy.id = `my-${Date.now().toString(36)}`;
    copy.name = `${editing.name} (COPY)`;
    savedTracks.push(copy);
    editing = copy;
    $<HTMLInputElement>('t-name').value = copy.name;
    $<HTMLButtonElement>('t-delete').disabled = false;
  }
  return editing;
}

function trackEdited() {
  storeSaved(savedTracks);
  tracksDirty = true;
  fillTrackList();
  void validateEditing();
}

editor.onChange = () => {
  ownEditing();
  trackEdited();
};
$('t-name').oninput = () => {
  const t = ownEditing();
  if (!t) return;
  t.name = $<HTMLInputElement>('t-name').value.trim() || 'MY TRACK';
  trackEdited();
};
$('t-width').oninput = () => {
  const t = ownEditing();
  if (!t) return;
  t.width_m = Number($<HTMLInputElement>('t-width').value);
  $('t-width-val').textContent = `${t.width_m} M`;
  editor.draw();
  trackEdited();
};
// Hills: the selected corner's height. The road is level across and follows a smooth curve through the heights.
const heightLabel = (h: number) => `${h > 0 ? '+' : ''}${h} M`;
editor.onSelect = (i) => {
  const input = $<HTMLInputElement>('t-height');
  input.disabled = i < 0;
  input.value = String(editor.selectedHeight());
  $('t-height-val').textContent = i < 0 ? 'PICK A CORNER' : heightLabel(editor.selectedHeight());
};
$('t-height').oninput = () => {
  const h = Number($<HTMLInputElement>('t-height').value);
  $('t-height-val').textContent = heightLabel(h);
  editor.setHeight(h);
};
$('t-new').onclick = () => {
  const t = newTrack();
  savedTracks.push(t);
  storeSaved(savedTracks);
  openInEditor(t);
};
$('t-remove').onclick = () => editor.removeSelected();
$('t-start').onclick = () => editor.startHere();
$('t-reverse').onclick = () => editor.reverse();
$('t-fit').onclick = () => editor.fit();
$('t-delete').onclick = () => {
  if (!editing || isStock(editing)) return;
  const gone = editing;
  savedTracks = savedTracks.filter((t) => t !== gone);
  storeSaved(savedTracks);
  if (gone.id === currentId() && stockTracks[0]) void useTrack(stockTracks[0]);
  if (stockTracks[0]) openInEditor(stockTracks[0]);
};
$('t-share').onclick = async () => {
  if (!editing || !editingOk) return;
  const link = await shareLink(editing);
  try {
    await navigator.clipboard.writeText(link);
    setTrackStatus('Share link copied. Anyone who opens it gets this track.', false);
  } catch {
    setTrackStatus(`Share link: ${link}`, false);
  }
};
$('t-drive').onclick = async () => {
  if (!editing) return;
  tracksDirty = false;
  if (await useTrack(editing)) show('setup');
};

// ---------- Online racing ----------

let room: OnlineRoom | null = null;
let onlineRace = false;
let desyncShown = false;
let orderAt = 0;
let lastResults: Standing[] = [];

function setOnlineStatus(text: string, bad = false) {
  const el = $('o-status');
  el.textContent = text;
  el.classList.toggle('bad', bad);
}

function li(cells: [string, string, string], cls = ''): HTMLElement {
  const item = el('li', cls);
  item.append(el('span', '', cells[0]), el('span', 'sub', cells[1]), el('span', '', cells[2]));
  return item;
}

function openOnline() {
  const code = location.hash.match(/^#room=([A-Za-z0-9]{4,12})$/)?.[1];
  if (code) $<HTMLInputElement>('o-code').value = code.toUpperCase();
  $<HTMLInputElement>('o-name').value = store<string>('apex.nick', '');
  if (!serverUrl()) setOnlineStatus('Online racing is not switched on for this copy of the game yet (no server is set up).', true);
  fillLobby();
}

function joinRoom(code: string) {
  if (!serverUrl()) return;
  const name = $<HTMLInputElement>('o-name').value.trim();
  if (!name) { setOnlineStatus('Pick a nickname first.', true); $('o-name').focus(); return; }
  save('apex.nick', name);
  room?.leave();
  const r = new OnlineRoom(code.toUpperCase());
  room = r;
  const current = trackJson ? (JSON.parse(trackJson) as { name: string }).name : 'Garage Test Loop';
  r.onRoom = (s) => {
    fillLobby();
    if (s.phase === 'lobby' && screen !== 'online' && !racing) show('online');
  };
  r.onGo = (inMs, grid) => void goOnline(inMs, grid);
  r.onKick = (tick, k) => worker?.postMessage({ type: 'kick', tick, k });
  r.onLap = (l) => {
    if (!onlineRace) return;
    if (l.id !== r.me) flash(`${l.name.toUpperCase()} ${l.finished ? 'FINISHED' : `LAP ${l.lap}`} ${fmtTime(l.time)}`, 1800);
  };
  r.onResults = (order) => {
    lastResults = order;
    racing = false;
    worker?.postMessage({ type: 'start', mode: 'fun', vehicle, track: trackJson });
    endOnlineRace();
    fillLobby();
    show('online');
  };
  r.onBoard = (b) => fillBoard(b);
  r.onSelf = (tick, x, y) => worker?.postMessage({ type: 'check', tick, x, y });
  r.onError = (msg) => setOnlineStatus(msg, true);
  r.onClose = () => {
    if (room !== r) return;
    room = null;
    if (onlineRace) quit();
    setOnlineStatus('Disconnected from the room.', true);
    fillLobby();
  };
  r.connect({ name, vehicle, build: buildId, track: trackJson, trackName: current, mode, laps: 3 });
  history.replaceState(null, '', `${location.pathname}${location.search}#room=${r.code}`);
  setOnlineStatus(`Joining room ${r.code}…`);
}

function leaveRoom() {
  room?.leave();
  room = null;
  lastResults = [];
  history.replaceState(null, '', location.pathname + location.search);
  fillLobby();
}

/// The race starts in `inMs`: lay out the room's track, then start the physics on the dot.
async function goOnline(inMs: number, grid: number[]) {
  const r = room;
  if (!r?.room || !worker) return;
  const s = r.room;
  const me = s.players.find((p) => p.id === r.me);
  if (!me?.racing) { setOnlineStatus('A race started; you will join the next one.'); return; }
  onlineRace = true;
  desyncShown = false;
  finished = false;
  paused = false;
  racing = false;
  LAPS = s.laps;
  lastLap = 0;
  laps = [];
  steer = 0;
  try { game?.set_track(s.track || JSON.stringify(stockTracks[0])); } catch (e) { console.warn(e); }
  mode = s.mode;
  $('hud-laps').textContent = `/${LAPS}`;
  $('hud-mode').textContent = `${mode.toUpperCase()} MODE · ONLINE`;
  $('hud-assists').hidden = mode !== 'fun';
  $('hud-delta').textContent = '';
  $('hud-order').hidden = false;
  show('hud');
  if (settings.sound) void audio.start();
  const t0 = performance.now();
  const count = () => {
    const left = Math.ceil((inMs - (performance.now() - t0)) / 1000);
    if (left > 0) { flash(String(left), 900); setTimeout(count, 250); }
  };
  count();
  setTimeout(() => {
    if (room !== r || !onlineRace) return;
    racing = true;
    const slot = Math.max(0, grid.indexOf(r.me));
    worker!.postMessage({ type: 'start', mode: s.mode, vehicle, track: s.track, online: true, slot });
    flash('GO!', 1200);
  }, inMs);
}

function endOnlineRace() {
  onlineRace = false;
  $('hud-order').hidden = true;
  game?.set_others(new Float32Array(0));
  // Back to the player's own track for everything else.
  try { game?.set_track(trackJson || JSON.stringify(stockTracks[0])); } catch (e) { console.warn(e); }
}

function fillOrder() {
  const list = $('hud-order');
  list.replaceChildren();
  room?.order.forEach((o, i) => {
    const item = el('li', o.id === room!.me ? 'me' : '');
    const swatch = el('i');
    const [r, g, b] = o.id === room!.me ? [0.85, 0.16, 0.14] : paintFor(o.id);
    swatch.style.background = `rgb(${r * 255},${g * 255},${b * 255})`;
    item.append(el('span', '', `${i + 1}`), swatch, el('span', '', o.name.toUpperCase()), el('span', 'dim', o.finish ? fmtTime(o.finish) : `L${Math.min(o.laps + 1, LAPS)}`));
    list.append(item);
  });
}

function fillLobby() {
  const r = room;
  const s = r?.room;
  $('o-join').hidden = !!s;
  $('o-lobby').hidden = !s;
  $('o-invite').hidden = !s;
  $('o-title').textContent = s ? `ROOM ${r!.code}` : 'ONLINE';
  if (!r || !s) return;
  setOnlineStatus(s.phase === 'lobby' ? (r.isHost ? 'You are the host: start when everyone is in.' : 'Connected.') : s.phase === 'results' ? 'Race over. Back to the lobby shortly.' : 'Race in progress.');
  $('o-track').textContent = s.trackName.toUpperCase();
  $('o-mode').textContent = s.mode.toUpperCase();
  $('o-board-mode').textContent = s.mode.toUpperCase();
  $('o-laps').textContent = String(s.laps);
  const players = $('o-players');
  players.replaceChildren(...s.players.map((p, i) => li([
    `${i + 1}`,
    `${p.name.toUpperCase()}${p.id === r.me ? ' (YOU)' : ''}${p.id === s.host ? ' · HOST' : ''} · ${p.car}`,
    p.racing ? (p.build === 'stock' ? 'STOCK' : 'MODIFIED') : 'WATCHING',
  ], p.id === r.me ? 'me' : '')));
  $('o-results').hidden = !lastResults.length;
  $('o-results-list').replaceChildren(...lastResults.map((o, i) => li([
    `${i + 1}`,
    `${o.name.toUpperCase()} · best lap ${o.best ? fmtTime(o.best) : '-'}`,
    o.finish ? fmtTime(o.finish) : 'DNF',
  ], o.id === r.me ? 'me' : '')));
  $('o-start').hidden = !r.isHost || s.phase !== 'lobby';
  $('o-wait').hidden = r.isHost || s.phase !== 'lobby';
  fillBoard(r.board);
}

function fillBoard(b: Board) {
  const list = b[room?.room?.mode ?? mode] ?? [];
  $('o-board').replaceChildren(...(list.length
    ? list.slice(0, 10).map((e, i) => li([`${i + 1}`, `${e.name.toUpperCase()} · ${e.car}${e.build === 'stock' ? '' : ' (MODIFIED)'}`, fmtTime(e.time)]))
    : [el('li', 'sub', 'No laps yet. Set the first one.')]));
}

$('o-back').onclick = () => { leaveRoom(); show('title'); };
$('o-create').onclick = () => joinRoom(newRoomCode());
$('o-join-btn').onclick = () => {
  const code = $<HTMLInputElement>('o-code').value.trim();
  if (/^[A-Za-z0-9]{4,12}$/.test(code)) joinRoom(code);
  else setOnlineStatus('Room codes are 4 to 12 letters and numbers.', true);
};
$('o-start').onclick = () => room?.send({ t: 'start' });
$('o-invite').onclick = async () => {
  if (!room) return;
  const link = `${location.origin}${location.pathname}${location.search}#room=${room.code}`;
  try { await navigator.clipboard.writeText(link); setOnlineStatus('Invite link copied. Send it to your friends.'); } catch { setOnlineStatus(`Invite link: ${link}`); }
};

// ---------- Frame loop ----------

function sizeCanvas() {
  const w = Math.max(1, Math.round(canvas.clientWidth));
  const h = Math.max(1, Math.round(canvas.clientHeight));
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  return [w, h];
}

let lastFrame = performance.now();
let fpsCount = 0;
let fpsSince = lastFrame;
let controlsSent = 0;

/// The ghost runs on race time, not lap time, so it loops straight into its next lap instead of vanishing at the
/// line while you are still finishing yours. A new ghost starts alongside you at the start of your next lap.
let liveLine: LiveLine | null = null;
let lineAt = 0;

let ghostClock = { lap: 0, lastT: 0, base: 0, start: 0 };
let ghostBest: number | null = null;
function ghostTime(lap: number, t: number): number {
  const c = ghostClock;
  if (lap !== c.lap) {
    if (c.lap > 0) c.base += c.lastT;
    c.lap = lap;
  }
  c.lastT = t;
  const race = c.base + t;
  if (ghost.bestTime !== ghostBest) {
    ghostBest = ghost.bestTime;
    c.start = race;
  }
  return race - c.start;
}

function loop(now: number) {
  requestAnimationFrame(loop);
  const dt = Math.min((now - lastFrame) / 1000, 0.1);
  lastFrame = now;

  if (worker) {
    if (isDriving()) worker.postMessage(readControls(dt));
    else if ((!racing || (onlineRace && paused)) && now - controlsSent > 200) {
      worker.postMessage(idleControls);
      controlsSent = now;
    }
  }
  pollPadMenus();

  if (!game) return;
  if (state) {
    game.set_state(state);
    if (screen === 'hud') updateHud(state, now);
    const driving = racing && !finished;
    audio.update(state[S.rpm], state[S.throttle], driving && !paused && settings.sound);
    game.show_racing_line(settings.line && racing);
    // Recolour the line ahead about ten times a second as your speed changes.
    if (settings.line && driving && liveLine && now - lineAt > 100) {
      lineAt = now;
      const pts = liveLine.update(state[0], state[1], Math.abs(state[S.speed]) / 3.6);
      if (pts) game.set_racing_line(pts);
    }
    if (onlineRace && room) {
      game.set_others(room.others(now));
      game.set_ghost(new Float32Array(0));
      if (now - orderAt > 250) { orderAt = now; fillOrder(); }
    } else if (driving && state[S.lap] > 0) {
      const t = state[S.lapTime];
      if (!paused) ghost.record(t, state);
      game.set_ghost(settings.ghost ? ghost.pose(ghostTime(state[S.lap], t)) : new Float32Array(0));
    } else {
      game.set_ghost(new Float32Array(0));
    }
  }
  const [w, h] = sizeCanvas();
  if (screen === 'garage') framePreview();
  const res = game.frame(w, h, paused ? 0 : dt);

  fpsCount++;
  if (now - fpsSince > 500) {
    if (settings.fps) $('fps').textContent = `${Math.round((fpsCount * 1000) / (now - fpsSince))} FPS · ${res[0]}x${res[1]}`;
    if (!$('look').hidden) $('look-res').textContent = `${res[0]} x ${res[1]}`;
    fpsCount = 0;
    fpsSince = now;
  }
}

// ---------- Go ----------

// For automated browser tests only: ?test exposes a way to end the race early.
if (new URLSearchParams(location.search).has('test')) {
  (window as unknown as { apexTest: object }).apexTest = { finishRace };
}

setMode(mode);
showKeymap('keyboard');
syncSettings();
boot();
