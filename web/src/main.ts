// The page: screens, input, the HUD, and the frame loop. The physics runs in sim-worker.ts; the renderer is
// the apex-web wasm module. Everything here is plain DOM, so menus cost nothing while driving.
import { photoGestures } from './photo.ts';
import { inject } from '@vercel/analytics';
import init, { Game } from './pkg/apex_web.js';
import { EngineAudio, type SoundProfile } from './audio';
import {
  type Curves, type WheelMap, type Feel, DEFAULT_CURVES, Calibration, LogitechFfb, curve, stick, axisAmount, wheelSteer,
  looksLikeWheel, rumble, playRumble, wheelForce, hidAvailable,
} from './input';
import { CinemaUi, titleFor } from './cinema.ts';
import { Governor, pixelStep, effectsFor, shadowsAt, type Quality } from './quality.ts';
import { MenuAudio } from './menu-audio.ts';
import { DriveMusic } from './drive-music.ts';
import { TapeDeck } from './tape.ts';
import { parseFlow, FlowHud } from './flow-hud.ts';
import { dawnCard, booksFromState, readMemory } from './dawn.ts';
import { chaseOrbit, glide, GLIDE_S, headingOf, titleOrbit, type Orbit } from './title.ts';
import { NightMeter, physicsTopic, physicsLesson, type NightMeasures } from './lessons.ts';
import { OwnMusic, BESIDE_ENGINE } from './own-music.ts';
import { LiveRadio, STATIONS, station, credit, setPlaylists, playlists, handleFrom, loadPlaylists } from './live-radio.ts';
import { MusicPanel, type PlayerView } from './player.ts';
import { worldCode, worldFromUrl, worldLink } from './world-code.ts';
import { drawRunCard } from './run-card.ts';
import { readFork, readPicked, forkSign, lateral, takesRight, record, fitter, REGION_COLOURS, ANNOUNCE_M, type Fork, type MapPoint, type Taken } from './forks.ts';
import { setupSheet, pick, changes, partsFor, readSetup, figures, downforceKg, type Setup } from './garage.ts';
import { GaragePerfCache, isPerfCancelled } from './garage-perf.ts';
import { worldStart, worldPump, worldStats } from './world-build.ts';
import { skyFor, advanceNight, chapterAt, clockText, nightDone, NIGHT_START, type Sky } from './journey.ts';
import { SpeedLines } from './speed-fx.ts';
import { Moments, momentAt, STRETCH_M, MOMENT_NAMES, type MomentKind } from './moments.ts';
import { treeLayout } from './tree.ts';
import { tyreVoice, roadVoice, limitCue, shiftOf } from './drive-feel.ts';
import { TouchControls, buzz, type TouchSteer } from './touch.ts';
import { type Assists, modeAssists } from './assists.ts';
import { notify, watchNetwork } from './notice.ts';
import { Roadside, parsePlaces, albumKeys, stampLabel, Kind, LOW_L, LIMP_THROTTLE } from './roadside.ts';
import { loadObject, loadArray, loadNumber, loadString, saveValue, createDeferredSaver } from './storage.ts';
import { runBoot } from './boot.ts';
import { paintMap, placeLabels, readMarks, spanText, toMap, fromMap, pickPlace, zoomStep, MAP_PX, SPANS, type MapSource, type View, type Place, type Label } from './world-map.ts';
import { GreatRuns, readGreatRoad, type Best } from './greatroads.ts';
import { readRuns, drawMini, goalLine, MINI_PX, MINI_M, type Run, type LandGrid } from './minimap.ts';
import { readWonders, landAreas, markFound, parseFound, wonderKey, FOUND_M, KINDS, type WonderAt } from './wonders.ts';
import { deviceFor, guideDue, guideRows, guideUp, GUIDE_GOAL } from './guide.ts';

// Initialize Vercel Web Analytics
inject();
watchNetwork();

// Activate the preloaded Google Fonts stylesheet without render-blocking HTML parse or violating CSP.
const fontsLink = document.getElementById('fonts-css') as HTMLLinkElement | null;
if (fontsLink && fontsLink.rel !== 'stylesheet') fontsLink.rel = 'stylesheet';

// ---------- Small helpers ----------

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const all = <T extends Element = HTMLElement>(sel: string, root: ParentNode = document) =>
  Array.from(root.querySelectorAll(sel)) as T[];
const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));

// ---------- Modal dialog focus trap & restoration ----------

const FOCUSABLE = 'button:not([disabled]):not([hidden]), a[href], input:not([disabled]):not([hidden]), select:not([disabled]):not([hidden]), textarea:not([disabled]):not([hidden]), [tabindex]:not([tabindex="-1"])';
const dialogStack: { el: HTMLElement; opener: HTMLElement | null }[] = [];

function visibleFocusables(root: HTMLElement): HTMLElement[] {
  return all<HTMLElement>(FOCUSABLE, root).filter((el) => !el.closest('[hidden]') && el.offsetParent !== null);
}

function pushDialog(el: HTMLElement, focusEl?: HTMLElement | null) {
  const existing = dialogStack.findIndex((d) => d.el === el);
  if (existing >= 0) {
    const [entry] = dialogStack.splice(existing, 1);
    dialogStack.push(entry);
  } else {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialogStack.push({ el, opener });
  }
  if (!isTouch) {
    const target = (focusEl && !focusEl.closest('[hidden]') && !(focusEl as HTMLButtonElement).disabled ? focusEl : null)
      ?? visibleFocusables(el)[0];
    target?.focus({ preventScroll: true });
  }
}

function popDialog(el: HTMLElement, restoreFocus = true) {
  const idx = dialogStack.findIndex((d) => d.el === el);
  if (idx < 0) return;
  const [removed] = dialogStack.splice(idx, 1);
  if (restoreFocus && !isTouch && removed.opener && removed.opener.isConnected && !removed.opener.closest('[hidden]')) {
    removed.opener.focus({ preventScroll: true });
  }
}

// ---------- Settings ----------

interface Settings {
  mph: boolean;
  fps: boolean;
  touch: boolean;
  /// How touch steering works: slide a thumb, tilt the phone, or two buttons.
  touchSteer: TouchSteer;
  steer: number;
  view: number;
  mode: string;
  sound: boolean;
  volume: number;
  curves: Curves;
  wheel: WheelMap | null;
  ffbInvert: boolean;
  shake: number;
  fovKick: number;
  /// Particles and screen-space tracing (reflections, occlusion, bounce light): 0 off, 1 low, 2 high.
  effects: number;
  /// Use an HDR display's extra brightness when the browser offers it.
  hdr: boolean;
  /// Frame-rate governor: AUTO adapts to the device, HIGH and LOW are fixed.
  quality: Quality;
  /// Menu music volume, 0 to 1 (menu sounds follow `sound`).
  music: number;
  /// Endless mode's traffic, as a share of the usual (0 none).
  traffic: number;
  /// Your own music's volume, 0 to 1, and whether a music app plays beside the game instead.
  ownVolume: number;
  beside: boolean;
  /// Live radio station (live-radio.ts), '' for none. When one is picked it plays instead of your own files.
  radio: string;
  /// Your Audius name, and the public playlists last loaded for it (each one a station).
  audius: string;
  lists: { id: string; name: string }[];
}

/// HUD text, element lookup, hidden and class caches so a frame only touches the page where something changed:
/// rewriting identical text, attributes or classes each frame triggers browser restyles on slow laptops.
const hudText = new Map<string, string>();
const hudEls = new Map<string, HTMLElement>();
const hudHidden = new WeakMap<HTMLElement, boolean>();
const hudClass = new WeakMap<HTMLElement, string>();
function txt(id: string, value: string) {
  if (hudText.get(id) === value) return;
  hudText.set(id, value);
  let el = hudEls.get(id);
  if (!el) {
    el = $(id);
    hudEls.set(id, el);
  }
  el.textContent = value;
}
function setHidden(el: HTMLElement, hidden: boolean) {
  if (hudHidden.get(el) === hidden) return;
  hudHidden.set(el, hidden);
  el.hidden = hidden;
}
function setClass(el: HTMLElement, cls: string) {
  if (hudClass.get(el) === cls) return;
  hudClass.set(el, cls);
  el.className = cls;
}
let rpmLit = -1;

// Cached driving HUD nodes (resolved once at module init to avoid per-frame DOM queries).
const hudFlowEl = $('hud-flow');
const flowHud = new FlowHud({
  root: hudFlowEl,
  bar: hudFlowEl.querySelector<HTMLElement>('.flow-bar')!,
  fill: $('flow-fill'),
  call: $('flow-call'),
});
const hudDeltaEl = $('hud-delta');
const hudMessageEl = $('hud-message');
const hudDraftEl = $('hud-draft');
const hudErsEl = $('hud-ers');
const hudBrakesEl = $('hud-brakes');
const hudForkEl = $('hud-fork');
const forkLeftEl = $('fork-left');
const forkRightEl = $('fork-right');

const isTouch = matchMedia('(pointer: coarse)').matches;
const settings: Settings = loadObject('apex.settings', { mph: false, fps: false, touch: isTouch, touchSteer: 'slide' as TouchSteer, steer: 1, view: 0, mode: 'fun', sound: true, volume: 0.8, 
  curves: DEFAULT_CURVES, wheel: null, ffbInvert: false, shake: 0.6, fovKick: 0.6, effects: 2, hdr: true, quality: 'auto' as Quality, music: 0.4, traffic: 1, ownVolume: 0.7, beside: false, radio: '', audius: '', lists: [] });
if (typeof settings.traffic !== 'number') settings.traffic = 1;
if (typeof settings.hdr !== 'boolean') settings.hdr = true;
if (typeof settings.ownVolume !== 'number') settings.ownVolume = 0.7;
const ownMusic = new OwnMusic();
const radio = new LiveRadio();
if (typeof settings.audius !== 'string') settings.audius = '';
if (!Array.isArray(settings.lists)) settings.lists = [];
setPlaylists(settings.lists);
if (typeof settings.radio !== 'string' || (settings.radio && !station(settings.radio))) settings.radio = '';
if (typeof settings.beside !== 'boolean') settings.beside = false;
if (!['auto', 'high', 'low'].includes(settings.quality)) settings.quality = 'auto';
if (!['slide', 'tilt', 'buttons'].includes(settings.touchSteer)) settings.touchSteer = 'slide';
settings.curves = { ...DEFAULT_CURVES, ...settings.curves };
if (typeof settings.music !== 'number') settings.music = 0.4;
const saveSettings = () => saveValue('apex.settings', settings);

// ---------- Menu sound ----------

const menuAudio = new MenuAudio();
/// Music is off for now (Dev, 2026-12-11): no menu music, no tape deck and no generated score on the road. The code
/// stays so it can come back with new tracks; flip this to bring it all back.
const MUSIC = false;
/// Endless mode's adaptive music (shares the menu sound's audio context).
const driveMusic = new DriveMusic();
/// The endless road's tape deck (top right): CC0 songs and the generated score, play/pause, next, stop.
const tapeDeck = new TapeDeck(driveMusic, $('hud-tape'), (t) => saveValue('apex.tape', t));
/// Endless mode's cinematic camera (F or the FILM button), letterbox and region titles.
const cinema = new CinemaUi($('cine'));
// Clicking or tapping a black bar leaves film mode (Dev, 2026-12-12).
$('cine').querySelectorAll('.cine-bars i').forEach((b) => b.addEventListener('click', () => toggleCinema(false)));
let titleTimer = 0;
tapeDeck.tape.load(loadObject('apex.tape', {}));
/// Screens where the menu music plays: everywhere but on track.
const QUIET = new Set(['loading', 'hud', 'pause', 'replay', 'photo']);
function updateMenuAudio() {
  menuAudio.setSfx(settings.sound);
  menuAudio.setMusicVolume(settings.music);
  menuAudio.setMusic(MUSIC && settings.sound && !QUIET.has(screen));
  tapeDeck.setVolume(settings.music);
  tapeDeck.duck(screen !== 'hud');
  if (!settings.sound) tapeDeck.mute();
}
const detachAudioUnlock = () => {
  window.removeEventListener('pointerdown', onAudioUnlock, true);
  window.removeEventListener('keydown', onAudioUnlock, true);
};
const onAudioUnlock = () => {
  if (!menuAudio.context || menuAudio.context.state !== 'running') {
    menuAudio.unlock();
    driveMusic.attach(menuAudio.context);
    updateMenuAudio();
  }
  if (racing && settings.sound && !audio.started) void audio.start();
  if (menuAudio.context?.state === 'running' && (!racing || !settings.sound || audio.started)) {
    detachAudioUnlock();
  }
};
window.addEventListener('pointerdown', onAudioUnlock, { capture: true, passive: true });
window.addEventListener('keydown', onAudioUnlock, { capture: true, passive: true });
let hovered: Element | null = null;
const uiButton = (t: EventTarget | null) => (t instanceof Element ? t.closest('button, .chip-btn, [role="radio"]') : null);
document.addEventListener('pointerover', (e) => {
  const b = uiButton(e.target);
  if (b && b !== hovered && !QUIET.has(screen) && !(b as HTMLButtonElement).disabled) menuAudio.hover();
  hovered = b;
});
document.addEventListener('focusin', (e) => {
  const b = uiButton(e.target);
  if (b && b !== hovered && !QUIET.has(screen) && e.target instanceof HTMLElement && e.target.matches(':focus-visible')) menuAudio.hover();
  hovered = b;
});
document.addEventListener('click', (e) => {
  const b = uiButton(e.target);
  if (!b || QUIET.has(screen) || b.classList.contains('tbtn')) return;
  const text = b.textContent?.trim() ?? '';
  if (/^(BACK|CLOSE|CANCEL|LOOK AROUND)\b/.test(text) || (b as HTMLElement).dataset.go === 'title') menuAudio.back();
  else menuAudio.click();
});

// ---------- Quality ----------

const governor = new Governor(settings.quality, loadNumber('apex.qlevel', 0));
let floorFor = { level: -1, h: 0 };
/// Push the governor's level to the renderer: the pixel floor for this canvas height, and the particle cap.
function applyQuality(h: number) {
  if (!game || (floorFor.level === governor.level && floorFor.h === h)) return;
  floorFor = { level: governor.level, h };
  game.set_pixel_step(pixelStep(governor.level));
  game.set_effects(effectsFor(governor.level, settings.effects));
  game.set_shadows(shadowsAt(governor.level));
  if (settings.quality === 'auto') saveValue('apex.qlevel', governor.level);
}

// ---------- State layout from the worker (see crates/web-sim/src/session.rs) ----------

const S = {
  speed: 27, rpm: 28, gear: 29, lap: 30, lapTime: 31, best: 32, last: 33, simTime: 34, l100: 35, fuel: 36,
  top: 37, valid: 38, grip: 39, throttle: 43, brake: 44, abs: 45, tc: 46, redline: 47, road: 48, furthest: 49,
  pull: 50, texture: 51, latG: 52, longG: 53, bump: 54, slide: 56, surface: 60,
  draft: 64, brakeTemp: 65, brakeBite: 66, books: 68, store: 80, front: 81, wade: 82, drowned: 83,
} as const;
/// Whether the engine was drowned last frame, to say so once when it happens.
let wasDrowned = false;
/// The gear last frame, to hear each change (see drive-feel.ts's shiftOf).
let lastGear = 0;

// ---------- Elements ----------

const canvas = $<HTMLCanvasElement>('view');
const screens = ['loading', 'title', 'hud', 'pause', 'controls', 'photo', 'dawn', 'garage'];
let screen = 'loading';
let controlsReturn = 'title';
/// Where Escape goes from each menu screen: one step back up the menu tree.
const ESCAPE_TO: Record<string, string> = { controls: 'title' };

/// Whether the player asked their system for less motion: transitions then cut (almost) straight away.
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
/// Screens that fade out rather than vanish (each fades in by itself, see style.css's screen-in), and how long, ms.
const FADES_OUT = new Set(['loading', 'pause', 'controls', 'photo', 'dawn', 'garage']);
const FADE_MS = 220;
/// Hide a screen or panel, fading it out first where it has an exit (its `.out` class) and motion is wanted.
function fadeHide(el: HTMLElement, fade = true) {
  if (el.hidden || el.classList.contains('out')) return;
  if (!fade || calm) { el.hidden = true; return; }
  el.classList.add('out');
  el.dataset.outAt = String(window.setTimeout(() => {
    if (!el.classList.contains('out')) return;
    el.classList.remove('out');
    el.hidden = true;
  }, FADE_MS));
}
/// Whether a panel is up (and not on its way out).
const isOpen = (el: HTMLElement) => !el.hidden && !el.classList.contains('out');
/// Show a screen or panel, cancelling a fade-out still running on it.
function fadeShow(el: HTMLElement) {
  clearTimeout(Number(el.dataset.outAt ?? 0));
  el.classList.remove('out');
  el.hidden = false;
}

function show(name: string) {
  const prev = screen;
  if (prev === 'pause' && name !== 'pause') popDialog($('pause'), false);
  screen = name;
  if (name === 'controls') void ensureOwnMusicLoaded();
  updateMenuAudio();
  for (const id of screens) {
    const on = id === name || ((name === 'pause' || name === 'dawn' || name === 'garage') && id === 'hud');
    if (on) fadeShow($(id));
    else fadeHide($(id), FADES_OUT.has(id));
  }
  // Focus the screen's main action (QUICK RACE, START, DRIVE...), else its first button.
  const first = $(name).querySelector<HTMLElement>('.primary:not([disabled]):not([hidden])') ?? $(name).querySelector<HTMLElement>('button:not([disabled])');
  if (name === 'pause') pushDialog($('pause'), first);
  else if (name !== 'hud' && first && !isTouch) first.focus({ preventScroll: true });
}

/// The curtain: a fade to black and back over a change of world (a new road, the next night, back to the title),
/// so the picture never jumps. `change` runs while the screen is black; the curtain lifts once the new world has
/// had a few frames to draw.
let curtainBusy = false;
function curtain(change: () => void | Promise<void>) {
  if (curtainBusy) return;
  const c = $('curtain');
  if (calm) { void change(); return; }
  curtainBusy = true;
  c.hidden = false;
  requestAnimationFrame(() => c.classList.add('on'));
  window.setTimeout(async () => {
    try { await change(); } finally {
      let frames = 0;
      const lift = () => {
        if (++frames < 4) { requestAnimationFrame(lift); return; }
        c.classList.remove('on');
        window.setTimeout(() => { if (!c.classList.contains('on')) c.hidden = true; curtainBusy = false; }, CURTAIN_MS);
      };
      requestAnimationFrame(lift);
    }
  }, CURTAIN_MS);
}
const CURTAIN_MS = 380;

// ---------- Engine start-up ----------

let game: Game | null = null;
let worker: Worker | null = null;
let state: Float32Array | null = null;
let racing = false;
let paused = false;
let finished = false;
let contextLost = false;
let renderFault = false;
let audioOn = false;
const audio = new EngineAudio();
/// The one car in the game: the F1 car's vehicle file, loaded from the physics worker at start-up.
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

// Cached canvas geometry kept fresh via ResizeObserver (no per-frame layout reflows).
let viewSize: [number, number] = [Math.max(1, Math.round(canvas.clientWidth || innerWidth)), Math.max(1, Math.round(canvas.clientHeight || innerHeight))];

function updateViewSize(cw?: number, ch?: number) {
  const w = Math.max(1, Math.round(cw ?? (canvas.clientWidth || innerWidth)));
  const h = Math.max(1, Math.round(ch ?? (canvas.clientHeight || innerHeight)));
  viewSize = [w, h];
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
}

if (typeof ResizeObserver !== 'undefined') {
  const ro = new ResizeObserver((entries) => {
    for (const entry of entries) {
      if (entry.target === canvas) updateViewSize(entry.contentRect.width, entry.contentRect.height);
    }
  });
  ro.observe(canvas);
}
window.addEventListener('resize', () => updateViewSize());

function configureRenderer(g: Game) {
  g.set_view(settings.view);
  g.set_camera_fx(settings.shake, settings.fovKick);
  g.set_effects(settings.effects);
  g.set_hdr_display(settings.hdr);
  applyConditions();
  // The game is always the Night Run look (Dev, 2026-12-07): no look or time-of-day choices.
  try { g.set_style(Game.preset('nightrun') ?? ''); } catch { /* keeps the built-in default, also Night Run */ }
  floorFor.level = -1;
}

canvas.addEventListener('webglcontextlost', (e) => {
  e.preventDefault();
  contextLost = true;
  if (racing && !paused) togglePause();
  notify('warn', 'GRAPHICS PAUSED', 'The browser reset the graphics context. Waiting to restore…', { key: 'webgl', ms: 0 });
});

canvas.addEventListener('webglcontextrestored', () => {
  contextLost = false;
  void (async () => {
    try {
      game?.free();
      game = null;
      const g = await Game.create(canvas);
      game = g;
      configureRenderer(g);
      if (vehicle) { try { g.set_vehicle(vehicle); } catch { /* fallback stock */ } }
      if (endlessSeed !== null) { g.set_endless(endlessSeed); worldStart(endlessSeed); }
      renderFault = false;
      notify('good', 'GRAPHICS RESTORED', 'Renderer recovered.', { key: 'webgl', ms: 3000 });
    } catch (err) {
      renderFault = true;
      console.error('could not restore graphics context:', err);
      fail('the graphics context was lost and could not be restored');
    }
  })();
});

let workerError: Error | null = null;

function clearPendingCarRequests(err: Error) {
  garagePerf.cancelPending();
  for (const w of carWaiting.values()) w.fail(err);
  carWaiting.clear();
}

function startWorkers() {
  workerError = null;
  worker = new Worker(new URL('./sim-worker.js', import.meta.url), { type: 'module' });
  worker.onmessage = onWorker;
  worker.onerror = (e) => {
    const err = new Error(`the physics worker stopped: ${e.message || 'unknown error'}`);
    workerError = err;
    clearPendingCarRequests(err);
    fail(err.message);
  };
  soundWorker = new Worker(new URL('./sound-worker.js', import.meta.url), { type: 'module' });
  soundWorker.onmessage = (e) => {
    if (e.data.error) console.warn('engine sound bake failed:', e.data.error);
    else if (e.data.id === bakeSeq) audio.setBank(e.data.data as Float32Array);
  };
  soundWorker.onerror = (e) => {
    console.warn('sound worker failed:', e.message || e);
    bakedFor = null;
  };
}

async function boot() {
  const text = $('loading-text');
  let failed = false;
  try {
    await runBoot({
      initRenderer: async () => {
        await init();
        updateViewSize();
        if (!failed && !workerError) text.textContent = 'Starting the graphics…';
        let g: Game;
        try {
          g = await Game.create(canvas);
        } catch (e) {
          throw new StartError('graphics', e);
        }
        game = g;
        configureRenderer(g);
        $('backend-tag').textContent = `V1.0 · ${g.backend()} · ${g.hdr()}`;
        if (!failed && !workerError) text.textContent = 'Building the world…';
        return g;
      },
      startWorkers,
      loadCar,
      applyVehicle: (g, v) => {
        g.set_vehicle(v);
      },
      clearPending: (err) => {
        failed = true;
        clearPendingCarRequests(err);
      },
    });
    // The title screen is the start of tonight's road, built behind the menu.
    prepareTitle();
    show('title');
    if (settings.sound && !settings.beside) void ensureOwnMusicLoaded();
    requestAnimationFrame(loop);
    text.textContent = '';
  } catch (e) {
    if (e instanceof StartError) fail(e.detail, e.kind);
    else fail(e instanceof Error ? e.message : String(e));
  }
}

/// A start-up step that failed, and which kind: the graphics (the browser or device can't draw the game) or
/// anything else.
class StartError extends Error {
  constructor(readonly kind: 'graphics' | 'other', cause: unknown) {
    super(cause instanceof Error ? cause.message : String(cause));
  }
  get detail(): string { return this.message; }
}

/// Stop on the loading screen with a plain explanation, what to try, and a button to try again. The technical
/// reason stays on a small line underneath for anyone reporting it.
function fail(message: string, kind: 'graphics' | 'other' = 'other') {
  show('loading');
  const graphics = kind === 'graphics';
  $('loading-text').textContent = graphics ? 'This browser can\'t draw the game.' : 'The game stopped while starting.';
  const help = $('loading-help');
  help.textContent = graphics
    ? 'Apex Garage needs WebGPU or WebGL2. Try the latest Chrome, Edge, Firefox or Safari, check that hardware acceleration is on in the browser\'s settings, or play on another device.'
    : 'Reloading usually fixes it. If it keeps happening, try another browser or device.';
  help.hidden = false;
  const detail = $('loading-detail');
  detail.textContent = message ? `Details: ${message}` : '';
  detail.hidden = !message;
  const retry = $('loading-retry');
  retry.hidden = false;
  retry.onclick = () => location.reload();
  retry.focus({ preventScroll: true });
}

// ---------- The car ----------

// Requests to the physics worker, which holds the stock car files.
let carSeq = 0;
const carWaiting = new Map<number, { ok: (s: string) => void; fail: (e: Error) => void }>();
function workerCall(op: string, a = '', b = ''): Promise<string> {
  if (!worker) return Promise.reject(new Error('The physics worker is not running.'));
  return new Promise((ok, fail) => {
    const id = ++carSeq;
    carWaiting.set(id, { ok, fail });
    worker!.postMessage({ type: 'garage', id, op, a, b });
  });
}

/// The one car in the game for now: the F1 car (Dev, 2026-12-11). The player's own designed car replaces it later.
async function loadCar(): Promise<string> {
  try {
    const cars = JSON.parse(await workerCall('cars')) as { id: string; name?: string }[];
    const f1 = cars.find((c) => c.id.startsWith('f1'));
    if (!f1) throw new Error('no F1 car in the stock cars');
    const nextBase = JSON.stringify(f1);
    if (nextBase !== baseVehicle) {
      baseVehicle = nextBase;
      garagePerf.clear();
    }
    vehicle = baseVehicle;
    try {
      setupFiles = JSON.parse(await workerCall('upgrades', f1.id)) as Record<string, unknown>[];
      vehicle = await buildSetup(drivenSetup);
    } catch (e) {
      if (workerError) throw workerError;
      console.warn('could not load the setup sheet:', e);
    }
    return vehicle;
  } catch (e) {
    if (workerError) throw workerError;
    console.warn('could not load the F1 car, driving the standard car:', e);
    return '';
  }
}

// ---------- Worker messages ----------

/// Endless mode's traffic as last sent by the physics worker, to hear it go by (audio.ts's PassBys).
let lastTraffic: Float32Array = new Float32Array(0);
/// When the sound of the space round the car (tunnel, city) was last looked up, ms.
let spaceAt = 0;

function onWorker(e: MessageEvent) {
  const m = e.data;
  if (m.type === 'state') {
    state = m.state as Float32Array;
    if (m.traffic) { lastTraffic = m.traffic as Float32Array; game?.set_traffic(lastTraffic); }
    // Cows, rockfall or a train just set up on the road ahead.
    if (m.news && endlessSeed !== null) flash(m.news as string, 3500);
  } else if (m.type === 'garage') {
    const w = carWaiting.get(m.id);
    carWaiting.delete(m.id);
    if (m.error !== undefined) w?.fail(new Error(m.error));
    else w?.ok(m.result);
  } else if (m.type === 'ready') {
    if (m.sound) audio.setProfile(JSON.parse(m.sound) as SoundProfile);
    bakeSound(vehicle);
  }
}

// ---------- Input ----------

const keys = new Set<string>();
let steer = 0;
let shiftUp = false;
let shiftDown = false;
let lastShiftPad = { up: false, down: false, view: false, pause: false, look: false };

const isDriving = () => screen === 'hud' && racing && !paused;

window.addEventListener('keydown', (e) => {
  if (e.defaultPrevented) return;
  const k = e.code;
  // Trap Tab inside the topmost open modal dialog (#pause).
  if (k === 'Tab' && dialogStack.length) {
    while (dialogStack.length && dialogStack[dialogStack.length - 1].el.hidden) dialogStack.pop();
    const top = dialogStack[dialogStack.length - 1];
    if (top) {
      const items = visibleFocusables(top.el);
      if (items.length) {
        const i = items.indexOf(document.activeElement as HTMLElement);
        e.preventDefault();
        if (i < 0) items[e.shiftKey ? items.length - 1 : 0].focus();
        else items[(i + (e.shiftKey ? items.length - 1 : 1)) % items.length].focus();
        return;
      }
    }
  }
  const inInput = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
  if (e.target instanceof HTMLInputElement && e.target.type === 'range' && k !== 'Escape') return;
  if (inInput) return;
  if (screen === 'pause' && (isOpen($('explorer')) || isOpen($('album')))) {
    if (k === 'Escape' || k === 'KeyP' || k === 'Tab' || k === 'KeyB' || k === 'KeyM') { e.preventDefault(); closePausePanel(); }
    if (isOpen($('explorer')) && (k === 'Equal' || k === 'NumpadAdd')) zoomMap(-1);
    if (isOpen($('explorer')) && (k === 'Minus' || k === 'NumpadSubtract')) zoomMap(1);
    return;
  }
  if (screen === 'hud' || screen === 'pause') {
    if (k === 'Escape' || k === 'KeyP') { e.preventDefault(); togglePause(); return; }
  }
  if (screen === 'photo') {
    if (k === 'Escape') { e.preventDefault(); if ($('photo-card').hidden) leavePhoto(); else $('photo-card').hidden = true; return; }
    const turn: Record<string, [number, number, number]> = { ArrowLeft: [0.08, 0, 1], ArrowRight: [-0.08, 0, 1], ArrowUp: [0, 0.06, 1], ArrowDown: [0, -0.06, 1], Equal: [0, 0, 0.9], Minus: [0, 0, 1.1] };
    const t = turn[k];
    if (t) { e.preventDefault(); photoTurn(t[0], t[1], t[2]); }
    if (k === 'Enter' || k === 'Space') { e.preventDefault(); photoShot = true; }
    return;
  }
  if (isDriving()) {
    if (!e.repeat) {
      if (k === 'KeyE') shiftUp = true;
      if (k === 'KeyQ') shiftDown = true;
      if (k === 'KeyV') cycleView();
      if (k === 'KeyR') resetCar();

      if (endlessSeed !== null && k === 'KeyM') { e.preventDefault(); openMapFromDrive(); return; }
      if (MUSIC && endlessSeed !== null && k === 'Period') tapeDeck.press('next');
      if (MUSIC && endlessSeed !== null && k === 'KeyN') tapeDeck.press('toggle');
      if (!MUSIC && endlessSeed !== null && k === 'Period') musicNext();
      if (!MUSIC && endlessSeed !== null && k === 'KeyN') musicToggle();
      if (!MUSIC && endlessSeed !== null && k === 'KeyL') player.toggleList();
      if (endlessSeed !== null && k === 'KeyB') showAlbum(!isOpen($('album')));
      if (endlessSeed !== null && k === 'Tab') { e.preventDefault(); showExplorer(!isOpen($('explorer'))); }
      if (endlessSeed !== null && k === 'KeyF') toggleCinema();
    }
    if (k.startsWith('Arrow') || k === 'Space') e.preventDefault();
    keys.add(k);
  } else if (screen === 'title' && k === 'Enter' && document.activeElement === document.body) {
    startEndless();
  } else if (k === 'Escape' && screen in ESCAPE_TO) {
    e.preventDefault();
    if (screen === 'controls') $('controls-back').click();
    else {
      // Press the screen's own BACK so its side effects run too.
      const back = document.querySelector<HTMLButtonElement>(`#${screen} header [data-go]`);
      if (back) back.click();
      else show(ESCAPE_TO[screen]);
    }
  }
});
window.addEventListener('keyup', (e) => keys.delete(e.code));
window.addEventListener('blur', () => { keys.clear(); touch.release(); });
// Leaving the tab or app mid-drive pauses, so the car isn't left driving itself.
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'hidden') endlessBestSaver.flush();
  if (document.hidden && isDriving()) togglePause();
});
window.addEventListener('pagehide', () => endlessBestSaver.flush());

const touch = new TouchControls($('touch'));
touch.setMode(settings.touchSteer);
/// The controller to read: the set-up wheel when it is plugged in, else the first gamepad.
function pad(): Gamepad | null {
  const pads = (navigator.getGamepads?.() ?? []).filter((p): p is Gamepad => !!p && p.connected);
  const w = settings.wheel;
  return (w && pads.find((p) => p.id === w.id)) || pads.find((p) => !looksLikeWheel(p.id)) || pads[0] || null;
}

function readControls(dt: number) {
  const down = (...codes: string[]) => codes.some((c) => keys.has(c));
  let throttle = down('KeyW', 'ArrowUp') ? 1 : 0;
  let brake = down('KeyS', 'ArrowDown') ? 1 : 0;
  const left = down('KeyA', 'ArrowLeft');
  const right = down('KeyD', 'ArrowRight');
  let handbrake = down('Space') ? 1 : 0;
  let clutch = down('KeyC') ? 1 : -1;

  // Keyboard steering eases in and snaps back faster, like letting go of a wheel.
  const target = (left ? 1 : 0) - (right ? 1 : 0);
  const rate = (target === 0 || Math.sign(target) !== Math.sign(steer) ? 5 : 2.6) * settings.steer;
  steer += clamp(target - steer, -rate * dt, rate * dt);

  let steerOut = steer;
  if (settings.touch) {
    const t = touch.read(dt);
    throttle = Math.max(throttle, t.throttle);
    brake = Math.max(brake, t.brake);
    if (t.steer !== 0) steerOut = t.steer;
    if (t.shiftUp) shiftUp = true;
    if (t.shiftDown) shiftDown = true;
  }
  const p = pad();
  if (p) {
    const b = (i: number) => p.buttons[i]?.value ?? 0;
    const pressed = (i: number) => !!p.buttons[i]?.pressed;
    const c = settings.curves;
    const w = settings.wheel;
    if (w && p.id === w.id) {
      // A wheel and pedals: the wheel's angle against the car's lock, pedals by their calibrated travel.
      const ax = (i: number) => p.axes[i] ?? 0;
      steerOut = wheelSteer(ax(w.steer.axis), w);
      throttle = Math.max(throttle, curve(axisAmount(ax(w.throttle.axis), w.throttle), c.throttleGamma));
      brake = Math.max(brake, curve(axisAmount(ax(w.brake.axis), w.brake), c.brakeGamma));
      if (w.clutch && axisAmount(ax(w.clutch.axis), w.clutch) > 0.5) clutch = 1;
      wheelSteerNow = steerOut;
    } else {
      const sx = stick(p.axes[0] ?? 0, c);
      if (sx !== 0) steerOut = -sx;
      throttle = Math.max(throttle, curve(b(7), c.throttleGamma));
      brake = Math.max(brake, curve(b(6), c.brakeGamma));
    }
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

  }
  // Endless mode with a dry tank: the car limps on at part throttle to the next filling station.
  if (endlessSeed !== null && roadside.dry) throttle = Math.min(throttle, LIMP_THROTTLE);
  const out = { type: 'controls', throttle, brake, steer: clamp(steerOut, -1, 1), handbrake, clutch, shiftUp, shiftDown };
  shiftUp = shiftDown = false;
  return out;
}

let wheelSteerNow = 0;
const ffb = new LogitechFfb();
let rumbleAt = 0;

/// Rumble and wheel force from what the car is doing, while driving; silence otherwise.
function feedback(now: number) {
  const s = state;
  const strength = settings.curves.feedback;
  if (!s || !isDriving() || strength <= 0) {
    if (ffb.connected) ffb.stop();
    return;
  }
  const f: Feel = {
    pull: s[S.pull], road: s[S.texture], bump: s[S.bump], speed: Math.abs(s[S.speed]) / 3.6,
    grip: [s[S.grip], s[S.grip + 1], s[S.grip + 2], s[S.grip + 3]], abs: s[S.abs] > 0.5,
  };
  if (ffb.connected) {
    const force = wheelForce(f, wheelSteerNow, strength, now);
    ffb.set(settings.ffbInvert ? -force : force, now);
  }
  const p = pad();
  if (p && !(settings.wheel && p.id === settings.wheel.id) && now - rumbleAt > 100) {
    rumbleAt = now;
    playRumble(p, rumble(f, strength));
  } else if (!p && settings.touch && now - rumbleAt > 140) {
    // Phones: a short buzz while the tyres slide or the car runs over kerbs, so the grip limit is felt in the hand.
    rumbleAt = now;
    const r = rumble(f, strength);
    if (r.strong > 0.3) buzz(Math.round(12 + 30 * r.strong));
  }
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

/// The endless road being driven: its seed, or null on a circuit.
let endlessSeed: number | null = null;
/// Furthest anyone has driven on an endless road in this browser, m.
let endlessBest = loadNumber('apex.endless.best', 0);
const endlessBestSaver = createDeferredSaver<number>('apex.endless.best');
let endlessRecordShown = false;
/// The biome the car was last in (index into the generator's biome list), to announce a new one.
let endlessBiome = 0;
/// `Biome::City`'s index in `Biome::ALL`, where the street echoes.
const CITY_BIOME = 7;
/// Road driven after entering a land before another land counts as entered, m.
const LAND_SETTLE = 400;
/// Road over which a land's own sky turns from clear to overcast or back, m.
const CLOUD_ROLL = 700;
/// Biomes crossed this run, in order, and the next distance milestone to announce, m.
let endlessTrail: number[] = [0];
let endlessMilestone = 5000;
/// The endless run's sky: the clock and the distance it was last moved at, the weather now and the weather it is
/// rolling in over (since `changedAt`), and the water on the road sent to the physics.
const journey = { hour: NIGHT_START, road: 0, odo: 0, sky: 'clear' as Sky, was: 'clear' as Sky, changedAt: 0, wet: 0, lastAt: 0, tickAt: 0, chapter: '', dawnShown: false, driven: 0,
  /** Seconds of the run (not paused), the clock the weather drifts on; the rain and mist where the car is (eased);
   *  when the weather was last sampled and last announced. */
  t: 0, rain: 0, fog: 0, sampledAt: 0, toldAt: -1e9,
  /** How overcast the land's own sky is (0 clear to 1 cloudy), eased over the road driven; the road distance it
   *  was last eased at; and where the car last entered a new land (a border is not re-crossed within 400 m). */
  cloud: 0, cloudAt: 0, landAt: -1e9 };
/// Postcards stamped on endless runs (all runs, this browser), and the run's roadside stops, fuel and checkpoints.
let postcards = new Set<string>(loadArray<unknown>('apex.postcards').filter((k): k is string => typeof k === 'string'));
let roadside = new Roadside(postcards);
/// Where the places were last looked up, m along the road, and when the roadside last ticked.
let placesAt = -1e9;
let roadsideAt = 0;
let wasPanning = false;

// ---------- The title screen: tonight's road, waiting (title.ts) ----------

/// The road the title screen shows, and the settings it was started with: DRIVE carries on from it unless they
/// changed.
let titleRoad: { seed: number; traffic: number; at: number } | null = null;
/// A world asked for by a shared link (`?world=CODE`): the first road of the session is that world.
let sharedWorld = worldFromUrl(location.search);
/// The glide from the title orbit to the chase camera, while it runs.
let gliding: { from: Orbit; at: number } | null = null;

function prepareTitle() {
  if (!worker) return;
  const seed = sharedWorld ?? (Math.random() * 0xffffffff) >>> 0;
  titleRoad = { seed, traffic: settings.traffic, at: performance.now() };
  gliding = null;
  conditions.weather = 'clear';
  applyConditions();
  game?.set_endless(seed);
  worldStart(seed);
  game?.set_sky(NIGHT_START, 'clear', 'clear', 0);
  worker.postMessage({ type: 'start', wetness: 0, mode, vehicle, endless: seed, traffic: settings.traffic });
}

function carHeading(s: Float32Array): number {
  return headingOf(s[3], s[4], s[5], s[6]);
}

/// The camera on the title screen (circling the car) and during the glide into the drive.
function titleCamera(now: number) {
  if (!game || !state) return;
  const heading = carHeading(state);
  if (screen === 'title' && titleRoad) {
    const o = titleOrbit(heading, (now - titleRoad.at) / 1000);
    game.set_camera_rig(4, 0, o.yaw, o.pitch, o.dist);
  } else if (gliding) {
    const t = (now - gliding.at) / 1000 / GLIDE_S;
    if (t >= 1) {
      gliding = null;
      aimRig();
      return;
    }
    const o = glide(gliding.from, chaseOrbit(heading), t);
    game.set_camera_rig(4, 0, o.yaw, o.pitch, o.dist);
  }
}

function startEndless() {
  if (!worker) return;
  // From the title screen the road is already there: carry on from it, gliding into the drive.
  const fromTitle = screen === 'title' && titleRoad !== null && titleRoad.traffic === settings.traffic && state !== null;
  finished = false;
  paused = false;
  racing = true;
  waypoint = null;
  governor.reset();
  steer = 0;
  endlessRecordShown = endlessBest <= 0;
  if (settings.sound) void audio.start();
  endlessSeed = fromTitle && titleRoad ? titleRoad.seed : sharedWorld ?? (Math.random() * 0xffffffff) >>> 0;
  nightNear = 0;
  nightBestStreak = 0;
  roadKind = -1;
  // A shared world is driven once; NEW ROAD after it rolls a fresh one.
  sharedWorld = null;
  if (fromTitle && titleRoad && state) {
    gliding = { from: titleOrbit(carHeading(state), (performance.now() - titleRoad.at) / 1000), at: performance.now() };
  } else {
    gliding = null;
    game?.set_endless(endlessSeed);
    worldStart(endlessSeed);
  }
  titleRoad = null;
  endlessBiome = 0;
  endlessTrail = [0];
  endlessMilestone = 5000;
  roadside = new Roadside(postcards);
  placesAt = -1e9;
  roadsideAt = 0;
  wasPanning = false;
  // Every run is one night: it starts in the golden hour at 19:00 and ends at sunrise.
  journey.hour = NIGHT_START;
  journey.road = 0;
  journey.tickAt = 0;
  journey.chapter = '';
  journey.dawnShown = false;
  journey.driven = 0;
  journey.odo = 0;
  journey.t = 0;
  journey.rain = 0;
  journey.fog = 0;
  journey.cloud = conditions.weather === 'cloudy' ? 1 : 0;
  journey.cloudAt = 0;
  journey.landAt = -1e9;
  journey.sampledAt = 0;
  journey.toldAt = -1e9;
  resetForks();
  nightMeter = new NightMeter();
  journey.sky = conditions.weather;
  journey.was = conditions.weather;
  journey.changedAt = 0;
  journey.wet = wetness();
  journey.lastAt = 0;
  driveMusic.attach(menuAudio.context);
  if (MUSIC) tapeDeck.start(endlessSeed, 0, settings.sound);
  if (radioOn()) { radio.attach(menuAudio.context); void radio.start(settings.radio); }
  else if (settings.sound && !settings.beside) {
    const seed = endlessSeed;
    void ensureOwnMusicLoaded().then(() => {
      if (racing && endlessSeed === seed && !radioOn() && ownMusicOn()) {
        ownMusic.start(seed);
        refreshPlayer();
      }
    });
  }
  $('hud-player').hidden = MUSIC;
  refreshPlayer();
  if (!gliding) worker.postMessage({ type: 'start', wetness: wetness(), mode, vehicle, endless: endlessSeed, traffic: settings.traffic });
  const label = mode.toUpperCase();
  showAssistChips();
  txt('hud-delta', '');
  $('hud-offtrack').hidden = true;
  // The run opens on its first title moment (it says what the old start banner did).
  clearTimeout(titleTimer);
  titleTimer = window.setTimeout(() => regionTitle(Math.max(0, game?.endless_biome() ?? 0), 'HOW FAR CAN YOU GO?'), gliding ? GLIDE_S * 1000 : 1200);
  startGuide();
  show('hud');
  if (gliding) {
    // The menu slides away over the moving picture while the HUD fades in.
    const title = $('title');
    title.hidden = false;
    title.classList.add('leaving');
    $('hud').classList.add('arriving');
    window.setTimeout(() => {
      title.classList.remove('leaving');
      if (screen !== 'title') title.hidden = true;
      $('hud').classList.remove('arriving');
    }, GLIDE_S * 1000);
  }
}

/// The cinematic camera on or off (endless road only): the director takes the camera, bars slide in.
function toggleCinema(on = !cinema.on) {
  const ok = game?.set_cinematic(on, endlessSeed ?? 1) ?? false;
  cinema.set(ok);
  $('film-btn').setAttribute('aria-pressed', String(ok));
}

/// A title moment: the region's name fades in and the music swells under it.
function regionTitle(biome: number, news: string) {
  if (endlessSeed === null) return;
  const { title, line } = titleFor(Game.biome_name(biome), Math.max(0, journey.road) / 1000, news);
  cinema.showTitle(title, line);
  tapeDeck.swell();
}

/// Back from the endless road to the track: the renderer draws the track again.
function leaveEndless() {
  if (endlessSeed === null) return;
  endlessSeed = null;
  showAlbum(false);
  tapeDeck.eject();
  $('hud-player').hidden = true;
  player.toggleList(false);
  clearTimeout(titleTimer);
  game?.set_cinematic(false, 0);
  cinema.reset();
  $('film-btn').setAttribute('aria-pressed', 'false');
  game?.clear_endless();
  worldStart(null);
  flowHud.hide();
  applyConditions();
}

/// Tonight's near misses and best streak, for the run card.
let nightNear = 0;
let nightBestStreak = 0;
/// The last dawn card's distance and average speed, for the run card.
let dawnNumbers = { km: 0, kmh: 0 };
/// Whether tonight is the day's shared road (TONIGHT'S ROAD on the title screen).

/// The flow meter: fill the bar and call out each near miss.
function updateFlowHud() {
  const g = game;
  if (!g) return;
  const f = parseFlow(g.flow_state());
  flowNow = f.level;
  flowNear += f.events.filter((e) => e.kind === 'near').length;
  nightNear += f.events.filter((e) => e.kind === 'near').length;
  nightBestStreak = Math.max(nightBestStreak, f.best);
  flowHud.update(f, performance.now());
}

function updateEndlessHud(s: Float32Array) {
  updateFlowHud();
  const km = journey.odo / 1000;
  txt('hud-lap', km.toFixed(km < 10 ? 2 : 1));
  const furthest = s[S.furthest];
  if (furthest > endlessBest) {
    endlessBest = furthest;
    if (!endlessRecordShown) { endlessRecordShown = true; flash('NEW RECORD! KEEP GOING', 2500); }
    endlessBestSaver.markDirty(endlessBest);
  }
  const biome = game?.endless_biome() ?? -1;
  let flashed = true;
  // A new land, once the car is properly into it: driving along a border never flips the sky back and forth.
  // Measured on the trip odometer: distances along the road start again on each road of the open world (and
  // after fast travel), so a land met on a new road would otherwise wait until that road passed the old mark.
  if (biome >= 0 && biome !== endlessBiome && journey.odo - journey.landAt > LAND_SETTLE) {
    endlessBiome = biome;
    journey.landAt = journey.odo;
    endlessTrail.push(biome);
    // Each land's own sky (clear or overcast); rain and mist are places of their own (Endless::weather_at).
    const sky = cloudOnly(skyFor(endlessSeed ?? 0, endlessTrail.length - 1, biome, conditions.weather));
    const news = sky !== journey.sky ? SKY_NEWS[sky] : '';
    if (sky !== journey.sky) {
      journey.was = journey.sky;
      journey.changedAt = performance.now();
    }
    journey.sky = sky;
    regionTitle(biome, news.replace(' · ', ''));
  } else if (journey.odo >= endlessMilestone) {
    flash(`${endlessMilestone / 1000} KM · KEEP GOING`, 2000);
    endlessMilestone += 5000;
  } else {
    flashed = false;
  }
  tapeDeck.update(Math.abs(s[S.speed]), endlessBiome);
  updateRoadside(s, flashed);
  updateJourney(s);
  updateForks(s);
  updateWonders(s);
  updateRoadKind(s);
  updateMoments(s);
  updateGreatRoad(s);
}

/// The great roads (greatroads.ts): the flow level now and near misses since the last look, the runs, and when the
/// road was last asked about.
let flowNow = 0;
let flowNear = 0;
const greatRuns = new GreatRuns(loadArray<Best>('apex.greatroads'));
let greatAt = 0;
function updateGreatRoad(s: Float32Array) {
  const now = performance.now();
  // Four looks a second is plenty at any speed: a great road is 2 km long.
  if (!game || now - greatAt < 250) return;
  const dt = Math.min((now - greatAt) / 1000, 1);
  greatAt = now;
  const road = readGreatRoad(game.endless_great_road(s[S.road], 600), game.endless_great_road_name(s[S.road], 600));
  const line = greatRuns.update(now, dt, s[S.road], road, flowNow, flowNear);
  flowNear = 0;
  const el = $('hud-great');
  el.hidden = line === null;
  if (line !== null) txt('hud-great', line);
  const bests = greatRuns.takeFinished();
  if (bests) saveValue('apex.greatroads', bests);
}

/// Tonight's rare moments (moments.ts), in the order they came, and the stretch of road last looked at.
let tonightMoments: MomentKind[] = [];
let momentStretch = -1;
function updateMoments(s: Float32Array) {
  if (endlessSeed === null) return;
  const n = Math.floor(s[S.road] / STRETCH_M);
  if (n === momentStretch) return;
  momentStretch = n;
  const kind = momentAt(endlessSeed, n, endlessBiome, journey.rain > 0.3 ? 'rain' : journey.sky);
  if (!kind || moments.playing) return;
  moments.start(kind, (endlessSeed ^ n) >>> 0);
  tonightMoments.push(kind);
  flash(`RARE MOMENT · ${MOMENT_NAMES[kind]}`, 3500);
}

/// The kind of road under the car (RoadKind index), so a change of surface is announced.
let roadKind = -1;
const ROAD_KIND_HINT = ['', 'OPEN ROAD', 'NO LINES', 'LESS GRIP', 'BUMPY · LESS GRIP'];
function updateRoadKind(s: Float32Array) {
  if (!game) return;
  const k = game.endless_road_kind(s[S.road]);
  if (k < 0 || k === roadKind) return;
  const first = roadKind < 0;
  roadKind = k;
  if (first || k === 0) return;
  flash(`${Game.road_kind_name(k).toUpperCase()} · ${ROAD_KIND_HINT[k] ?? ''}`, 2500);
}

// ---------- Forks and the night map (forks.ts) ----------

/// Tonight's route, the junctions taken, the junction ahead and the last one decided.
let route: MapPoint[] = [];
let taken: Taken[] = [];
let nextFork: Fork | null = null;
let forkDecided = -1;
let shownForkId = -1;
let forkRightOn: boolean | null = null;

function resetForks() {
  showExplorer(false);
  lastCar = null;
  wondersNear = [];
  $('hud-wonder').hidden = true;
  $('hud-goal').hidden = true;
  $('hud-great').hidden = true;
  ($('minimap') as HTMLCanvasElement).hidden = true;
  miniGrid = null;
  miniRuns = [];
  route = [];
  taken = [];
  tonightMoments = [];
  momentStretch = -1;
  nextFork = null;
  forkDecided = -1;
  shownForkId = -1;
  forkRightOn = null;
  setHidden(hudForkEl, true);
}

function updateForks(s: Float32Array) {
  if (!game) return;
  const car: [number, number] = [s[0], s[1]];
  record(route, { x: car[0], y: car[1], biome: Math.max(0, endlessBiome) });
  nextFork = readFork(game.endless_fork());
  const f = nextFork;
  if (!f || f.id === forkDecided) {
    setHidden(hudForkEl, true);
    return;
  }
  // Once the car is clearly on one leg, that leg is the road on.
  const on = readPicked(game.endless_picked(car[0], car[1]));
  if (on && on.id === f.id) {
    takeFork(f, on.right, car);
    return;
  }
  const ahead = f.s - s[S.road];
  if (ahead > ANNOUNCE_M) {
    setHidden(hudForkEl, true);
    return;
  }
  setHidden(hudForkEl, false);
  if (f.id !== shownForkId) {
    shownForkId = f.id;
    txt('fork-left', `◀ ${Game.biome_name(f.left).toUpperCase()}`);
    txt('fork-right', `${Game.biome_name(f.right).toUpperCase()} ▶`);
    forkLeftEl.style.color = REGION_COLOURS[f.left] ?? '';
    forkRightEl.style.color = REGION_COLOURS[f.right] ?? '';
  }
  const offset = lateral(car, game.endless_aim(car[0], car[1], 0), game.endless_aim(car[0], car[1], 8));
  const right_ = takesRight(offset);
  if (right_ !== forkRightOn) {
    forkRightOn = right_;
    forkLeftEl.classList.toggle('on', !right_);
    forkRightEl.classList.toggle('on', right_);
  }
  txt('fork-dist', forkSign(Math.max(0, ahead)));
}

/// Take junction `f` by leg (`right` for the right-hand one), for the physics and the drawing alike.
function takeFork(f: Fork, right: boolean, car: [number, number]): boolean {
  forkDecided = f.id;
  setHidden(hudForkEl, true);
  const ok = game?.choose_fork(f.id, right) ?? false;
  worker?.postMessage({ type: 'fork', cell: f.id, right });
  const biome = right ? f.right : f.left;
  taken.push({ x: car[0], y: car[1], biome, other: right ? f.left : f.right, right });
  flash(`${Game.biome_name(biome).toUpperCase()} AHEAD · YOUR ROAD`, 3000);
  return ok;
}

// ---------- Hidden wonders and the explorer map (wonders.ts) ----------

/// Wonders found in every world (this browser), the wonders near the car, and when they were last asked for.
const found = parseFound(loadString('apex.wonders', ''));
let wondersNear: WonderAt[] = [];
let wondersAt = -1e9;
let lastCar: [number, number] | null = null;
let mapHeading = 0;

function updateWonders(s: Float32Array) {
  if (!game || endlessSeed === null) return;
  const [x, y] = [s[0], s[1]];
  lastCar = [x, y];
  mapHeading = carHeading(s);
  const now = performance.now();
  if (now - wondersAt > 500) {
    wondersAt = now;
    wondersNear = readWonders(game.endless_wonders(x, y, GOAL_M));
  }
  const world = worldCode(endlessSeed);
  // The goal: the nearest wonder not yet found, named, with the minimap's pip on it. Reaching it finds it and the
  // next one becomes the goal.
  // A waypoint set on the map comes first: the goal line and the minimap's pip point to it until it is reached.
  if (waypoint) {
    const d = Math.hypot(waypoint.x - x, waypoint.y - y);
    if (d <= WAYPOINT_M) {
      flash(`ARRIVED · ${waypoint.name}`, 4000);
      waypoint = null;
    } else {
      const goalEl = $('hud-goal');
      goalEl.hidden = guideRun !== null;
      txt('hud-goal', goalLine(waypoint.name, d));
      updateMinimap(x, y, [waypoint.x - x, waypoint.y - y], now);
      return;
    }
  }
  const near = nearestGoal(wondersNear, world, x, y);
  if (near && near.d <= FOUND_M) {
    const { newKind } = markFound(found, world, near.w);
    saveValue('apex.wonders', found);
    const name = Game.wonder_name(near.w.kind).toUpperCase();
    flash(newKind ? `REACHED · ${name} · ${found.kinds.length} OF ${KINDS}` : `REACHED · ${name}`, 4000);
    return;
  }
  const goalEl = $('hud-goal');
  goalEl.hidden = !near || guideRun !== null;
  if (near) txt('hud-goal', goalLine(Game.wonder_name(near.w.kind).toUpperCase(), near.d));
  updateMinimap(x, y, near ? [near.w.x - x, near.w.y - y] : null, now);
}

/// How far ahead a wonder can be the goal, m.
const GOAL_M = 6000;

function nearestGoal(list: readonly WonderAt[], world: string, x: number, y: number): { w: WonderAt; d: number } | null {
  let best: { w: WonderAt; d: number } | null = null;
  for (const w of list) {
    if (found.places.includes(wonderKey(world, w))) continue;
    const d = Math.hypot(w.x - x, w.y - y);
    if (d <= GOAL_M && (!best || d < best.d)) best = { w, d };
  }
  return best;
}

// ---------- Minimap (minimap.ts) ----------
let miniGrid: LandGrid | null = null;
let miniRuns: Run[] = [];
let miniRunsAt = -1e9;
let miniImg: ImageData | null = null;
/// The land grid round the car: cells of MINI_GRID_CELL m, refreshed once the car is MINI_GRID_MOVE m from its middle.
const MINI_GRID_N = 48;
const MINI_GRID_CELL = 25;
const MINI_GRID_MOVE = 150;

function updateMinimap(x: number, y: number, goal: [number, number] | null, now: number) {
  const canvas = $('minimap') as HTMLCanvasElement;
  if (!game) return;
  canvas.hidden = guideRun !== null;
  if (canvas.hidden) return;
  if (!miniGrid || Math.hypot(x - miniGrid.x, y - miniGrid.y) > MINI_GRID_MOVE) {
    miniGrid = { x, y, cell: MINI_GRID_CELL, n: MINI_GRID_N, land: game.endless_land_map(x, y, MINI_GRID_CELL, MINI_GRID_N) };
  }
  if (now - miniRunsAt > 300) {
    miniRunsAt = now;
    miniRuns = readRuns(game.endless_roads_near(x, y, (MINI_PX / 2) * MINI_M * 1.5, 8));
  }
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  miniImg ??= ctx.createImageData(MINI_PX, MINI_PX);
  drawMini(ctx, miniImg, mapHeading, [x, y], miniGrid, miniRuns, goal);
}

/// The world map (M, Tab or MAP in the pause menu): the continent in the pixel look, centred on the car until
/// dragged, zoomable from the streets round the car out to the whole continent (world-map.ts). Wonders show as
/// question marks (found ones by name) when zoomed in.
const mapView: View = { cx: 0, cy: 0, span: SPANS[1] };
let mapFollow = true;
let mapPaint: { key: string; small: HTMLCanvasElement; labels: Label[]; places: Place[] } | null = null;
/// The place picked on the map (click), and the waypoint the goal line and minimap point to.
let mapPick: Place | null = null;
let waypoint: Place | null = null;
/// How close counts as having reached the waypoint, m.
const WAYPOINT_M = 150;
const mapSource: MapSource = {
  pixels: (x, y, span, n) => game!.world_map_pixels(x, y, span, n),
  marks: (x, y, span) => readMarks(game!.world_map_marks(x, y, span), game!.world_map_names(x, y, span)),
  roads: (x, y, r) => readRuns(game!.endless_roads_near(x, y, r, Math.max(8, r / 150))),
};
function drawExplorer(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext('2d');
  if (!ctx || !game || !lastCar || endlessSeed === null) return;
  const { width: w, height: h } = canvas;
  const [carX, carY] = lastCar;
  if (mapFollow) {
    // The widest view shows the whole continent, so it sits on the continent's middle.
    const mid = mapView.span >= SPANS[SPANS.length - 1] ? game.world_map_middle() : [];
    [mapView.cx, mapView.cy] = mid.length ? [mid[0], mid[1]] : [carX, carY];
  }
  const { cx, cy, span } = mapView;
  // Repaint the pixel image only when the view moves (it is the slow part); the car and labels draw every time.
  const key = `${Math.round(cx / (span / MAP_PX))},${Math.round(cy / (span / MAP_PX))},${span}`;
  if (!mapPaint || mapPaint.key !== key) {
    const { rgba, labels, places } = paintMap(mapSource, mapView);
    const small = mapPaint?.small ?? document.createElement('canvas');
    small.width = MAP_PX; small.height = MAP_PX;
    small.getContext('2d')!.putImageData(new ImageData(rgba as Uint8ClampedArray<ArrayBuffer>, MAP_PX, MAP_PX), 0, 0);
    mapPaint = { key, small, labels: placeLabels(labels, w), places };
  }
  ctx.imageSmoothingEnabled = false;
  ctx.clearRect(0, 0, w, h);
  ctx.drawImage(mapPaint.small, 0, 0, w, h);
  ctx.textAlign = 'center';
  for (const l of mapPaint.labels) {
    ctx.font = l.big ? 'bold 12px monospace' : '10px monospace';
    ctx.fillStyle = 'rgba(0,0,0,0.7)';
    ctx.fillText(l.text, l.x * w + 1, l.y * h - 6);
    ctx.fillStyle = l.big ? '#ffd9a0' : 'rgba(255,255,255,0.8)';
    ctx.fillText(l.text, l.x * w, l.y * h - 7);
  }
  const at = (x: number, y: number) => toMap(cx, cy, span, w, x, y);
  const world = worldCode(endlessSeed);
  if (span <= 15000) {
    ctx.font = 'bold 15px monospace';
    for (const wd of readWonders(game.endless_wonders(carX, carY, span))) {
      const [x, y] = at(wd.x, wd.y);
      if (x < 0 || y < 0 || x > w || y > h) continue;
      const got = found.places.includes(wonderKey(world, wd));
      ctx.fillStyle = got ? '#ffd27a' : '#ffffff';
      ctx.fillText(got ? '◆' : '?', x, y + 5);
    }
  }
  // The waypoint (a line straight to it from the car) and the picked place.
  if (waypoint) {
    const [wx, wy] = at(waypoint.x, waypoint.y);
    const [ax0, ay0] = at(carX, carY);
    ctx.strokeStyle = 'rgba(255,138,76,0.8)';
    ctx.lineWidth = 2;
    ctx.setLineDash([6, 6]);
    ctx.beginPath(); ctx.moveTo(ax0, ay0); ctx.lineTo(wx, wy); ctx.stroke();
    ctx.setLineDash([]);
    diamond(ctx, wx, wy, 8, '#ff8a4c');
  }
  if (mapPick) {
    const [qx, qy] = at(mapPick.x, mapPick.y);
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = 2;
    ctx.strokeRect(Math.round(qx) - 9, Math.round(qy) - 9, 18, 18);
  }
  // The car, pointing the way it is going (on the rim when it is off the map).
  const [ax, ay] = at(carX, carY);
  const [px, py] = [Math.min(w - 8, Math.max(8, ax)), Math.min(h - 8, Math.max(8, ay))];
  ctx.save();
  ctx.translate(px, py);
  ctx.rotate(-mapHeading);
  ctx.fillStyle = '#ff8a4c';
  ctx.strokeStyle = '#000';
  ctx.lineWidth = 2;
  ctx.beginPath();
  ctx.moveTo(10, 0);
  ctx.lineTo(-7, 6);
  ctx.lineTo(-7, -6);
  ctx.closePath();
  ctx.stroke();
  ctx.fill();
  ctx.restore();
  txt('map-count', `${spanText(span)} ACROSS · WONDERS ${found.places.filter((p) => p.startsWith(world + ':')).length} FOUND`);
}

function diamond(ctx: CanvasRenderingContext2D, x: number, y: number, r: number, fill: string) {
  ctx.fillStyle = fill;
  ctx.strokeStyle = '#000';
  ctx.lineWidth = 2;
  ctx.beginPath();
  ctx.moveTo(x, y - r); ctx.lineTo(x + r, y); ctx.lineTo(x, y + r); ctx.lineTo(x - r, y);
  ctx.closePath();
  ctx.stroke();
  ctx.fill();
}

/// Show the picked place under the map with what can be done there.
function showPick() {
  const bar = $('map-pick');
  bar.hidden = !mapPick;
  if (!mapPick || !lastCar) return;
  const d = Math.hypot(mapPick.x - lastCar[0], mapPick.y - lastCar[1]);
  txt('map-pick-name', `${mapPick.name} · ${mapPick.kind} · ${d < 1000 ? Math.round(d) + ' M' : (d / 1000).toFixed(d < 10000 ? 1 : 0) + ' KM'}`);
  const same = waypoint && waypoint.x === mapPick.x && waypoint.y === mapPick.y;
  txt('map-route', same ? 'CLEAR ROUTE' : 'SET ROUTE');
  // Fast travel goes to places (they have roads); a pin is only for a route.
  ($('map-travel') as HTMLButtonElement).hidden = mapPick.kind === 'SPOT';
}

/// Fast travel: the car moves to the road nearest the picked place, the map closes and the drive goes on there.
function travelTo(p: Place) {
  if (!worker) return;
  worker.postMessage({ type: 'travel', x: p.x, y: p.y });
  if (waypoint && waypoint.x === p.x && waypoint.y === p.y) waypoint = null;
  mapPick = null;
  // The land there shows (sky, title, sound) as soon as the car arrives.
  journey.landAt = -1e9;
  closePausePanel();
  if (screen === 'pause') togglePause();
  flash(`WELCOME TO ${p.name}`, 3000);
}

function zoomMap(dir: number) {
  mapView.span = zoomStep(mapView.span, dir);
  drawExplorer($('explorer-map') as HTMLCanvasElement);
}
{
  const canvas = $('explorer-map') as HTMLCanvasElement;
  let drag: { x: number; y: number; cx: number; cy: number } | null = null;
  canvas.addEventListener('wheel', (e) => { e.preventDefault(); zoomMap(e.deltaY > 0 ? 1 : -1); }, { passive: false });
  canvas.addEventListener('pointerdown', (e) => {
    drag = { x: e.clientX, y: e.clientY, cx: mapView.cx, cy: mapView.cy };
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener('pointermove', (e) => {
    if (!drag) return;
    const r = canvas.getBoundingClientRect();
    const k = mapView.span / r.width;
    if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 3) return;
    mapFollow = false;
    mapView.cx = drag.cx - (e.clientX - drag.x) * k;
    mapView.cy = drag.cy + (e.clientY - drag.y) * k;
    drawExplorer(canvas);
  });
  canvas.addEventListener('pointerup', (e) => {
    const moved = drag && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) >= 3;
    drag = null;
    if (moved || !mapPaint) return;
    // A click: pick the place under it (a name within 14 px), or else a pin on that spot.
    const r = canvas.getBoundingClientRect();
    const [x, y] = fromMap(mapView, r.width, e.clientX - r.left, e.clientY - r.top);
    const reach = (14 / r.width) * mapView.span;
    mapPick = pickPlace(mapPaint.places, x, y, reach) ?? { x, y, name: 'PIN', kind: 'SPOT' };
    showPick();
    drawExplorer(canvas);
  });
  $('map-route').onclick = () => {
    if (!mapPick) return;
    const same = waypoint && waypoint.x === mapPick.x && waypoint.y === mapPick.y;
    waypoint = same ? null : mapPick;
    showPick();
    drawExplorer(canvas);
  };
  $('map-travel').onclick = () => { if (mapPick) travelTo(mapPick); };
  $('map-in').onclick = () => zoomMap(-1);
  $('map-out').onclick = () => zoomMap(1);
  $('map-here').onclick = () => { mapFollow = true; drawExplorer(canvas); };
}

let explorerTimer = 0;
/// Whether M opened the map from the drive and paused it (closing it then drives on).
let mapPaused = false;
function showExplorer(on: boolean) {
  const el = $('explorer');
  if (on) fadeShow(el); else fadeHide(el);
  clearInterval(explorerTimer);
  if (on) {
    mapFollow = true;
    mapPick = null;
    showPick();
    drawExplorer($('explorer-map') as HTMLCanvasElement);
    explorerTimer = window.setInterval(() => drawExplorer($('explorer-map') as HTMLCanvasElement), 1000);
  }
}
/// M while driving: pause and open the map. M again (or Esc) closes it and drives on.
function openMapFromDrive() {
  if (screen !== 'hud' || endlessSeed === null) return;
  togglePause();
  if ((screen as string) !== 'pause') return;
  mapPaused = true;
  pausePanel('explorer');
}
$('explorer-close').onclick = () => closePausePanel();

/// From the pause menu: the map or the postcards over the paused road (the pause menu steps aside until they close),
/// so touch and gamepad players reach them too.
function pausePanel(which: 'explorer' | 'album') {
  if (screen !== 'pause' || endlessSeed === null) return;
  fadeHide($('pause'));
  if (which === 'explorer') showExplorer(true); else showAlbum(true);
  $(`${which}-close`).focus({ preventScroll: true });
}
/// Close the map or postcards; from the pause menu, the menu comes back.
function closePausePanel() {
  showExplorer(false);
  showAlbum(false);
  if (mapPaused) {
    mapPaused = false;
    if (screen === 'pause') { togglePause(); return; }
  }
  if (screen === 'pause') {
    fadeShow($('pause'));
    pushDialog($('pause'), $('pause').querySelector<HTMLElement>('.primary'));
  }
}

/// Draw tonight's route on a canvas: the road coloured by region, a ring where each fork was taken.
/// Tonight's physics measurements (lessons.ts).
let nightMeter = new NightMeter();

/// The grip ring: every sampled moment of the night as a dot, cornering across and braking down, with rings at
/// each g.
function drawRing(canvas: HTMLCanvasElement, m: NightMeasures) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const { width: w, height: h } = canvas;
  ctx.clearRect(0, 0, w, h);
  const max = Math.max(1.5, Math.ceil(m.peakG));
  const r = Math.min(w, h) / 2 - 6;
  const cx = w / 2;
  const cy = h / 2;
  ctx.strokeStyle = 'rgba(255,255,255,0.18)';
  ctx.lineWidth = 1;
  for (let g = 1; g <= max; g++) {
    ctx.beginPath();
    ctx.arc(cx, cy, (r * g) / max, 0, Math.PI * 2);
    ctx.stroke();
  }
  ctx.beginPath();
  ctx.moveTo(cx - r, cy); ctx.lineTo(cx + r, cy);
  ctx.moveTo(cx, cy - r); ctx.lineTo(cx, cy + r);
  ctx.stroke();
  ctx.fillStyle = 'rgba(255,138,76,0.75)';
  for (const [lat, long] of m.dots) {
    // Braking (negative long g) is drawn downwards, like the car's nose diving.
    ctx.fillRect(cx + (lat / max) * r - 1, cy - (long / max) * r - 1, 2, 2);
  }
  ctx.fillStyle = 'rgba(255,255,255,0.6)';
  ctx.font = '10px monospace';
  ctx.fillText(`${max} G`, cx + r - 28, cy - 4);
  ctx.fillText('BRAKE', cx + 4, cy + r - 2);
}

/// The dawn tree (tree.ts): tonight's forks from dusk at the bottom to dawn at the top, roads not taken greyed.
function drawTree(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const { width: w, height: h } = canvas;
  ctx.clearRect(0, 0, w, h);
  const start = route.length ? route[0].biome : 0;
  const { segments, labels } = treeLayout(start, taken, w, h);
  ctx.lineCap = 'round';
  for (const sg of segments) {
    ctx.strokeStyle = REGION_COLOURS[sg.biome] ?? '#ccc';
    ctx.globalAlpha = sg.taken ? 1 : 0.35;
    ctx.lineWidth = sg.taken ? 4 : 2;
    ctx.setLineDash(sg.taken ? [] : [4, 4]);
    ctx.beginPath();
    ctx.moveTo(sg.x0, sg.y0);
    ctx.lineTo(sg.x1, sg.y1);
    ctx.stroke();
  }
  ctx.setLineDash([]);
  ctx.globalAlpha = 0.6;
  ctx.font = '10px monospace';
  ctx.fillStyle = '#ffffff';
  for (const l of labels) {
    ctx.textAlign = l.align;
    ctx.fillText(Game.biome_name(l.biome).toUpperCase(), l.x, l.y + 3);
  }
  ctx.globalAlpha = 1;
  ctx.textAlign = 'center';
  ctx.fillText('DAWN', w / 2, 10);
  ctx.fillText('DUSK', w / 2, h - 2);
}

function drawMap(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const { width: w, height: h } = canvas;
  ctx.clearRect(0, 0, w, h);
  if (route.length < 2) return;
  const at = fitter(route, w, h, 10);
  ctx.lineWidth = 3;
  ctx.lineCap = 'round';
  for (let i = 1; i < route.length; i++) {
    const [ax, ay] = at(route[i - 1].x, route[i - 1].y);
    const [bx, by] = at(route[i].x, route[i].y);
    ctx.strokeStyle = REGION_COLOURS[route[i].biome] ?? '#ccc';
    ctx.beginPath();
    ctx.moveTo(ax, ay);
    ctx.lineTo(bx, by);
    ctx.stroke();
  }
  ctx.lineWidth = 2;
  for (const t of taken) {
    const [x, y] = at(t.x, t.y);
    ctx.strokeStyle = '#ffffff';
    ctx.beginPath();
    ctx.arc(x, y, 5, 0, Math.PI * 2);
    ctx.stroke();
  }
  const end = route[route.length - 1];
  const [ex, ey] = at(end.x, end.y);
  ctx.fillStyle = '#ff8a4c';
  ctx.fillRect(ex - 3, ey - 3, 6, 6);
}

/// The roadside: places ahead, stops with the camera panning round, postcards, fuel and checkpoints.
function updateRoadside(s: Float32Array, flashed: boolean) {
  if (!game) return;
  const road = s[S.road];
  if (Math.abs(road - placesAt) > 150) {
    placesAt = road;
    roadside.setPlaces(parsePlaces(game.endless_places(road - 200, road + 1500)));
  }
  const now = performance.now();
  const dt = roadsideAt > 0 ? Math.min(0.25, (now - roadsideAt) / 1000) : 0;
  roadsideAt = now;
  const said = roadside.update({ s: road, speed: s[S.speed], burnt: s[S.fuel], dt, biome: endlessBiome });
  if (said.flash && !flashed) flash(said.flash, 3000);
  if (said.stamp) saveValue('apex.postcards', [...postcards]);
  const fuel = roadside.fuel;
  const ahead = roadside.ahead(road, Kind.Fuel);
  // Fuel stays off the screen until it starts to matter (or while the tank fills at a station).
  const filling = fuel > lastFuel + 1e-4;
  lastFuel = fuel;
  setHidden(hudDeltaEl, !(fuel < FUEL_SHOW_L || filling));
  txt('hud-delta', `FUEL ${fuel.toFixed(1)} L${ahead !== null && !filling ? ` · STATION ${(ahead / 1000).toFixed(1)} KM` : ''}`);
  setClass(hudDeltaEl, fuel < LOW_L ? 'warn small' : 'small');
  // Stopped at a stall, viewpoint or village: the camera swings slowly round the car and the view.
  if (roadside.panning && !cinema.on) {
    game.set_camera_rig(4, 0, 2.2 + roadside.panT * 0.16, 0.18, 13);
    wasPanning = true;
  } else if (wasPanning) {
    wasPanning = false;
    aimRig();
  }
}

/// The postcard album (B on the endless road, and from the setup card).
function showAlbum(on: boolean) {
  const el = $('album');
  if (!on) { fadeHide(el); return; }
  fadeShow(el);
  const keys = albumKeys();
  const extra = [...postcards].filter((k) => !keys.includes(k));
  $('album-count').textContent = `${keys.filter((k) => postcards.has(k)).length} OF ${keys.length}`;
  $('album-grid').innerHTML = [...keys, ...extra].map((k) => {
    const got = postcards.has(k);
    return `<div class="postcard${got ? ' got' : ''}">${got ? '' : '? '}${stampLabel(k)}</div>`;
  }).join('');
}
$('album-close').onclick = () => closePausePanel();

const SKY_NEWS: Record<Sky, string> = { clear: ' · SKIES CLEARING', cloudy: ' · CLOUD ROLLING IN', rain: ' · RAIN AHEAD', fog: ' · MIST AHEAD' };

/// Run the endless clock and weather: the sky every frame, so dusk and a change of weather roll in smoothly, and
/// the road's water about once a second.
function updateJourney(s: Float32Array) {
  const now = performance.now();
  // The clock runs with driving time (while the car moves and the game isn't paused), dusk to dawn.
  const step = journey.tickAt ? Math.min((now - journey.tickAt) / 1000, 0.1) : 0;
  journey.tickAt = now;
  journey.road = Math.max(0, s[S.road]);
  // The trip's distance, m: in the open world each road keeps its own distances, so they don't add up to a trip.
  if (!paused) journey.odo += (Math.abs(s[S.speed]) / 3.6) * step;
  if (!paused && Math.abs(s[S.speed]) > 10 && !nightDone(journey.hour)) {
    journey.hour = advanceNight(journey.hour, step);
    journey.driven += step;
    nightMeter.add({ kmh: Math.abs(s[S.speed]), latG: s[S.latG], longG: s[S.longG], brake: s[S.brake], frontShare: s[S.front] }, step);
  }
  const chapter = chapterAt(journey.hour).name;
  if (chapter !== journey.chapter) {
    if (journey.chapter) flash(`${chapter} · ${clockText(journey.hour)}`, 3000);
    journey.chapter = chapter;
  }
  if (!journey.dawnShown && nightDone(journey.hour)) {
    journey.dawnShown = true;
    showDawn(s);
  }
  txt('hud-clock', clockText(journey.hour));
  if (!paused) journey.t += step;
  // The rain and mist where the car is, eased so a storm's edge rolls in over a second or two.
  if (now - journey.sampledAt > 100 && game) {
    const dt = journey.sampledAt ? Math.min((now - journey.sampledAt) / 1000, 0.5) : 1;
    journey.sampledAt = now;
    const w = game.endless_weather(s[0], s[1], journey.t);
    if (w.length) {
      const k = Math.min(1, dt * 1.5);
      journey.rain += (w[0] - journey.rain) * k;
      journey.fog += (w[1] - journey.fog) * k;
      journey.wet = w[2];
    }
  }
  // The land's own sky eases over the road driven (not a fixed time), so it changes as smoothly at any speed.
  const rolled = Math.max(0, journey.road - journey.cloudAt);
  journey.cloudAt = journey.road;
  const cloudy = journey.sky === 'cloudy' ? 1 : 0;
  journey.cloud += Math.sign(cloudy - journey.cloud) * Math.min(Math.abs(cloudy - journey.cloud), rolled / CLOUD_ROLL);
  // Rain and mist (which may come together) over that sky, each by how deep in it the car is.
  const storm = Math.min(1, Math.max(journey.rain, journey.fog));
  const wet = journey.rain + journey.fog;
  const [rainShare, fogShare] = wet > 1e-4 ? [storm * journey.rain / wet, storm * journey.fog / wet] : [0, 0];
  const calm = 1 - storm;
  game?.set_sky_mix(journey.hour, calm * (1 - journey.cloud), calm * journey.cloud, rainShare, fogShare);

  if (now - journey.lastAt < 250) return;
  journey.lastAt = now;
  worker?.postMessage({ type: 'wetness', value: journey.wet });
  // Tell the driver about weather a kilometre or so up the road, once a minute at most.
  if (game && storm < 0.1 && journey.t - journey.toldAt > 60) {
    const ahead = game.endless_aim(s[0], s[1], 1200);
    if (ahead.length) {
      const [r, f] = game.endless_weather(ahead[0], ahead[1], journey.t);
      if (Math.max(r, f) > 0.3) {
        journey.toldAt = journey.t;
        flash(r >= f ? 'RAIN AHEAD' : 'MIST AHEAD', 2500);
      }
    }
  }
}

/// A land's own sky without the rain or mist, which now come as places on the wind.
function cloudOnly(sky: Sky): Sky {
  return sky === 'rain' || sky === 'fog' ? 'cloudy' : sky;
}

// ---------- Driving ----------

/// The driving model (the old Realistic/Fun/Sandbox picker is gone; a saved choice still applies).
const mode = settings.mode;
let messageUntil = 0;
const assists = (): Assists => modeAssists(mode);

function showAssistChips() {
  // Fun mode shifts for you; the others get gear buttons above the pedals.
  touch.showShift(mode !== 'fun');
  touch.release();
}

// ---------- Weather ----------

type Weather = 'clear' | 'cloudy' | 'rain' | 'fog';
/// The run starts clear; the endless road brings its own weather as it goes (journey.ts).
const conditions: { hour: number; weather: Weather } = { hour: -1, weather: 'clear' };
/// Nights driven to sunrise in this browser, and what the last dawn asked the player to try.
let nightsDone = loadNumber('apex.nights', 0);

const SLICE_COLOURS: Record<string, string> = {
  engine: '#6b7286', drag: '#7fb6ff', brakes: '#ff6a4c', tyres: '#f2b45a', rolling: '#8fe0a8',
  drivetrain: '#c79bff', engineBraking: '#ff9ec7', other: '#4a5268', kept: '#e8eaf0',
};

// ---------- The dawn garage (garage.ts) ----------

/// The F1 car's own file, its setup sheet (upgrade files), the setup the next night is driven on, the one being
/// tried in the garage, and the name of the change made before the night now being driven.
let baseVehicle = '';
let setupFiles: Record<string, unknown>[] = [];
let drivenSetup: Setup = readSetup(loadObject<object>('apex.setup', {}));
let garageSetup: Setup = {};
let garageSeq = 0;
const garagePerf = new GaragePerfCache();

/// The car built from the base file and a setup's upgrade files.
async function buildSetup(setup: Setup): Promise<string> {
  const parts = partsFor(setup, setupFiles);
  if (!parts.length || !baseVehicle) return baseVehicle || vehicle;
  try {
    return await workerCall('build', baseVehicle, JSON.stringify(parts));
  } catch (e) {
    console.warn('could not build the setup, driving the car as it comes:', e);
    return baseVehicle;
  }
}

function openGarage() {
  garageSetup = { ...drivenSetup };
  renderGarage();
  show('garage');
}

function optionName(group: string, id: string): string {
  return setupSheet(setupFiles).find((g) => g.group === group)?.options.find((o) => o.id === id)?.name ?? '';
}

function renderGarage() {
  const sheet = setupSheet(setupFiles);
  const changed = changes(drivenSetup, garageSetup);
  const root = $('garage-sheet');
  root.replaceChildren();
  for (const g of sheet) {
    const row = document.createElement('div');
    row.className = `garage-group${changed.includes(g.group) ? ' changed' : ''}`;
    const label = document.createElement('span');
    label.className = 'label';
    label.textContent = g.label;
    const chips = document.createElement('div');
    chips.className = 'chips';
    chips.setAttribute('role', 'radiogroup');
    chips.setAttribute('aria-label', g.label);
    const chosen = garageSetup[g.group] ?? '';
    for (const o of g.options) {
      const b = document.createElement('button');
      b.className = 'chip-btn';
      b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', String(o.id === chosen));
      b.textContent = o.name.toUpperCase();
      b.onclick = () => {
        if (o.id === chosen) return;
        garageSetup = pick(drivenSetup, g.group, o.id);
        renderGarage();
      };
      chips.append(b);
    }
    const desc = document.createElement('p');
    desc.className = 'body muted-text';
    desc.textContent = g.options.find((o) => o.id === chosen)?.description ?? '';
    row.append(label, chips, desc);
    root.append(row);
  }
  $('garage-drive').textContent = changed.length ? 'DRIVE THE NEXT NIGHT WITH THIS CHANGE' : 'DRIVE THE NEXT NIGHT';
  void testStrip(changed);
}

/// The before/after figures for the change being tried (the physics drives both cars on a test strip).
async function testStrip(changed: string[]) {
  const seq = ++garageSeq;
  garagePerf.cancelPending();
  const out = $('garage-figures');
  txt('garage-test-title', changed.length ? `TEST STRIP · ${optionName(changed[0], garageSetup[changed[0]] ?? '').toUpperCase() || 'BACK TO STANDARD'}` : 'TEST STRIP · THE CAR AS YOU DROVE IT');
  out.textContent = 'TESTING...';
  try {
    const baseKey = baseVehicle || vehicle;
    const sheet = (setup: Setup) => garagePerf.get(baseKey, setup, async () => {
      const car = await buildSetup(setup);
      return { ...(JSON.parse(await workerCall('perf', car)) as Record<string, number>), downforce_250_kg: downforceKg(car) };
    });
    const before = await sheet(drivenSetup);
    if (seq !== garageSeq) return;
    const after = changed.length ? await sheet(garageSetup) : before;
    if (seq !== garageSeq) return;
    out.replaceChildren();
    const head = document.createElement('div');
    head.className = 'garage-fig label';
    head.append(...['', 'LAST NIGHT', changed.length ? 'WITH THE CHANGE' : ''].map((t) => Object.assign(document.createElement('span'), { textContent: t })));
    out.append(head);
    for (const f of figures(before, after)) {
      const row = document.createElement('div');
      row.className = 'garage-fig';
      const a = Object.assign(document.createElement('span'), { textContent: changed.length ? f.after : '' });
      if (f.better !== null) a.className = f.better ? 'up' : 'down';
      row.append(Object.assign(document.createElement('span'), { textContent: f.label }), Object.assign(document.createElement('span'), { textContent: f.before }), a);
      out.append(row);
    }
  } catch (e) {
    if (seq === garageSeq && !isPerfCancelled(e)) out.textContent = `The test strip failed: ${e instanceof Error ? e.message : String(e)}`;
  }
}

async function driveFromGarage() {
  garageSeq += 1;
  garagePerf.cancelPending();
  const changed = changes(drivenSetup, garageSetup);
  saveValue('apex.setup.change', changed.length ? optionName(changed[0], garageSetup[changed[0]] ?? '') || 'Back to standard' : '');
  drivenSetup = { ...garageSetup };
  saveValue('apex.setup', drivenSetup);
  vehicle = await buildSetup(drivenSetup);
  game?.set_vehicle(vehicle);
  startEndless();
}

$('garage-drive').onclick = () => {
  garageSeq += 1;
  garagePerf.cancelPending();
  curtain(driveFromGarage);
};
$('garage-back').onclick = () => {
  garageSeq += 1;
  garagePerf.cancelPending();
  show('dawn');
};

/// Sunrise: stop the night, add it up, and show the dawn card (dawn.ts).
function showDawn(s: Float32Array) {
  nightsDone += 1;
  saveValue('apex.nights', nightsDone);
  const last = readMemory(loadObject<object>('apex.dawn.last', {}));
  const card = dawnCard(booksFromState(s, S.books), s[S.fuel], journey.driven / 60, nightsDone, last);
  saveValue('apex.dawn.last', card.memory);
  dawnNumbers = { km: card.km, kmh: card.kmh };
  txt('dawn-night', `NIGHT ${card.night} · ${clockText(journey.hour)}`);
  txt('dawn-km', `${card.km.toFixed(1)} KM`);
  txt('dawn-kmh', `${Math.round(card.kmh)} KM/H`);
  txt('dawn-fuel', `${card.litres.toFixed(1)} L`);
  const bar = $('dawn-bar');
  const legend = $('dawn-legend');
  bar.replaceChildren();
  legend.replaceChildren();
  for (const sl of card.slices) {
    const seg = document.createElement('span');
    seg.style.width = `${(sl.share * 100).toFixed(2)}%`;
    seg.style.background = SLICE_COLOURS[sl.key] ?? '#888';
    seg.title = `${sl.label} ${Math.round(sl.share * 100)}%`;
    bar.append(seg);
    if (sl.share < 0.01) continue;
    const item = document.createElement('span');
    const dot = document.createElement('i');
    dot.style.background = seg.style.background;
    item.append(dot, `${sl.label} ${Math.round(sl.share * 100)}%`);
    legend.append(item);
  }
  const change = loadString('apex.setup.change', '');
  const judged = [change ? `LAST NIGHT'S GARAGE CHANGE: ${change.toUpperCase()}.` : '', card.judgement?.text ?? ''].filter(Boolean).join(' ');
  $('dawn-judge').hidden = !judged;
  txt('dawn-judge', judged);
  txt('dawn-route', taken.length ? `THE ROUTE · ${taken.length} FORK${taken.length > 1 ? 'S' : ''}, ${taken.map((t) => Game.biome_name(t.biome).toUpperCase()).join(', ')}` : 'THE ROUTE');
  drawMap($('dawn-map') as HTMLCanvasElement);
  drawTree($('dawn-tree') as HTMLCanvasElement);
  const seen = [...new Set(tonightMoments)].map((k) => MOMENT_NAMES[k]);
  txt('dawn-moments', seen.length ? `RARE MOMENTS TONIGHT · ${seen.join(', ')}` : 'NO RARE MOMENTS TONIGHT · THEY COME ROUND ONE STRETCH IN FOUR OR SO');
  txt('dawn-world', endlessSeed === null ? '' : `WORLD ${worldCode(endlessSeed)}`);
  txt('dawn-lesson-title', card.lesson.title);
  txt('dawn-fact', card.lesson.fact);
  txt('dawn-change', card.lesson.change);
  txt('dawn-measure', card.lesson.measure);
  txt('dawn-lesson-world', card.lesson.world);
  txt('dawn-engine', card.engine);
  txt('dawn-energy', card.fuel);
  const measures = nightMeter.measures();
  const phys = physicsLesson(physicsTopic(card.night, measures), measures);
  txt('dawn-phys-title', phys.title);
  txt('dawn-phys-fact', phys.fact);
  txt('dawn-phys-world', phys.world);
  const ring = $('dawn-ring') as HTMLCanvasElement;
  ring.hidden = phys.topic !== 'ring';
  if (phys.topic === 'ring') drawRing(ring, measures);
  $('dawn-hybrid').hidden = !card.hybrid;
  txt('dawn-hybrid', card.hybrid);
  paused = true;
  touch.release();
  worker?.postMessage({ type: 'pause', paused: true });
  ownMusic.setPaused(true);
  radio.setPaused(true);
  show('dawn');
}

/// After sunrise the road goes on in daylight, the clock stopped at 06:30.
function keepDriving() {
  paused = false;
  worker?.postMessage({ type: 'pause', paused: false });
  ownMusic.setPaused(false);
  radio.setPaused(false);
  show('hud');
}

/// Water on the road for the physics at the start of a run.
function wetness(): number {
  return conditions.weather === 'rain' ? 1 : 0;
}
function applyConditions() {
  // Always night: the Night Run look keeps its own clock, so the game gets no hour of its own.
  game?.set_conditions(-1, conditions.weather);
}

function togglePause() {
  if (!racing || finished) return;
  paused = !paused;
  touch.release();
  worker?.postMessage({ type: 'pause', paused });
  ownMusic.setPaused(paused);
  radio.setPaused(paused);
  if (paused) {
    endlessBestSaver.flush();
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
  endlessBestSaver.flush();
  leaveEndless();
  stopGuide();
  ownMusic.stop();
  radio.stop();
  prepareTitle();
  show('title');
}

function resetCar() {
  worker?.postMessage({ type: 'reset' });
  flash('BACK ON THE ROAD', 2000);
}

function cycleView() {
  settings.view = (settings.view + 1) % 4;
  game?.set_view(settings.view);
  saveSettings();
  syncSettings();
  flash(['CHASE CAMERA', 'FAR CAMERA', 'BONNET CAMERA', 'COCKPIT'][settings.view], 1000);
}

// ---------- First drives' controls guide (guide.ts) ----------

/// How many runs have shown the guide (in this browser).
let guideRuns = loadNumber('apex.guide.runs', 0);
/// The guide on this run: seconds driven (pauses don't count) and when last counted, or null when it is not up.
let guideRun: { t: number; last: number } | null = null;

function startGuide() {
  const box = $('hud-guide');
  if (!guideDue(guideRuns)) { box.hidden = true; guideRun = null; return; }
  guideRuns++;
  saveValue('apex.guide.runs', guideRuns);
  const padOn = typeof navigator.getGamepads === 'function' && [...navigator.getGamepads()].some((p) => p?.connected);
  const device = deviceFor(settings.touch, padOn);
  $('guide-rows').replaceChildren(...guideRows(device, settings.touchSteer).flatMap(([action, key]) =>
    [el('span', 'label', action), el('span', 'keycap', key)]));
  $('guide-goal').textContent = GUIDE_GOAL;
  box.classList.toggle('touch', device === 'touch');
  box.classList.remove('out');
  box.hidden = false;
  guideRun = { t: 0, last: performance.now() };
}

function updateGuide(s: Float32Array, now: number) {
  if (!guideRun) return;
  guideRun.t += Math.min(0.1, Math.max(0, (now - guideRun.last) / 1000));
  guideRun.last = now;
  if (guideUp(guideRun.t, Math.max(0, s[S.road]))) return;
  guideRun = null;
  const box = $('hud-guide');
  box.classList.add('out');
  window.setTimeout(() => { if (!guideRun) box.hidden = true; }, 700);
}

function stopGuide() {
  guideRun = null;
  $('hud-guide').hidden = true;
}

/// Messages over the middle of the drive are gone (Dev: keep the screen clear): what they said shows on the HUD's
/// goal line, the map and the pause menu instead. Kept as a no-op so callers stay simple.
const FLASH_OFF = true;
function flash(text: string, ms: number) {
  if (FLASH_OFF) return;
  if (isOpen(hudMessageEl) && hudMessageEl.textContent !== text) {
    // A new message over an old one: play its entrance again.
    hudMessageEl.classList.remove('again');
    void hudMessageEl.offsetWidth;
    hudMessageEl.classList.add('again');
  }
  hudMessageEl.textContent = text;
  fadeShow(hudMessageEl);
  messageUntil = performance.now() + ms;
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
const el = (tag: string, cls = '', text = ''): HTMLElement => { const e = document.createElement(tag); if (cls) e.className = cls; e.textContent = text; return e; };

let hudTick = 0;
/// The fuel line shows below this, L, and while the tank fills.
const FUEL_SHOW_L = 8;
let lastFuel = 0;

function updateHud(s: Float32Array, now: number) {
  const speed = settings.mph ? s[S.speed] * 0.621371 : s[S.speed];
  txt('hud-speed', Math.round(Math.abs(speed)).toString());
  const gear = s[S.gear];
  txt('hud-gear', gear === 0 ? 'N' : gear < 0 ? 'R' : String(gear));
  const rpm = s[S.rpm];
  const redline = s[S.redline] || 7500;
  const lit = Math.round((rpm / redline) * rpmBars.length);
  if (lit !== rpmLit) {
    rpmLit = lit;
    rpmBars.forEach((b, i) => {
      const zone = i >= rpmBars.length - 3 ? 'red' : i >= rpmBars.length - 7 && i < lit ? 'hi' : '';
      b.className = `${i < lit ? 'on' : ''} ${zone}`;
    });
  }

  updateEndlessHud(s);
  updateGuide(s, now);

  // Every few frames is plenty for the rest.
  if (++hudTick % 6) return;
  // Only what needs the driver's attention right now: a tow, brakes that are fading, a battery running dry.
  const draft = s[S.draft] ?? 0;
  setHidden(hudDraftEl, !(draft > 0.05));
  if (draft > 0.05) txt('hud-draft', `SLIPSTREAM -${Math.round(draft * 100)}% DRAG`);
  const store = s[S.store];
  const lowStore = store >= 0 && store < 0.2;
  setHidden(hudErsEl, !lowStore);
  if (lowStore) txt('hud-ers', store < 0.05 ? 'BATTERY EMPTY' : `BATTERY ${Math.round(store * 100)}%`);
  setHidden(hudBrakesEl, !((s[S.brakeBite] ?? 1) < 0.97 && s[S.brakeTemp] > 500));
  if (now > messageUntil) fadeHide(hudMessageEl);
}

function fillPause() {
  if (!state) return;
  const s = state;
  $('p-lap').textContent = `${(journey.odo / 1000).toFixed(2)} KM`;
  $('p-best').textContent = `${(endlessBest / 1000).toFixed(1)} KM`;
  const top = settings.mph ? s[S.top] * 0.621371 : s[S.top];
  $('p-top').textContent = `${Math.round(top)} ${settings.mph ? 'MPH' : 'KM/H'}`;
  $('p-world').textContent = endlessSeed === null ? '-' : worldCode(endlessSeed);
  drawMap($('p-map') as HTMLCanvasElement);
}

// ---------- Controls and settings screen ----------

const KEYMAP: Record<string, [string, string][]> = {
  keyboard: [['THROTTLE', 'W / UP'], ['BRAKE', 'S / DOWN'], ['STEER', 'A D / LEFT RIGHT'], ['HANDBRAKE', 'SPACE'],
    ['SHIFT UP', 'E'], ['SHIFT DOWN', 'Q'], ['CLUTCH (HOLD)', 'C'], ['CAMERA', 'V'], ['BACK ON TRACK', 'R'],
    ['NEXT SONG', '.'], ['MUSIC ON/OFF', 'N'], ['POSTCARDS', 'B'], ['MAP', 'M'], ['FILM CAMERA', 'F'], ['PAUSE', 'ESC']],
  gamepad: [['THROTTLE', 'RIGHT TRIGGER'], ['BRAKE', 'LEFT TRIGGER'], ['STEER', 'LEFT STICK'], ['HANDBRAKE', 'A'],
    ['SHIFT UP', 'RIGHT BUMPER'], ['SHIFT DOWN', 'LEFT BUMPER'], ['CLUTCH (HOLD)', 'X'], ['CAMERA', 'Y'],
    ['PAUSE', 'START']],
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
  txt('hud-unit', settings.mph ? 'MPH' : 'KM/H');
  $('fps').hidden = !settings.fps;
  $('touch').hidden = !settings.touch;
  $('set-tsteer-row').hidden = !settings.touch;
  for (const b of all('[data-tsteer]')) b.setAttribute('aria-checked', String(b.dataset.tsteer === settings.touchSteer));
  $<HTMLInputElement>('set-sound').checked = settings.sound;
  const c = settings.curves;
  const dials: [string, number, (v: number) => string][] = [
    ['set-dead', c.deadzone, (v) => `${Math.round(v * 100)}%`],
    ['set-lin', c.linearity, (v) => v.toFixed(1)],
    ['set-tgam', c.throttleGamma, (v) => v.toFixed(1)],
    ['set-bgam', c.brakeGamma, (v) => v.toFixed(1)],
    ['set-fb', c.feedback, (v) => `${Math.round(v * 100)}%`],
    ['set-shake', settings.shake, (v) => `${Math.round(v * 100)}%`],
    ['set-fovkick', settings.fovKick, (v) => `${Math.round(v * 100)}%`],
    ['set-range', settings.wheel?.rangeDeg ?? 900, (v) => `${v}°`],
    ['set-lock', settings.wheel?.carLockDeg ?? 540, (v) => `${v}°`],
  ];
  for (const [id, v, fmt] of dials) {
    $<HTMLInputElement>(id).value = String(v);
    $(`${id}-v`).textContent = fmt(v);
  }
  for (const id of ['set-range', 'set-lock', 'wheel-clear']) $<HTMLInputElement>(id).disabled = !settings.wheel;
  $<HTMLInputElement>('set-ffb-invert').checked = settings.ffbInvert;
  $('wheel-name').textContent = settings.wheel ? settings.wheel.id.replace(/\(.*$/, '').trim().toUpperCase().slice(0, 32) || 'WHEEL' : 'NONE SET UP';
  $('wheel-ffb').textContent = ffb.connected ? `FORCE FEEDBACK: ${ffb.name.toUpperCase()}` : 'CONNECT FORCE FEEDBACK';
  $<HTMLButtonElement>('wheel-ffb').disabled = !hidAvailable();
  game?.set_camera_fx(settings.shake, settings.fovKick);
  floorFor.level = -1;
  for (const b of all('[data-effects]')) b.setAttribute('aria-checked', String(Number(b.dataset.effects) === settings.effects));
  for (const b of all('[data-hdr]')) b.setAttribute('aria-checked', String((b.dataset.hdr === '1') === settings.hdr));
  if (game) {
    game.set_hdr_display(settings.hdr);
    $('hdr-note').textContent = game.hdr_display_available() ? '' : 'NOT AVAILABLE HERE';
    $('backend-tag').textContent = `V1.0 · ${game.backend()} · ${game.hdr()}`;
  }
  for (const b of all('[data-quality]')) b.setAttribute('aria-checked', String(b.dataset.quality === settings.quality));
  for (const b of all('[data-traffic]')) b.setAttribute('aria-checked', String(Number(b.dataset.traffic) === settings.traffic));
  $<HTMLInputElement>('set-volume').value = String(settings.volume);
  $<HTMLInputElement>('set-music').value = String(settings.music);
  $('set-music').parentElement!.hidden = !MUSIC;
  audio.setVolume(settings.volume * (settings.beside ? BESIDE_ENGINE : 1));
  $<HTMLInputElement>('set-own-volume').value = String(settings.ownVolume);
  $<HTMLInputElement>('set-beside').checked = settings.beside;
  ownMusic.setVolume(settings.ownVolume);
  radio.setVolume(settings.ownVolume);
  if (settings.beside || !settings.sound) ownMusic.stop();
  if (settings.beside || !settings.sound || !settings.radio) radio.stop();
  for (const b of all('[data-radio]')) b.setAttribute('aria-checked', String(b.dataset.radio === settings.radio));
  showOwnCount();
  updateMenuAudio();
}

for (const b of all('[data-device]')) b.onclick = () => showKeymap(b.dataset.device!);
for (const b of all('[data-quality]')) b.onclick = () => {
  settings.quality = b.dataset.quality as Quality;
  governor.setMode(settings.quality);
  saveSettings();
  syncSettings();
};
for (const b of all('[data-traffic]')) b.onclick = () => {
  settings.traffic = Number(b.dataset.traffic);
  worker?.postMessage({ type: 'traffic', density: settings.traffic });
  saveSettings();
  syncSettings();
};
for (const b of all('[data-hdr]')) b.onclick = () => {
  settings.hdr = b.dataset.hdr === '1';
  saveSettings();
  syncSettings();
};
for (const b of all('[data-effects]')) b.onclick = () => {
  settings.effects = Number(b.dataset.effects);
  saveSettings();
  syncSettings();
};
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
$<HTMLInputElement>('set-music').oninput = (e) => {
  settings.music = Number((e.target as HTMLInputElement).value);
  saveSettings();
  updateMenuAudio();
};
$<HTMLInputElement>('set-volume').oninput = (e) => {
  settings.volume = Number((e.target as HTMLInputElement).value);
  saveSettings();
  syncSettings();
};
// ---------- Your own music (own-music.ts) ----------

let ownMusicLoaded: Promise<void> | null = null;
function ensureOwnMusicLoaded(): Promise<void> {
  if (!ownMusicLoaded) ownMusicLoaded = ownMusic.load().then(() => { showOwnCount(); refreshPlayer(); });
  return ownMusicLoaded;
}
function showOwnCount() {
  const n = ownMusic.tracks.length;
  const label = n ? `${n} SONG${n > 1 ? 'S' : ''}` : 'NO SONGS';
  const el = $('own-count');
  if (el.textContent !== label) el.textContent = label;
}
function showOwnError(message: string) {
  const el = $('own-error');
  if (el.textContent !== message) el.textContent = message;
}
/// Whether your own music should play on this drive.
function ownMusicOn(): boolean {
  return settings.sound && !settings.beside && ownMusic.tracks.length > 0;
}
$('own-add').onclick = () => $<HTMLInputElement>('own-files').click();
$<HTMLInputElement>('own-files').onchange = async (e) => {
  const input = e.target as HTMLInputElement;
  if (!input.files?.length) return;
  try {
    await ensureOwnMusicLoaded();
    const n = await ownMusic.add(input.files);
    if (!n) showOwnError('NO MUSIC FILES IN THAT PICK');
    else showOwnError('');
  } catch (err) {
    console.warn('could not keep your music:', err);
    showOwnError('COULD NOT KEEP THOSE FILES IN THIS BROWSER');
  }
  input.value = '';
  showOwnCount();
};
$('own-clear').onclick = async () => {
  await ensureOwnMusicLoaded();
  await ownMusic.clear();
  showOwnError('');
  showOwnCount();
};
$<HTMLInputElement>('set-own-volume').oninput = (e) => {
  settings.ownVolume = Number((e.target as HTMLInputElement).value);
  saveSettings();
  ownMusic.setVolume(settings.ownVolume);
  radio.setVolume(settings.ownVolume);
};
$<HTMLInputElement>('set-beside').onchange = (e) => {
  settings.beside = (e.target as HTMLInputElement).checked;
  saveSettings();
  syncSettings();
  if (settings.sound && !settings.beside) void ensureOwnMusicLoaded();
};
ownMusic.onSong = () => refreshPlayer();

// ---------- Live radio (live-radio.ts) ----------

/// Whether a live station should play on this drive.
function radioOn(): boolean {
  return settings.sound && !settings.beside && !!settings.radio;
}
function buildStationChips() {
  const row = $('radio-stations');
  row.innerHTML = '';
  for (const s of [{ id: '', name: 'OFF' }, ...playlists().map((p) => ({ id: p.id, name: `★ ${p.name.toUpperCase()}` })), ...STATIONS]) {
    const b = document.createElement('button');
    b.className = 'chip-btn';
    b.setAttribute('role', 'radio');
    b.dataset.radio = s.id;
    b.textContent = s.name;
    b.onclick = () => {
      settings.radio = s.id;
      saveSettings();
      syncSettings();
      // Changing station on a drive tunes straight in.
      if (racing && endlessSeed !== null && radioOn()) tuneIn(s.id);
      refreshPlayer();
    };
    row.appendChild(b);
  }
  for (const b of all('[data-radio]')) b.setAttribute('aria-checked', String(b.dataset.radio === settings.radio));
}
buildStationChips();
showAudiusLists();

/// Load the public playlists of the Audius name typed in Settings > Sound.
async function connectAudius() {
  const input = $<HTMLInputElement>('audius-name');
  const handle = handleFrom(input.value);
  const status = $('audius-status');
  if (!handle) {
    status.textContent = 'TYPE YOUR AUDIUS NAME, E.G. @NIGHTDRIVER';
    return;
  }
  status.textContent = 'LOADING YOUR PLAYLISTS…';
  try {
    const lists = await loadPlaylists(handle);
    settings.audius = handle;
    settings.lists = lists.slice(0, 50);
    setPlaylists(settings.lists);
    if (settings.radio.startsWith('pl:') && !station(settings.radio)) settings.radio = '';
    saveSettings();
    buildStationChips();
    showAudiusLists();
    refreshPlayer();
  } catch (e) {
    console.warn('could not load Audius playlists:', e);
    status.textContent = String(e).includes('no such') ? `NO AUDIUS ACCOUNT CALLED @${handle.toUpperCase()}` : 'COULD NOT REACH AUDIUS, TRY AGAIN';
  }
}
function showAudiusLists() {
  $<HTMLInputElement>('audius-name').value = settings.audius ? `@${settings.audius}` : '';
  const n = playlists().length;
  $('audius-status').textContent = !settings.audius ? 'NOT CONNECTED'
    : n ? `@${settings.audius.toUpperCase()} · ${n} PLAYLIST${n > 1 ? 'S' : ''} (★ BELOW AND IN THE PLAYER)`
    : `@${settings.audius.toUpperCase()} HAS NO PUBLIC PLAYLISTS YET`;
}
$('audius-load').onclick = () => void connectAudius();
$<HTMLInputElement>('audius-name').onkeydown = (e) => { if (e.key === 'Enter') void connectAudius(); e.stopPropagation(); };
$('audius-forget').onclick = () => {
  settings.audius = '';
  settings.lists = [];
  setPlaylists([]);
  if (settings.radio.startsWith('pl:')) { settings.radio = ''; radio.stop(); }
  saveSettings();
  buildStationChips();
  showAudiusLists();
  refreshPlayer();
};
radio.onSong = (t) => {
  const link = $<HTMLAnchorElement>('radio-now');
  if (!t) {
    link.textContent = 'COULD NOT REACH THE STATION';
    link.removeAttribute('href');
    if (racing) flash('LIVE RADIO COULD NOT CONNECT', 3000);
    refreshPlayer();
    return;
  }
  link.textContent = `NOW PLAYING: ${credit(t)} (OPEN ON AUDIUS)`;
  link.href = t.link;
  refreshPlayer();
};
// ---------- The music player on the drive screen (player.ts) ----------

function tuneIn(id: string) {
  ownMusic.stop();
  radio.attach(menuAudio.context);
  radio.stop();
  void radio.start(id);
}
/// Next song on whatever is playing (M).
function musicNext() {
  if (settings.radio && radio.playing) void radio.next();
  else if (!settings.radio && ownMusic.playing) void ownMusic.next();
  refreshPlayer();
}
/// Music on or off (N).
function musicToggle() {
  if (radioOn() || radio.playing) { ownMusic.stop(); radio.attach(menuAudio.context); radio.toggle(settings.radio); }
  else if (ownMusic.playing) ownMusic.stop();
  else if (settings.beside || !settings.sound) {
    flash(settings.beside ? 'PLAYING BESIDE ANOTHER APP' : 'PICK A STATION IN THE PLAYER (TOP RIGHT)', 2500);
    player.toggleList(false);
  } else {
    const seed = endlessSeed;
    void ensureOwnMusicLoaded().then(() => {
      if (!racing || endlessSeed !== seed || radioOn() || radio.playing) return;
      if (ownMusicOn() || ownMusic.playing) ownMusic.toggle(seed ?? 1);
      else {
        flash(settings.beside ? 'PLAYING BESIDE ANOTHER APP' : 'PICK A STATION IN THE PLAYER (TOP RIGHT)', 2500);
        player.toggleList(false);
      }
      refreshPlayer();
    });
  }
  refreshPlayer();
}
/// The player's picker: a live station, 'own' for your own songs.
function chooseMusic(id: string) {
  if (!id) return;
  settings.beside = false;
  if (id === 'own') {
    settings.radio = '';
    radio.stop();
    if (ownMusic.tracks.length && settings.sound && !ownMusic.playing) ownMusic.start(endlessSeed ?? 1);
  } else if (station(id)) {
    settings.radio = id;
    if (settings.sound) tuneIn(id);
  }
  saveSettings();
  syncSettings();
  refreshPlayer();
}
const player = new MusicPanel($('hud-player'), {
  toggle: musicToggle,
  next: musicNext,
  prev: () => {
    if (settings.radio) radio.prev();
    else ownMusic.prev(endlessSeed ?? 1);
    refreshPlayer();
  },
  pick: (at) => {
    if (settings.radio) { ownMusic.stop(); radio.attach(menuAudio.context); radio.pick(at); }
    else ownMusic.pick(at, endlessSeed ?? 1);
    refreshPlayer();
  },
  choose: chooseMusic,
});
/// What the player shows now.
function playerView(): PlayerView {
  const own = ownMusic.tracks.length > 0;
  const choice = settings.radio || (own && !settings.beside ? 'own' : '');
  const choices = [
    ...(choice ? [] : [{ id: '', name: 'PICK MUSIC…' }]),
    ...(own ? [{ id: 'own', name: 'YOUR SONGS' }] : []),
    ...playlists().map((p) => ({ id: p.id, name: `★ ${p.name}` })),
    ...STATIONS.map((s) => ({ id: s.id, name: `LIVE · ${s.name}` })),
  ];
  if (settings.radio) {
    const t = radio.now;
    const st = station(settings.radio)!;
    return {
      choice, choices,
      title: t && radio.stationId === st.id ? t.title : radio.playing ? 'TUNING IN…' : st.name,
      sub: t && radio.stationId === st.id ? `${t.artist} · AUDIUS` : st.playlist ? 'YOUR PLAYLIST ON AUDIUS' : 'TRENDING THIS WEEK ON AUDIUS',
      link: t && radio.stationId === st.id ? t.link : '',
      playing: radio.playing,
      queue: radio.queue(8).map((q) => ({ at: q.at, title: q.track.title, sub: q.track.artist })),
    };
  }
  if (choice === 'own') {
    const t = ownMusic.now;
    return {
      choice, choices,
      title: t ? t.name : 'YOUR SONGS',
      sub: `${ownMusic.tracks.length} SONG${ownMusic.tracks.length > 1 ? 'S' : ''} IN THIS BROWSER`,
      link: '',
      playing: ownMusic.playing,
      queue: ownMusic.queue(8).map((q) => ({ at: q.at, title: q.track.name, sub: 'YOUR SONG' })),
    };
  }
  return { choice, choices, title: 'NO MUSIC', sub: settings.beside ? 'PLAYING BESIDE ANOTHER APP' : 'PICK A LIVE STATION ABOVE', link: '', playing: false, queue: [] };
}
function refreshPlayer() {
  if (endlessSeed === null || MUSIC) return;
  player.render(playerView());
}
// The play state can change on its own (a song ends, a station fails), so check once a second.
window.setInterval(refreshPlayer, 1000);

// Browsers only allow sound after a click or key press, so turning it on is a good moment to start it.
$('set-sound').addEventListener('change', () => {
  if (settings.sound) void audio.start();
});
for (const [id, key] of [['set-mph', 'mph'], ['set-fps', 'fps'], ['set-touch', 'touch'], ['set-sound', 'sound']] as const) {
  $<HTMLInputElement>(id).onchange = (e) => {
    settings[key] = (e.target as HTMLInputElement).checked;
    saveSettings();
    syncSettings();
    if (key === 'sound' && settings.sound && !settings.beside) void ensureOwnMusicLoaded();
  };
}
for (const b of all('[data-tsteer]')) b.onclick = async () => {
  const m = b.dataset.tsteer as TouchSteer;
  // Tilt needs the browser's permission, which can only be asked from a tap like this one.
  if (m === 'tilt' && !(await touch.askTilt())) {
    b.textContent = 'TILT (NOT ALLOWED)';
    return;
  }
  settings.touchSteer = m;
  touch.setMode(m);
  saveSettings();
  syncSettings();
};
$('controls-back').onclick = () => show(controlsReturn);

// Gamepad curves, camera effects and the wheel.
for (const [id, set] of [
  ['set-dead', (v: number) => { settings.curves.deadzone = v; }],
  ['set-lin', (v: number) => { settings.curves.linearity = v; }],
  ['set-tgam', (v: number) => { settings.curves.throttleGamma = v; }],
  ['set-bgam', (v: number) => { settings.curves.brakeGamma = v; }],
  ['set-fb', (v: number) => { settings.curves.feedback = v; }],
  ['set-shake', (v: number) => { settings.shake = v; }],
  ['set-fovkick', (v: number) => { settings.fovKick = v; }],
  ['set-range', (v: number) => { if (settings.wheel) settings.wheel.rangeDeg = v; }],
  ['set-lock', (v: number) => { if (settings.wheel) settings.wheel.carLockDeg = v; }],
] as const) {
  $<HTMLInputElement>(id).oninput = (e) => {
    set(Number((e.target as HTMLInputElement).value));
    saveSettings();
    syncSettings();
  };
}
$<HTMLInputElement>('set-ffb-invert').onchange = (e) => {
  settings.ffbInvert = (e.target as HTMLInputElement).checked;
  saveSettings();
};

let calibration: Calibration | null = null;
let calError = '';
function showCalibration() {
  $('wheel-cal').hidden = !calibration;
  if (!calibration) return;
  $('wheel-prompt').textContent = calError || `${calibration.step + 1}/5 · ${calibration.prompt}`;
  $('wheel-skip').hidden = calibration.step !== 4;
}
/// While calibrating, watch for a wheel being plugged in or woken (browsers only show a pad after a button press).
function pollCalibration() {
  if (calibration && calibration.id === '') {
    const p = (navigator.getGamepads?.() ?? []).find((q) => q && q.connected && looksLikeWheel(q.id))
      ?? (navigator.getGamepads?.() ?? []).find((q) => q && q.connected);
    if (p) { calibration = new Calibration(p.id); calError = ''; showCalibration(); }
  }
}
function calibrationStep(skip: boolean) {
  const c = calibration;
  if (!c || !c.id) return;
  const p = (navigator.getGamepads?.() ?? []).find((q) => q && q.id === c.id);
  if (!p) { calError = 'THE WHEEL WENT AWAY: PLUG IT IN AND TRY AGAIN'; showCalibration(); return; }
  calError = c.next(p.axes, skip) ?? '';
  if (c.done) {
    const w = c.result(settings.wheel?.rangeDeg ?? 900, settings.wheel?.carLockDeg ?? 540);
    calibration = null;
    if (w) { settings.wheel = w; saveSettings(); }
    syncSettings();
  }
  showCalibration();
}
$('wheel-setup').onclick = () => {
  calibration = new Calibration('');
  calError = 'PRESS ANY BUTTON ON THE WHEEL SO THE BROWSER SEES IT';
  pollCalibration();
  showCalibration();
};
$('wheel-next').onclick = () => calibrationStep(false);
$('wheel-skip').onclick = () => calibrationStep(true);
$('wheel-cancel').onclick = () => { calibration = null; showCalibration(); };
$('wheel-clear').onclick = () => { settings.wheel = null; saveSettings(); syncSettings(); };
$('wheel-ffb').onclick = async () => {
  if (ffb.connected) { await ffb.disconnect(); syncSettings(); return; }
  const err = await ffb.connect();
  $('wheel-note').textContent = err ?? 'Force feedback is on. If the wheel pulls the wrong way, reverse the force.';
  syncSettings();
};
// ---------- Buttons ----------

for (const b of all('[data-go]')) {
  b.addEventListener('click', () => {
    const to = b.dataset.go!;
    if (to === 'controls') controlsReturn = screen === 'pause' ? 'pause' : 'title';
    show(to);
  });
}
for (const b of all('[data-action]')) {
  b.addEventListener('click', () => {
    switch (b.dataset.action) {
      case 'resume': togglePause(); break;
      case 'restart': curtain(() => startEndless()); break;
      case 'quit': curtain(() => quit()); break;
      case 'photo': enterPhoto(); break;
      case 'film': togglePause(); toggleCinema(); break;
      case 'map': pausePanel('explorer'); break;
      case 'album': pausePanel('album'); break;
      case 'unstick': resetCar(); togglePause(); break;
      case 'copy-world': copyWorld(b); break;
      case 'run-card': shareRunCard(b); break;
      case 'next-night': saveValue('apex.setup.change', ''); curtain(() => startEndless()); break;
      case 'garage': openGarage(); break;
      case 'keep-driving': keepDriving(); break;
    }
  });
}
$('drive').onclick = () => startEndless();

/// Copy a link to this world, so a friend can drive the same land and roads.
/// The run card (run-card.ts): tonight summed up in one picture, shared where the browser can, else saved.
function shareRunCard(button: HTMLElement) {
  if (endlessSeed === null) return;
  const seed = endlessSeed;
  const map = document.createElement('canvas');
  map.width = 560;
  map.height = 300;
  drawMap(map);
  const canvas = drawRunCard({
    night: nightsDone,
    km: dawnNumbers.km,
    kmh: dawnNumbers.kmh,
    nearMisses: nightNear,
    bestStreak: nightBestStreak,
    regions: endlessTrail.map((b) => Game.biome_name(b).toUpperCase()),
    moments: [...new Set(tonightMoments)].map((k) => MOMENT_NAMES[k]),
    code: worldCode(seed),
    link: worldLink(location.origin, location.pathname, seed),
    date: new Date().toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }).toUpperCase(),
  }, map);
  canvas.toBlob((blob) => {
    if (!blob) return;
    const file = new File([blob], `night-run-${worldCode(seed)}.png`, { type: 'image/png' });
    const nav = navigator as Navigator & { canShare?: (d: ShareData) => boolean };
    if (nav.canShare?.({ files: [file] })) {
      void navigator.share({ files: [file], title: 'Night Run' }).catch(() => {});
      return;
    }
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = file.name;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 5000);
    const was = button.textContent;
    button.textContent = 'CARD SAVED';
    window.setTimeout(() => (button.textContent = was), 1600);
  }, 'image/png');
}

function copyWorld(button: HTMLElement) {
  if (endlessSeed === null) return;
  const link = worldLink(location.origin, location.pathname, endlessSeed);
  const done = (ok: boolean) => {
    const was = button.textContent;
    button.textContent = ok ? 'LINK COPIED' : worldCode(endlessSeed ?? 0);
    window.setTimeout(() => (button.textContent = was), 1600);
  };
  navigator.clipboard?.writeText(link).then(() => done(true), () => done(false)) ?? done(false);
}

function wireTablist(root: Element | null, onPick: (tab: HTMLElement) => void) {
  if (!root) return;
  root.addEventListener('keydown', (e) => {
    const ke = e as KeyboardEvent;
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(ke.key)) return;
    const tabs = all<HTMLElement>('[role="tab"]', root);
    const i = tabs.indexOf(document.activeElement as HTMLElement);
    if (i < 0 || !tabs.length) return;
    ke.preventDefault();
    const next = ke.key === 'Home' ? 0 : ke.key === 'End' ? tabs.length - 1
      : (i + (ke.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
    onPick(tabs[next]);
    tabs[next].focus();
  });
}

function showSettingsTab(tab: string) {
  for (const b of all<HTMLElement>('[role="tab"][data-stab]')) {
    const on = b.dataset.stab === tab;
    b.setAttribute('aria-selected', String(on));
    b.tabIndex = on ? 0 : -1;
  }
  for (const p of all('[data-spanel]')) p.hidden = p.dataset.spanel !== tab;
}
for (const b of all<HTMLElement>('[role="tab"][data-stab]')) b.onclick = () => showSettingsTab(b.dataset.stab!);
wireTablist($('s-tablist'), (tab) => showSettingsTab(tab.dataset.stab!));
$('pause-btn').onclick = togglePause;

// ---------- Frame loop ----------

function sizeCanvas(): [number, number] {
  return viewSize;
}

let lastFrame = performance.now();
let fpsCount = 0;
let fpsSince = lastFrame;
let controlsSent = 0;

/// Whether the HUD update has thrown (logged once, so a fault can't flood the console every frame).
let hudFault = false;

function loop(now: number) {
  requestAnimationFrame(loop);
  const gap = (now - lastFrame) / 1000;
  const dt = Math.min(gap, 0.1);
  lastFrame = now;

  if (worker) {
    if (isDriving()) worker.postMessage(readControls(dt));
    else if (!racing && now - controlsSent > 200) {
      worker.postMessage(idleControls);
      controlsSent = now;
    }
  }
  pollPadMenus();
  feedback(now);
  if (calibration) pollCalibration();

  if (!game || contextLost || renderFault) return;
  titleCamera(now);
  if (state) {
    game.set_state(state);
    if (screen === 'hud') {
      // A fault in the HUD must never stop the picture: the frame still draws, and the fault is logged once.
      try { updateHud(state, now); } catch (e) { if (!hudFault) { hudFault = true; console.error('HUD update failed', e); } }
    }
    const driving = racing && !finished;
    const mps = Math.abs(state[S.speed]) / 3.6;
    // Water over the intake starves the engine while it stays under (crates/sim vehicle.rs).
    const drowned = state.length > S.drowned && state[S.drowned] > 0.5;
    if (drowned && !wasDrowned && driving) flash('ENGINE DROWNED · WATER IN THE INTAKE', 3500);
    wasDrowned = drowned;
    // Tyres and the grip limit, heard and seen (drive-feel.ts). Older states without the per-wheel slide skip it.
    const feel = state.length >= 64;
    const grip = state.subarray(S.grip, S.grip + 4), slide = state.subarray(S.slide, S.slide + 4), surf = state.subarray(S.surface, S.surface + 4);
    const live = driving && !paused;
    const wantAudio = live && settings.sound;
    if (wantAudio) {
      audioOn = true;
      audio.update(state[S.rpm], state[S.throttle], true, mps, feel ? roadVoice(tyreVoice(grip, slide, surf, mps), roadKind, mps) : undefined);
      audio.traffic(lastTraffic, state[0], state[1], carHeading(state));
      if (now - spaceAt > 150) {
        spaceAt = now;
        audio.setSpace(game.endless_tunnel(state[S.road]), endlessBiome === CITY_BIOME ? 1 : 0);
      }
    } else if (audioOn) {
      audioOn = false;
      audio.update(0, 0, false);
      audio.traffic([], 0, 0, 0);
    }
    const gear = state[S.gear];
    if (wantAudio) audio.shift(shiftOf(lastGear, gear));
    lastGear = gear;
    const showFx = live && screen === 'hud' && settings.effects >= 1;
    speedLines.update(mps, Math.min(dt, 0.1), showFx, showFx && feel ? limitCue(grip, slide, surf, mps) : 0);
    moments.update(Math.min(dt, 0.1), live && screen === 'hud');
  }
  const [w, h] = sizeCanvas();
  const frozen = paused;
  if (screen === 'hud' && racing && !paused) governor.frame(gap);
  applyQuality(h);
  let res: ReturnType<Game['frame']>;
  try {
    if (endlessSeed !== null) worldPump(game);
    res = game.frame(w, h, frozen ? 0 : dt);
  } catch (e) {
    renderFault = true;
    console.error('renderer frame failed:', e);
    if (racing && !paused) togglePause();
    notify('bad', 'GRAPHICS STOPPED', 'The renderer hit an error. Reload the page to continue.', { key: 'webgl', ms: 0 });
    fail(e instanceof Error ? e.message : String(e));
    return;
  }

  // A photo is read back in the same task the frame was drawn in (WebGPU and WebGL clear the picture after it).
  // Only a frame that really drew (res[0] > 0) holds a picture; otherwise try again on the next one.
  if (photoShot && res[0] > 0) {
    photoShot = false;
    showCard(($('view') as HTMLCanvasElement).toDataURL('image/png'));
  }

  fpsCount++;
  if (now - fpsSince > 500) {
    if (settings.fps) $('fps').textContent = `${Math.round((fpsCount * 1000) / (now - fpsSince))} FPS · ${res[0]}x${res[1]}`;
    fpsCount = 0;
    fpsSince = now;
  }
}

const speedLines = new SpeedLines($('speed-fx') as HTMLCanvasElement);
const moments = new Moments($('sky-fx') as HTMLCanvasElement);

// ---------- Photo mode ----------

/// The free photo camera round the car: angle round it and above it (radians), distance (m).
const photoCam = { yaw: 0, pitch: 0.25, dist: 9 };
/// Take a photo on the next frame drawn.
let photoShot = false;
/// The last share card's blob link (freed when the next photo replaces it).
let photoUrl = '';

function photoTurn(dyaw: number, dpitch: number, zoom: number) {
  photoCam.yaw += dyaw;
  photoCam.pitch = Math.min(1.4, Math.max(-0.04, photoCam.pitch + dpitch));
  photoCam.dist = Math.min(40, Math.max(3, photoCam.dist * zoom));
  game?.set_camera_rig(4, 0, photoCam.yaw, photoCam.pitch, photoCam.dist);
}

/// From the pause menu: hide the HUD and hand the camera to the player, behind and to the left of the car.
function enterPhoto() {
  if (!paused || !game) return;
  const heading = state ? Math.atan2(2 * (state[6] * state[5] + state[3] * state[4]), 1 - 2 * (state[4] ** 2 + state[5] ** 2)) : 0;
  Object.assign(photoCam, { yaw: heading + Math.PI + 0.55, pitch: 0.22, dist: 8.5 });
  if (cinema.on) toggleCinema(false);
  $('photo-card').hidden = true;
  popDialog($('pause'), false);
  show('photo');
  photoTurn(0, 0, 1);
}

function leavePhoto() {
  $('photo-card').hidden = true;
  aimRig();
  show('pause');
}

/// The share card: the shot with a band below it naming the run, where it was and how far and fast.
function showCard(shot: string) {
  const img = new Image();
  img.onload = () => {
    const band = Math.round(img.height * 0.16);
    const c = document.createElement('canvas');
    c.width = img.width;
    c.height = img.height + band;
    const g = c.getContext('2d')!;
    g.imageSmoothingEnabled = false;
    g.drawImage(img, 0, 0);
    g.fillStyle = '#07070d';
    g.fillRect(0, img.height, c.width, band);
    g.fillStyle = '#ff4d6d';
    g.fillRect(0, img.height, c.width, Math.max(2, Math.round(band * 0.04)));
    const s = state;
    const km = s ? (Math.max(0, s[S.road]) / 1000).toFixed(1) : '0.0';
    const top = s ? Math.round(settings.mph ? s[S.top] * 0.621371 : s[S.top]) : 0;
    const region = game ? Game.biome_name(Math.max(0, game.endless_biome())).toUpperCase() : '';
    const pad = Math.round(band * 0.3);
    const font = (px: number) => `${Math.round(px)}px "Press Start 2P", ui-monospace, monospace`;
    g.textBaseline = 'middle';
    g.fillStyle = '#ffffff';
    g.font = font(band * 0.24);
    g.fillText('NIGHT RUN', pad, img.height + band * 0.38);
    g.fillStyle = '#9aa3b8';
    g.font = font(band * 0.13);
    g.fillText(`${region} · ${km} KM · TOP ${top} ${settings.mph ? 'MPH' : 'KM/H'}`, pad, img.height + band * 0.72);
    g.textAlign = 'right';
    g.fillText(new Date().toLocaleDateString(), c.width - pad, img.height + band * 0.38);
    g.fillStyle = '#ff4d6d';
    g.fillText('APEX GARAGE', c.width - pad, img.height + band * 0.72);
    const share = $('photo-share');
    c.toBlob((blob) => {
      if (!blob) return;
      // A blob link, not a data: URL: browsers refuse to download long data: URLs (big screens make big PNGs).
      if (photoUrl) URL.revokeObjectURL(photoUrl);
      photoUrl = URL.createObjectURL(blob);
      ($('photo-img') as HTMLImageElement).src = photoUrl;
      ($('photo-save') as HTMLAnchorElement).href = photoUrl;
      const file = new File([blob], 'night-run.png', { type: 'image/png' });
      const nav = navigator as Navigator & { canShare?: (d: ShareData) => boolean };
      share.hidden = !(nav.canShare && nav.canShare({ files: [file] }));
      share.onclick = () => void navigator.share({ files: [file], title: 'Night Run' }).catch(() => {});
      $('photo-card').hidden = false;
    }, 'image/png');
  };
  img.src = shot;
}

$('photo-take').onclick = () => { photoShot = true; };
$('photo-back').onclick = () => leavePhoto();
$('photo-close').onclick = () => { $('photo-card').hidden = true; };
// Drag to turn round the car, wheel or pinch to zoom (photo.ts).
photoGestures($('photo'), () => screen === 'photo' && $('photo-card').hidden, photoTurn);

/// The camera back on the car (after the roadside stops swing it round).
function aimRig() {
  game?.set_camera_rig(0, 0, 0, 0, 0);
}

// ---------- Go ----------

if (new URLSearchParams(location.search).has('test')) {
  (window as unknown as { apexTest: object }).apexTest = {
    world: () => ({ ...worldStats }),
    travel: (x: number, y: number) => travelTo({ x, y, name: 'TEST', kind: 'CITY' } as Place),
    land: () => ({ road: state ? state[S.road] : 0, odo: journey.odo, shown: endlessBiome, now: game?.endless_biome() ?? -1, landAt: journey.landAt }),
    vehicle: () => vehicle,
    feel: () => {
      if (!state) return null;
      const [g, sl, su, v] = [state.subarray(S.grip, S.grip + 4), state.subarray(S.slide, S.slide + 4), state.subarray(S.surface, S.surface + 4), Math.abs(state[S.speed]) / 3.6];
      return { voice: tyreVoice(g, sl, su, v), limit: limitCue(g, sl, su, v), grip: [...g], slide: [...sl], surface: [...su] };
    },
    state: () => state && [state[S.speed], state[S.throttle], state[S.brake], state[S.gear], state[S.simTime]],
    pose: () => state && [state[0], state[1], state[3], state[4], state[5], state[6]],
    aim: (ahead: number) => (state && game ? [...game.endless_aim(state[0], state[1], ahead)] : []),
    cine: () => game?.cinematic_shot() ?? '',
    title: (biome: number, news: string) => regionTitle(biome, news),
    hour: (h: number) => { journey.hour = h; },
    fork: () => ({ next: nextFork, taken, decided: forkDecided, points: route.length }),
    music: () => ownMusic.status(),
    radio: () => radio.status(),
    player: () => playerView(),
    takeFork: (right: boolean) => (nextFork && state ? takeFork(nextFork, right, [state[0], state[1]]) : null),
    style: (json: string) => game?.set_style(json),
    wonders: () => ({ near: wondersNear, found }),
    map: (on: boolean) => showExplorer(on),
  };
}

showKeymap('keyboard');
syncSettings();
void boot();
