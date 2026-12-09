// The page: screens, input, the HUD, and the frame loop. The physics runs in sim-worker.ts; the renderer is
// the apex-web wasm module. Everything here is plain DOM, so menus cost nothing while driving.
import { inject } from '@vercel/analytics';
import init, { Game } from './pkg/apex_web.js';
import { EngineAudio, type SoundProfile } from './audio';
import { Ghost, LapRecorder, readGhost, type GhostFile } from './ghost';
import { LiveLine } from './racing-line';
import {
  type Curves, type WheelMap, type Feel, DEFAULT_CURVES, Calibration, LogitechFfb, curve, stick, axisAmount, wheelSteer,
  looksLikeWheel, rumble, playRumble, wheelForce, hidAvailable,
} from './input';
import { Garage, type Fitted } from './garage';
import { aiPrompt, extractPart } from './byo.ts';
import { PATTERNS, SWATCHES, DEFAULT_PAINT, cleanPaint, hexToRgb, liveryJson, swatchCss, type Paint } from './livery';
import { LapTraces, chartSvg, deltaTrace, type Trace } from './telemetry';
import { Collection, type SavedBuild } from './collection';
import {
  TIERS, cleanProgress, starsFor, record as recordStars, totalStars, tierOpen, tierStars, starsBefore, classAllowed, tierOf,
  eventSetup, starText, MAX_STARS, type CareerEvent,
} from './career.ts';
import { today, untilTomorrow, cleanBests, recordBest, encodeInputs, decodeInputs, eventId, eventKey, RunRecorder, type Challenge as DailyChallenge, type Board as DailyBoard, type Ticket, type WeekBoard } from './daily.ts';
import { thisWeek, untilNextWeek, friendCode, readCode, showCode, cleanFriends, addFriend, inviteLink, readInvite, runGhostPose } from './friends.ts';
import { TestBench, fmtBench, type BenchResult } from './testbench.ts';
import {
  type Distance, type DragRun, type Path, type Slip, DRAG_STRIP, LENGTH, FOOT, timeAt, slipOf, runAt, runSlip, verdictOf, treeAt, greenAt,
  aiReaction, trimPath, readRun, encodeRun, decodeRun, pathOf, fmtS,
} from './drag.ts';
import { figuresOf, realFor, verdict, goalLine, shortName, type RealFigure } from './proof.ts';
import { ReplayRecorder, sample, carsAt, tvSpots, mediaName, clipFormat, CAMERAS } from './replay.ts';
import { CLASSES, classColor } from './classes.ts';
import { encodeShare, decodeShare as decodeBuildCode, type SharedBuild } from './share.ts';
import * as account from './account.ts';
import { listHub, getHubBuild, publishBuild, rateBuild, reportBuild, removeBuild, stars, type HubItem, type HubQuery } from './hub.ts';
import { TrackEditor } from './editor';
import { CinemaUi, titleFor } from './cinema.ts';
import { Governor, pixelStep, effectsFor, type Quality } from './quality.ts';
import { MenuAudio } from './menu-audio.ts';
import { DriveMusic } from './drive-music.ts';
import { TapeDeck } from './tape.ts';
import { skyFor, advanceClock, weatherFade, stepWetness, type Sky } from './journey.ts';
import {
  OnlineRoom, newRoomCode, serverUrl, publicRooms, findMatch, myRating, sharedGhost, playerId,
  type Standing, type Board, type MyRating,
  type RoomState,
} from './online';
import { SpeedLines } from './speed-fx.ts';
import { tyreVoice, limitCue, shiftOf } from './drive-feel.ts';
import { TouchControls, buzz, type TouchSteer } from './touch.ts';
import { type TrackFile, loadSaved, storeSaved, newTrack, shapeKey, shareLink, decodeShare } from './tracks';
import {
  type RaceSetup, type Assists, type Standings, type Format, type Grid, DEFAULT_SETUP, FORMATS, R, PHASE, LearnedCache,
  modeAssists, sameAssists, difficultyName, plannedLaps, hasField, raceConfig, othersFrom, tyreClass, ordinal,
} from './race-ui';
import { notify, diagnose, watchNetwork, backAt } from './notice.ts';
import { Roadside, parsePlaces, albumKeys, stampLabel, Kind, TANK_L, LOW_L, LIMP_THROTTLE } from './roadside.ts';
import { Nudge, localEpoch } from './netcode.ts';
import { loadObject, loadArray, loadNumber, loadString, saveValue } from './storage.ts';

// Initialize Vercel Web Analytics
inject();
watchNetwork();

// ---------- Small helpers ----------

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const all = <T extends Element = HTMLElement>(sel: string, root: ParentNode = document) =>
  Array.from(root.querySelectorAll(sel)) as T[];
const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));
const SVG = 'http://www.w3.org/2000/svg';
const EMPTY = new Float32Array(0);
const CACHE_CAP = 24;

function lruGet<V>(map: Map<string, V>, k: string): V | undefined {
  const v = map.get(k);
  if (v !== undefined) {
    map.delete(k);
    map.set(k, v);
  }
  return v;
}

function lruSet<V>(map: Map<string, V>, k: string, v: V) {
  if (map.has(k)) map.delete(k);
  map.set(k, v);
  while (map.size > CACHE_CAP) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

function fmtTime(s: number): string {
  if (!(s >= 0)) return '-';
  const m = Math.floor(s / 60);
  const rest = s - m * 60;
  return `${m}:${rest.toFixed(2).padStart(5, '0')}`;
}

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
  ghost: boolean;
  line: boolean;
  /// Offer the ghosts of counted online laps to the track's board.
  shareGhosts: boolean;
  curves: Curves;
  wheel: WheelMap | null;
  ffbInvert: boolean;
  shake: number;
  fovKick: number;
  /// Particles: 0 off, 1 low, 2 high.
  effects: number;
  /// Frame-rate governor: AUTO adapts to the device, HIGH and LOW are fixed.
  quality: Quality;
  /// Menu music volume, 0 to 1 (menu sounds follow `sound`).
  music: number;
  /// Endless mode's traffic, as a share of the usual (0 none).
  traffic: number;
}

/// HUD text as last written, so a frame only touches the page where something changed: rewriting the same text
/// every frame still makes the browser restyle the HUD, which shows on slow laptops.
const hudText = new Map<string, string>();
function txt(id: string, value: string) {
  if (hudText.get(id) === value) return;
  hudText.set(id, value);
  $(id).textContent = value;
}
let rpmLit = -1;

const isTouch = matchMedia('(pointer: coarse)').matches;
const settings: Settings = loadObject('apex.settings', { mph: false, fps: false, touch: isTouch, touchSteer: 'slide' as TouchSteer, steer: 1, view: 0, mode: 'fun', sound: true, volume: 0.8, ghost: true, line: true, shareGhosts: true,
  curves: DEFAULT_CURVES, wheel: null, ffbInvert: false, shake: 0.6, fovKick: 0.6, effects: 2, quality: 'auto' as Quality, music: 0.4, traffic: 1 });
if (typeof settings.traffic !== 'number') settings.traffic = 1;
if (!['auto', 'high', 'low'].includes(settings.quality)) settings.quality = 'auto';
if (!['slide', 'tilt', 'buttons'].includes(settings.touchSteer)) settings.touchSteer = 'slide';
settings.curves = { ...DEFAULT_CURVES, ...settings.curves };
if (typeof settings.music !== 'number') settings.music = 0.4;
const saveSettings = () => saveValue('apex.settings', settings);

// ---------- Menu sound ----------

const menuAudio = new MenuAudio();
/// Endless mode's adaptive music (shares the menu sound's audio context).
const driveMusic = new DriveMusic();
/// The endless road's tape deck (top right): CC0 songs and the generated score, play/pause, next, stop.
const tapeDeck = new TapeDeck(driveMusic, $('hud-tape'), (t) => saveValue('apex.tape', t));
/// Endless mode's cinematic camera (F or the FILM button), letterbox and region titles.
const cinema = new CinemaUi($('cine'));
let titleTimer = 0;
tapeDeck.tape.load(loadObject('apex.tape', {}));
/// Screens where the menu music plays: everywhere but on track.
const QUIET = new Set(['loading', 'hud', 'pause', 'replay', 'photo']);
function updateMenuAudio() {
  menuAudio.setSfx(settings.sound);
  menuAudio.setMusicVolume(settings.music);
  menuAudio.setMusic(settings.sound && !QUIET.has(screen));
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

// ---------- First run ----------

/// A new player's first visit skips the menus: straight into free roam with the stock car in Fun mode, a launch
/// challenge against the real car's 0-100 on screen. The welcome comes after, the first time they pause.
let firstDrive = false;
const firstVisit = () => !loadString('apex.onboarded', '') && !new URLSearchParams(location.search).has('test');

function startFirstDrive() {
  if (!firstVisit() || screen !== 'title' || racing) return;
  saveValue('apex.onboarded', '1');
  firstDrive = true;
  // Fun mode for this session only: the saved choice stays as it is.
  mode = 'fun';
  pickEndless(false);
  startRace(true);
  const car = garage.fittedCar();
  $('fd-goal-line').textContent = goalLine(car ? figuresOf(car.text) : [], shortName(car?.name ?? 'MX-5').toUpperCase());
  const keys = settings.touch
    ? [['RIGHT THUMB', 'GAS AND BRAKE'], ['LEFT THUMB', 'STEER'], ['II', 'MENU']]
    : [['W / ↑', 'GAS'], ['S / ↓', 'BRAKE'], ['A D', 'STEER'], ['ESC', 'MENU']];
  $('fd-keys').replaceChildren(...keys.map(([k, what]) => { const sp = el('span', '', ` ${what}`); sp.prepend(el('b', '', k)); return sp; }));
  $('fd-goal').hidden = false;
  $('fd-keys').hidden = false;
  // The goal says what the free roam flash would.
  $('hud-message').hidden = true;
  messageUntil = 0;
}

function hideFirstDriveHints() {
  $('fd-goal').hidden = true;
  $('fd-keys').hidden = true;
}

/// The welcome, shown over the pause the first time a first drive is paused.
function showWelcome() {
  if (settings.touch) $('w-drive').textContent = 'The pedals and steering are on screen: right thumb for throttle and brake, left for steering. A gamepad works too.';
  const box = $('welcome');
  box.hidden = false;
  const close = () => {
    box.hidden = true;
    window.removeEventListener('keydown', onKey, true);
  };
  const keepDriving = () => { close(); if (paused) togglePause(); };
  const onKey = (e: KeyboardEvent) => {
    if (e.code === 'Escape') { e.stopPropagation(); e.preventDefault(); keepDriving(); }
    // Keep Tab inside the dialog.
    if (e.code === 'Tab') {
      const items = Array.from(box.querySelectorAll<HTMLButtonElement>('button'));
      const i = items.indexOf(document.activeElement as HTMLButtonElement);
      e.preventDefault();
      items[(i + (e.shiftKey ? items.length - 1 : 1)) % items.length].focus();
    }
  };
  window.addEventListener('keydown', onKey, true);
  $('w-later').onclick = keepDriving;
  $('w-garage').onclick = () => { close(); quit(); garage.mode = mode; garage.open(); showGarageTab('', false); show('garage'); };
  $('w-go').onclick = () => { close(); quit(); pickEndless(false); startRace(); };
  $('w-go').focus();
}

// ---------- Quality ----------

const governor = new Governor(settings.quality, loadNumber('apex.qlevel', 0));
let floorFor = { level: -1, h: 0 };
/// Push the governor's level to the renderer: the pixel floor for this canvas height, and the particle cap.
function applyQuality(h: number) {
  if (!game || (floorFor.level === governor.level && floorFor.h === h)) return;
  floorFor = { level: governor.level, h };
  game.set_pixel_step(pixelStep(governor.level));
  game.set_effects(effectsFor(governor.level, settings.effects));
  if (settings.quality === 'auto') saveValue('apex.qlevel', governor.level);
}

// ---------- State layout from the worker (see crates/web-sim/src/session.rs) ----------

const S = {
  speed: 27, rpm: 28, gear: 29, lap: 30, lapTime: 31, best: 32, last: 33, simTime: 34, l100: 35, fuel: 36,
  top: 37, valid: 38, grip: 39, throttle: 43, brake: 44, abs: 45, tc: 46, redline: 47, road: 48, furthest: 49,
  pull: 50, texture: 51, latG: 52, longG: 53, bump: 54, slide: 56, surface: 60,
} as const;
/// The gear last frame, to hear each change (see drive-feel.ts's shiftOf).
let lastGear = 0;
/// Laps in a race: 3 for a time trial, or what the online room's host chose.
let LAPS = 3;

// ---------- Elements ----------

const canvas = $<HTMLCanvasElement>('view');
const screens = ['loading', 'title', 'setup', 'hud', 'pause', 'results', 'controls', 'garage', 'tracks', 'online', 'play', 'hub', 'replay', 'photo', 'career', 'weekly', 'drag'];
let screen = 'loading';
let controlsReturn = 'title';
/// Where Escape goes from each menu screen: one step back up the menu tree.
const ESCAPE_TO: Record<string, string> = { play: 'title', setup: 'play', career: 'play', weekly: 'play', drag: 'play', tracks: 'setup', garage: 'title', results: 'title', controls: 'title', hub: 'online' };

/// The Play screen: what QUICK RACE will start, and whether online is on (shown on the title's ONLINE hint).
function fillPlay() {
  const track = endlessPicked ? trackCard.name : ($('setup-track').textContent ?? '');
  const parts = [FORMATS[raceSetup.format]?.name ?? 'TIME TRIAL', track, `${mode.toUpperCase()} MODE`];
  $('play-last').textContent = parts.filter(Boolean).join(' · ').toUpperCase();
  void loadWeekly().then((c) => {
    if (c) $('play-weekly-what').textContent = `${c.car_name} at ${c.track_name}, one lap. Beat your friends' ghosts and climb the week's board.`;
  });
}

function show(name: string) {
  const prev = screen;
  if (prev === 'tracks' && name !== 'tracks') leaveTracks();
  if (prev === 'pause' && name !== 'pause') popDialog($('pause'), false);
  if (prev === 'garage' && name !== 'garage') popDialog($('g-sheet'), false);
  // Back at the title after changing things: keep a signed-in player's other devices in step.
  if (name === 'title' && prev !== 'title' && prev !== 'loading') scheduleSync();
  const opening = name === 'tracks' && prev !== 'tracks';
  if (name === 'garage') showPreview();
  else if (prev === 'garage') game?.clear_showroom();
  screen = name;
  updateMenuAudio();
  for (const id of screens) $(id).hidden = id !== name && !(name === 'pause' && id === 'hud');
  // After unhiding, so the editor and showroom can measure their layout once.
  if (name === 'garage') updatePreviewRect();
  if (opening) openTracks();
  if (name === 'online' && !room) openOnline();
  if (name === 'play') fillPlay();
  if (name !== 'hud' && name !== 'pause' && name !== 'photo') closeDrawers(false);
  // Focus the screen's main action (QUICK RACE, START, DRIVE...), else its first button.
  const first = $(name).querySelector<HTMLElement>('.primary:not([disabled]):not([hidden])') ?? $(name).querySelector<HTMLElement>('button:not([disabled])');
  if (name === 'pause') pushDialog($('pause'), first);
  else if (name !== 'hud' && first && !isTouch) first.focus({ preventScroll: true });
}

// ---------- Engine start-up ----------

let game: Game | null = null;
let worker: Worker | null = null;
let state: Float32Array | null = null;
let centreline: number[] = [];
let racing = false;
let paused = false;
let finished = false;
let contextLost = false;
let renderFault = false;
let audioOn = false;
const audio = new EngineAudio();
const ghost = new Ghost();
/// Identifies the car build, so each build keeps its own ghost. The garage changes it.
let buildId = 'stock';
/// The fitted car's vehicle file; empty until the garage has built it (the worker then uses the standard car).
let vehicle = '';
/// The fitted car uses the player's own (imported) parts: online it races unrated and off the leaderboards.
let customCar = false;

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
  if (!worker) return Promise.reject(new Error('The physics worker is not running.'));
  return new Promise((ok, fail) => {
    const id = ++garageSeq;
    garageWaiting.set(id, { ok, fail });
    worker!.postMessage({ type: 'garage', id, op, a, b });
  });
}
const garage = new Garage(garageCall, (f: Fitted) => {
  const changed = f.vehicle !== vehicle;
  if (changed) traces.clear();
  vehicle = f.vehicle;
  buildId = f.buildId;
  customCar = f.custom;
  $('car-name').textContent = f.name;
  $('car-line').textContent = f.summary;
  $('setup-car').textContent = f.name;
  try { game?.set_vehicle(vehicle); } catch (e) { console.warn('could not show this build:', e); }
  // Restart the demo car with the new build so its sound and behaviour match.
  if (changed && !racing) worker?.postMessage({ type: 'start', wetness: wetness(), mode: 'fun', vehicle, track: trackJson });
});

// The garage turntable: the car being looked at is drawn behind the garage screen's preview window.
let previewCar = '';
garage.onPreviewCar = (car, name) => {
  previewCar = car;
  $('g-show-name').textContent = name.toUpperCase();
  const at = garage.onShow();
  $('g-desc').textContent = at.description;
  $('g-count').textContent = `CAR ${at.index + 1} OF ${at.count}`;
  $('g-dots').replaceChildren(...Array.from({ length: at.count }, (_, i) => el('i', i === at.index ? 'on' : '')));
  ($('g-prev') as HTMLButtonElement).disabled = ($('g-next') as HTMLButtonElement).disabled = at.count < 2;
  if (screen === 'garage') showPreview();
};
garage.onFocus = (part) => game?.focus_showroom(part);
function showPreview() {
  if (!game || !previewCar) return;
  try { game.set_showroom(previewCar); } catch (e) { console.warn('could not show this car:', e); }
}

// Cached canvas & showroom frame geometry kept fresh via ResizeObserver (no per-frame layout reflows).
let viewSize: [number, number] = [Math.max(1, Math.round(canvas.clientWidth || innerWidth)), Math.max(1, Math.round(canvas.clientHeight || innerHeight))];
let frameRect: { left: number; top: number; width: number; height: number } | null = null;
let previewFrameDirty = true;

function updateViewSize(cw?: number, ch?: number) {
  const w = Math.max(1, Math.round(cw ?? (canvas.clientWidth || innerWidth)));
  const h = Math.max(1, Math.round(ch ?? (canvas.clientHeight || innerHeight)));
  viewSize = [w, h];
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  previewFrameDirty = true;
}

function updatePreviewRect() {
  const r = $('g-frame').getBoundingClientRect();
  if (r.width > 0 && r.height > 0) {
    frameRect = { left: r.left, top: r.top, width: r.width, height: r.height };
    previewFrameDirty = true;
  }
}

function framePreview() {
  if (!frameRect) updatePreviewRect();
  const r = frameRect;
  if (!r || !game) return;
  const [W, H] = viewSize;
  game.frame_showroom((r.left + r.width / 2) / Math.max(1, W), (r.top + r.height / 2) / Math.max(1, H), r.width / Math.max(1, W), r.height / Math.max(1, H));
  previewFrameDirty = false;
}

if (typeof ResizeObserver !== 'undefined') {
  const ro = new ResizeObserver((entries) => {
    for (const entry of entries) {
      if (entry.target === canvas) updateViewSize(entry.contentRect.width, entry.contentRect.height);
      else if (entry.target === $('g-frame')) updatePreviewRect();
    }
  });
  ro.observe(canvas);
  ro.observe($('g-frame'));
}
window.addEventListener('resize', () => {
  updateViewSize();
  if (screen === 'garage') updatePreviewRect();
});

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

function configureRenderer(g: Game) {
  g.set_view(settings.view);
  g.set_camera_fx(settings.shake, settings.fovKick);
  g.set_effects(settings.effects);
  applyConditions();
  applyPaint();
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
      if (endlessSeed !== null) g.set_endless(endlessSeed);
      else if (trackJson) { try { g.set_track(trackJson); } catch { /* fallback stock */ } }
      if (liveLine) g.set_racing_line(liveLine.points);
      if (screen === 'garage') { showPreview(); updatePreviewRect(); }
      renderFault = false;
      notify('good', 'GRAPHICS RESTORED', 'Renderer recovered.', { key: 'webgl', ms: 3000 });
    } catch (err) {
      renderFault = true;
      console.error('could not restore graphics context:', err);
      fail('The graphics context was lost and could not be restored. Reload the page to continue.');
    }
  })();
});

async function boot() {
  const text = $('loading-text');
  try {
    await init();
    updateViewSize();
    game = await Game.create(canvas);
    configureRenderer(game);
    $('backend-tag').textContent = `V1.0 · ${game.backend()}`;
    if (!serverUrl()) $('title-online-hint').textContent = 'RACE PEOPLE · COMING SOON';
    worker = new Worker(new URL('./sim-worker.js', import.meta.url), { type: 'module' });
    worker.onmessage = onWorker;
    worker.onerror = (e) => {
      const err = new Error(`The physics worker stopped: ${e.message || 'unknown error'}`);
      for (const w of garageWaiting.values()) w.fail(err);
      garageWaiting.clear();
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
    // Start a quiet demo session so the title screen has a car on track behind it.
    worker.postMessage({ type: 'start', wetness: wetness(), mode: 'fun' });
    void initTracks();
    const garageReady = garage.init().catch((e) => console.warn('garage unavailable:', e));
    show('title');
    if (/^#room=/.test(location.hash)) show('online');
    else if (/^#friend=/.test(location.hash)) void takeInvite();
    else if (/^#drag=/.test(location.hash)) void garageReady.then(takeDragLink);
    else if (firstVisit()) void garageReady.then(startFirstDrive);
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
    raceState = (m.race as Float32Array | undefined) ?? null;
    if (m.traffic) game?.set_traffic(m.traffic as Float32Array);
    // Cows, rockfall or a train just set up on the road ahead.
    if (m.news && endlessSeed !== null) flash(m.news as string, 3500);
  } else if (m.type === 'standings') {
    standings = JSON.parse(m.json) as Standings | null;
    if (finished && raceOn) fillRaceResults();
  } else if (m.type === 'learned') {
    learned.put(learnedKey(), m.json);
    if (raceOn) flash(raceIntro(), 3000);
  } else if (m.type === 'race-error') {
    console.warn('race unavailable:', m.message);
    raceOn = false;
    flash('NO RACE ON THIS TRACK: PRACTICE INSTEAD', 3000);
  } else if (m.type === 'garage') {
    const w = garageWaiting.get(m.id);
    garageWaiting.delete(m.id);
    if (m.error !== undefined) w?.fail(new Error(m.error));
    else w?.ok(m.result);
  } else if (m.type === 'ready') {
    if (drag) drag.ready = true;
    centreline = Array.from(m.centreline as Float32Array);
    liveLine = new LiveLine(m.racingLine as Float32Array);
    game?.set_racing_line(liveLine.points);
    if (viewer) game?.set_tv_spots(Float32Array.from(tvSpots(centreline)));
    drawMaps();
    if (m.sound) audio.setProfile(JSON.parse(m.sound) as SoundProfile);
    bakeSound(vehicle);
  } else if (m.type === 'inputs') {
    if (dailyRun) {
      dailyRun.rec.add(m.from, m.i);
      if (m.flushed && dailyRun.finishing) void judgeDaily();
    } else room?.send({ t: 'in', from: m.from, i: m.i, ...(m.pose ? { k: m.pose.tick, p: m.pose.p } : {}) });
  } else if (m.type === 'nudge') {
    if (onlineRace) nudge.add(m.before, m.after);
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
let steer = 0;
let shiftUp = false;
let shiftDown = false;
let lastShiftPad = { up: false, down: false, view: false, pause: false, look: false };

const isDriving = () => screen === 'hud' && racing && !paused;

window.addEventListener('keydown', (e) => {
  if (e.defaultPrevented) return;
  const k = e.code;
  // Trap Tab inside the topmost open modal dialog (#pause, #look, #telemetry, #g-sheet).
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
  // Closing a drawer always takes precedence over screen navigation or Photo Mode exit.
  if (k === 'Escape' && (!$('look').hidden || !$('telemetry').hidden)) {
    e.preventDefault();
    closeDrawers();
    return;
  }
  if (inInput) return;
  if (screen === 'photo') {
    if (k === 'KeyH') $('ph-bar').hidden = !$('ph-bar').hidden;
    else if (k === 'Escape') { e.preventDefault(); closePhoto(); }
    else if (k === 'BracketLeft') photoCar(-1);
    else if (k === 'BracketRight') photoCar(1);
    return;
  }
  if (screen === 'replay' && viewer) {
    switch (k) {
      case 'Space': e.preventDefault(); $('rp-play').click(); break;
      case 'ArrowLeft': viewerSeek(viewer.t - 5); break;
      case 'ArrowRight': viewerSeek(viewer.t + 5); break;
      case 'KeyC': $('rp-camera').click(); break;
      case 'BracketLeft': viewerCar(-1); break;
      case 'BracketRight': viewerCar(1); break;
      case 'Escape': e.preventDefault(); closeViewer(); break;
    }
    return;
  }
  if (screen === 'hud' || screen === 'pause') {
    if (k === 'Escape' || k === 'KeyP') { e.preventDefault(); togglePause(); return; }
  }
  if (isDriving()) {
    if (!e.repeat) {
      if (k === 'KeyE') shiftUp = true;
      if (k === 'KeyQ') shiftDown = true;
      if (k === 'KeyV') cycleView();
      if (k === 'KeyR') resetCar();

      if (k === 'KeyT') toggleDrawer('telemetry');
      if (endlessSeed !== null && k === 'KeyM') tapeDeck.press('next');
      if (endlessSeed !== null && k === 'KeyN') tapeDeck.press('toggle');
      if (endlessSeed !== null && k === 'KeyB') showAlbum($('album').hidden);
      if (endlessSeed !== null && k === 'KeyF') toggleCinema();
    }
    if (k.startsWith('Arrow') || k === 'Space') e.preventDefault();
    keys.add(k);
  } else if (screen === 'title' && k === 'Enter' && document.activeElement === document.body) {
    show('play');
  } else if (screen === 'tracks' && (k === 'Delete' || k === 'Backspace')) {
    editor.removeSelected();
  } else if (k === 'Escape' && screen === 'garage' && garageTab) {
    e.preventDefault();
    $('g-sheet-close').click();
  } else if (k === 'Escape' && screen in ESCAPE_TO) {
    e.preventDefault();
    if (screen === 'controls') $('controls-back').click();
    else {
      // Press the screen's own BACK so its side effects run too.
      const back = document.querySelector<HTMLButtonElement>(`#${screen} header [data-go]`);
      if (back) back.click();
      else show(ESCAPE_TO[screen]);
    }
  } else if (k === 'Escape') {
    closeDrawers();
  }
});
window.addEventListener('keyup', (e) => keys.delete(e.code));
window.addEventListener('blur', () => { keys.clear(); touch.release(); });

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

/// Endless mode is picked on the setup screen (START then drives the endless road instead of the track).
let endlessPicked = false;
/// The endless road being driven: its seed, or null on a circuit.
let endlessSeed: number | null = null;
/// Furthest anyone has driven on an endless road in this browser, m.
let endlessBest = loadNumber('apex.endless.best', 0);
let endlessRecordShown = false;
/// The biome the car was last in (index into the generator's biome list), to announce a new one.
let endlessBiome = 0;
/// Biomes crossed this run, in order, and the next distance milestone to announce, m.
let endlessTrail: number[] = [0];
let endlessMilestone = 5000;
/// The endless run's sky: the clock and the distance it was last moved at, the weather now and the weather it is
/// rolling in over (since `changedAt`), and the water on the road sent to the physics.
const journey = { hour: 12, road: 0, sky: 'clear' as Sky, was: 'clear' as Sky, changedAt: 0, wet: 0, lastAt: 0 };
let trackCard = { name: '', line: '' };
/// Postcards stamped on endless runs (all runs, this browser), and the run's roadside stops, fuel and checkpoints.
let postcards = new Set<string>(loadArray<unknown>('apex.postcards').filter((k): k is string => typeof k === 'string'));
let roadside = new Roadside(postcards);
/// Where the places were last looked up, m along the road, and when the roadside last ticked.
let placesAt = -1e9;
let roadsideAt = 0;
let wasPanning = false;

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
      + (endlessBest > 0 ? `Your furthest: ${(endlessBest / 1000).toFixed(1)} km.` : 'How far can you go?')
      + ` Postcards: ${albumKeys().filter((k) => postcards.has(k)).length} of ${albumKeys().length} (stop at chai stalls, viewpoints and villages; B on the road shows the album).`;
  }
  ($('setup-map') as unknown as SVGElement).style.visibility = on ? 'hidden' : '';
  $('setup-type').textContent = on ? 'ENDLESS' : 'TIME TRIAL';
  $('setup-laps-label').textContent = on ? 'FINISH' : 'LAPS';
  $('setup-laps').textContent = on ? 'NONE' : '3';
}

function startEndless() {
  leaveDrag();
  leaveFreeRoam();
  endDaily();
  endCareer();
  if (!worker) return;
  if (onlineRace) endOnlineRace();
  finished = false;
  paused = false;
  racing = true;
  governor.reset();
  lastLap = 0;
  traces.restart();
  replays.clear();
  laps = [];
  steer = 0;
  endlessRecordShown = endlessBest <= 0;
  leaveFieldRace();
  if (settings.sound) void audio.start();
  endlessSeed = (Math.random() * 0xffffffff) >>> 0;
  game?.set_ghost(EMPTY);
  game?.set_endless(endlessSeed);
  endlessBiome = 0;
  endlessTrail = [0];
  endlessMilestone = 5000;
  roadside = new Roadside(postcards);
  placesAt = -1e9;
  roadsideAt = 0;
  wasPanning = false;
  journey.hour = conditions.hour >= 0 ? conditions.hour : new Date().getHours() + new Date().getMinutes() / 60;
  journey.road = 0;
  journey.sky = conditions.weather;
  journey.was = conditions.weather;
  journey.changedAt = 0;
  journey.wet = wetness();
  journey.lastAt = 0;
  driveMusic.attach(menuAudio.context);
  tapeDeck.start(endlessSeed, 0, settings.sound);
  worker.postMessage({ type: 'start', wetness: wetness(), mode, vehicle, endless: endlessSeed, assists: assistsJson(), traffic: settings.traffic });
  const label = mode.toUpperCase();
  txt('hud-mode', `${label} MODE`);
  $('p-mode').textContent = label;
  showAssistChips();
  txt('hud-delta', '');
  txt('hud-lap-label', 'KM');
  txt('hud-laps', '');
  $('hud-map-box').hidden = true;
  $('hud-offtrack').hidden = true;
  $('p-lap-label').textContent = 'DISTANCE';
  $('p-best-label').textContent = 'FURTHEST';
  // The run opens on its first title moment (it says what the old start banner did).
  $('film-btn').hidden = false;
  clearTimeout(titleTimer);
  titleTimer = window.setTimeout(() => regionTitle(Math.max(0, game?.endless_biome() ?? 0), 'HOW FAR CAN YOU GO?'), 1200);
  show('hud');
}

/// The cinematic camera on or off (endless road only): the director takes the camera, bars slide in.
function toggleCinema(on = !cinema.on) {
  const ok = game?.set_cinematic(on, endlessSeed ?? 1) ?? false;
  cinema.set(ok);
  const b = $('film-btn');
  b.setAttribute('aria-pressed', String(ok));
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
  clearTimeout(titleTimer);
  game?.set_cinematic(false, 0);
  cinema.reset();
  $('film-btn').hidden = true;
  $('film-btn').setAttribute('aria-pressed', 'false');
  game?.clear_endless();
  applyConditions();
  txt('hud-lap-label', 'LAP');
  $('hud-map-box').hidden = false;
  $('p-lap-label').textContent = 'LAP';
  $('p-best-label').textContent = 'BEST LAP';
}

function updateEndlessHud(s: Float32Array) {
  const km = Math.max(0, s[S.road]) / 1000;
  txt('hud-lap', km.toFixed(km < 10 ? 2 : 1));
  txt('hud-time', fmtTime(s[S.simTime]));
  const furthest = s[S.furthest];
  if (furthest > endlessBest) {
    endlessBest = furthest;
    if (!endlessRecordShown) { endlessRecordShown = true; flash('NEW RECORD! KEEP GOING', 2500); }
    if (++hudTick % 60 === 0) saveValue('apex.endless.best', endlessBest);
  }
  txt('hud-best', `FURTHEST ${(endlessBest / 1000).toFixed(1)} KM`);
  const biome = game?.endless_biome() ?? -1;
  let flashed = true;
  if (biome >= 0 && biome !== endlessBiome) {
    endlessBiome = biome;
    endlessTrail.push(biome);
    const sky = skyFor(endlessSeed ?? 0, endlessTrail.length - 1, biome, conditions.weather);
    const news = sky !== journey.sky ? SKY_NEWS[sky] : '';
    if (sky !== journey.sky) {
      journey.was = journey.sky;
      journey.changedAt = performance.now();
    }
    journey.sky = sky;
    regionTitle(biome, news.replace(' · ', ''));
  } else if (s[S.road] >= endlessMilestone) {
    flash(`${endlessMilestone / 1000} KM · KEEP GOING`, 2000);
    endlessMilestone += 5000;
  } else {
    flashed = false;
  }
  tapeDeck.update(Math.abs(s[S.speed]), endlessBiome);
  updateRoadside(s, flashed);
  updateJourney(s);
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
  txt('hud-delta', `FUEL ${fuel.toFixed(1)} L${ahead !== null && fuel < TANK_L * 0.6 ? ` · STATION ${(ahead / 1000).toFixed(1)} KM` : ''}${roadside.checkpoints > 0 ? ` · CP ${roadside.checkpoints}` : ''}`);
  $('hud-delta').className = fuel < LOW_L ? 'warn small' : 'good small';
  // Stopped at a stall, viewpoint or village: the camera swings slowly round the car and the view.
  if (roadside.panning && !photo && !viewer && !cinema.on) {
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
  el.hidden = !on;
  if (!on) return;
  const keys = albumKeys();
  const extra = [...postcards].filter((k) => !keys.includes(k));
  $('album-count').textContent = `${keys.filter((k) => postcards.has(k)).length} OF ${keys.length}`;
  $('album-grid').innerHTML = [...keys, ...extra].map((k) => {
    const got = postcards.has(k);
    return `<div class="postcard${got ? ' got' : ''}">${got ? '' : '? '}${stampLabel(k)}</div>`;
  }).join('');
}
$('album-close').onclick = () => showAlbum(false);

const SKY_NEWS: Record<Sky, string> = { clear: ' · SKIES CLEARING', cloudy: ' · CLOUD ROLLING IN', rain: ' · RAIN AHEAD', fog: ' · MIST AHEAD' };

/// Run the endless clock and weather: the sky every frame, so dusk and a change of weather roll in smoothly, and
/// the road's water about once a second.
function updateJourney(s: Float32Array) {
  const now = performance.now();
  const road = Math.max(0, s[S.road]);
  // The clock runs with new road only (not backing up), and ignores a jump such as a reset to the start.
  const moved = road - journey.road;
  if (moved > 0 && moved < 500) journey.hour = advanceClock(journey.hour, moved / 1000);
  journey.road = road;
  const fading = journey.was !== journey.sky ? weatherFade(now - journey.changedAt) : 0;
  game?.set_sky(journey.hour, journey.sky, journey.was, fading);
  if (now - journey.lastAt < 1000) return;
  const dt = journey.lastAt ? (now - journey.lastAt) / 1000 : 0;
  journey.lastAt = now;
  const target = journey.sky === 'rain' && !onlineRace ? 1 : 0;
  const wet = stepWetness(journey.wet, target, Math.min(dt, 2));
  if (wet !== journey.wet) {
    journey.wet = wet;
    worker?.postMessage({ type: 'wetness', value: wet });
  }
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
  for (const c of all('.mode-card[data-mode]')) c.setAttribute('aria-checked', String(c.dataset.mode === m));
  fillSetup();
}

function startRace(free = false) {
  leaveDrag();
  if (!free && raceSetup.format !== 'time_trial') return startFieldRace();
  endCareer();
  endDaily();
  if (!worker) return;
  if (onlineRace) endOnlineRace();
  leaveEndless();
  leaveFieldRace();
  freeRoam = free;
  LAPS = free ? FREE_ROAM_LAPS : 3;
  txt('hud-laps', free ? '' : `/${LAPS}`);
  $('hud-bench').hidden = !free;
  bench.reset();
  benchDist = 0;
  benchT = -1;
  finished = false;
  paused = false;
  racing = true;
  governor.reset();
  lastLap = 0;
  traces.restart();
  replays.clear();
  laps = [];
  steer = 0;
  if (settings.sound) void audio.start();
  ghost.use(buildId, mode, trackKey);
  ghostClock = { lap: 0, lastT: 0, base: 0, start: 0 };
  game?.set_ghost(EMPTY);
  worker.postMessage({ type: 'start', wetness: wetness(), mode, vehicle, track: trackJson, assists: assistsJson() });
  const label = mode.toUpperCase();
  txt('hud-mode', `${label} MODE`);
  $('p-mode').textContent = label;
  showAssistChips();
  txt('hud-delta', '');
  if (free) flash('FREE ROAM · STOP, THEN LAUNCH TO TIME IT', 3500);
  else flash(assists().auto_shift ? 'GO! CROSS THE LINE TO START THE CLOCK' : 'GO! E SHIFTS UP, Q SHIFTS DOWN', 3500);
  show('hud');
}

// ---------- Career: tiers of races by class, stars for results ----------

let career = cleanProgress(loadObject('apex.career', {}));
/// The career event being raced (its setup stands in for the player's own until it ends).
let careerEvent: CareerEvent | null = null;
let careerScored = false;
/// The track picked before a career event borrowed the track, to put back after.
let trackBeforeCareer = '';

async function openCareer() {
  career = cleanProgress(loadObject('apex.career', {}));
  $('k-stars').textContent = `${totalStars(career)} / ${MAX_STARS} ★`;
  $('k-msg').hidden = true;
  fillDaily();
  fillCareer(null);
  const fc = await garage.fittedClass();
  fillCareer(fc?.cls ?? null);
  $('k-car').textContent = fc
    ? `YOUR CAR: ${($('car-name').textContent ?? '').toUpperCase()} · CLASS ${fc.cls} ${fc.pi}. Each tier takes cars up to its class; build or pick a car in the garage to fit.`
    : '';
}

function fillCareer(cls: string | null) {
  $('k-tiers').replaceChildren(...TIERS.map((tier) => {
    const open = tierOpen(career, tier);
    const fits = cls === null || classAllowed(cls, tier);
    const box = el('section', `card k-tier${open ? '' : ' locked'}`);
    const head = el('header');
    const badge = el('span', 'badge', `CLASS ${tier.maxClass} AND BELOW`);
    badge.style.background = classColor(tier.maxClass);
    head.append(el('h2', 'h2', tier.name), badge,
      el('span', 'label', open ? `${tierStars(career, tier)} / ${tier.events.length * 3} ★` : `🔒 ${starsBefore(career, tier)} / ${tier.needStars} ★ TO ENTER`));
    const events = el('div', 'k-events');
    for (const e of tier.events) {
      const card = el('div', 'card k-event');
      const track = stockTracks.find((t) => t.id === e.track)?.name ?? e.track;
      const laps = e.format === 'elimination' ? `${e.opponents + 1} CARS` : `${e.laps} LAPS`;
      const go = el('button', 'btn primary small', 'RACE') as HTMLButtonElement;
      go.disabled = !open || !fits;
      go.title = !open ? 'Win more stars to open this tier' : !fits ? `Your car is above class ${tier.maxClass}` : '';
      go.onclick = () => void startCareerEvent(e);
      card.append(
        el('span', 'strong', e.name),
        el('span', 'small', `${track.toUpperCase()} · ${FORMATS[e.format].name} · ${laps}`),
        el('span', 'k-stars', starText(career.stars[e.id] ?? 0)),
        go,
      );
      events.append(card);
    }
    box.append(head, events);
    return box;
  }));
}

function careerMessage(text: string) {
  $('k-msg').textContent = text;
  $('k-msg').hidden = false;
}

async function startCareerEvent(e: CareerEvent) {
  const tier = tierOf(e.id);
  if (!tier || !tierOpen(career, tier)) return;
  const fc = await garage.fittedClass();
  if (fc && !classAllowed(fc.cls, tier)) {
    careerMessage(`Your car is class ${fc.cls}: ${tier.name} takes class ${tier.maxClass} and below. Change parts or cars in the garage.`);
    return;
  }
  const t = stockTracks.find((x) => x.id === e.track);
  if (!careerEvent) trackBeforeCareer = currentId();
  if (!t || !(await useTrack(t))) {
    careerMessage("That event's track isn't available. Try again in a moment.");
    return;
  }
  careerEvent = e;
  raceSetup = eventSetup(e);
  startFieldRace();
}

/// Leave the career event: the player's own race setup and track come back.
function endCareer() {
  if (!careerEvent) return;
  careerEvent = null;
  raceSetup = loadObject('apex.race', DEFAULT_SETUP);
  if (!(raceSetup.format in FORMATS)) raceSetup = { ...DEFAULT_SETUP };
  const back = [...savedTracks, ...stockTracks].find((t) => t.id === trackBeforeCareer) ?? stockTracks[0];
  if (back) void useTrack(back);
  fillSetup();
}

function scoreCareer(e: CareerEvent, me: { position: number; finish: number | null; out: number | null } | null) {
  careerScored = true;
  const tier = tierOf(e.id)!;
  const next = TIERS[TIERS.indexOf(tier) + 1];
  const wasOpen = next ? tierOpen(career, next) : true;
  const stars = me ? starsFor(me.position, me.finish !== null || me.out !== null) : 0;
  const better = recordStars(career, e.id, stars);
  if (better) {
    saveValue('apex.career', career);
    scheduleSync();
  }
  let line = `${e.name} · ${starText(stars)}${better ? ' · NEW BEST' : ''}`;
  if (next && !wasOpen && tierOpen(career, next)) line += ` · ${next.name} IS OPEN`;
  $('r-career').textContent = line;
  $('r-career').hidden = false;
}

// ---------- Daily challenge: today's car, track and mode for everyone; runs judged by the server ----------

let dailyToday: DailyChallenge | null = null;
let dailyBests = cleanBests(loadObject('apex.daily', {}), today());
/// A daily run under way (or just finished): its challenge and the inputs of every tick.
let dailyRun: { c: DailyChallenge; rec: RunRecorder; finishing: boolean; ghost: RunGhost | null } | null = null;
/// Someone's weekly run to race, replayed into a ghost (see `pickGhost`).
interface RunGhost { code: string; name: string; time: number; samples: Float32Array }
/// True while the daily's car and track stand in for the player's own.
let dailyOn = false;

async function loadDaily(): Promise<DailyChallenge | null> {
  const d = today();
  if (dailyToday?.day === d) return dailyToday;
  try {
    dailyToday = JSON.parse(await garageCall('event', `daily:${d}`)) as DailyChallenge;
  } catch (e) {
    console.warn('no daily challenge:', e);
    return null;
  }
  return dailyToday;
}

async function fillDaily() {
  const box = $('k-daily');
  const c = await loadDaily();
  if (!c) {
    box.replaceChildren(el('p', 'body', "Today's challenge could not load."));
    return;
  }
  const best = dailyBests[String(c.day)];
  const info = el('div', 'stack-4');
  info.append(
    el('span', 'eyebrow accent', `DAILY CHALLENGE · NEW ONE IN ${untilTomorrow()}`),
    el('span', 'h2', `${c.car_name.toUpperCase()} · ${c.track_name.toUpperCase()}`),
    el('span', 'small', `${c.mode.toUpperCase()} MODE · STANDING START · ${c.laps} CLEAN LAPS · YOUR BEST ${best ? fmtTime(best) : '-'}`),
  );
  const go = el('button', 'btn primary', 'DRIVE IT');
  go.onclick = () => void startEvent(c);
  const board = el('ol', 'stack-4 o-list');
  board.id = 'k-board';
  board.setAttribute('aria-label', "Today's board");
  box.replaceChildren(info, go, board);
  void fillDailyBoard(c.day);
}

function boardRows(b: DailyBoard): HTMLElement[] {
  const rows = b.top.map((e, i) => {
    const li = el('li', b.me && b.me.rank === i + 1 ? 'me' : '');
    li.append(el('span', '', String(i + 1)), el('span', '', e.name), el('span', '', fmtTime(e.time)));
    return li;
  });
  if (b.me && b.me.rank > b.top.length) {
    const li = el('li', 'me');
    li.append(el('span', '', String(b.me.rank)), el('span', '', 'YOU'), el('span', '', fmtTime(b.me.time)));
    rows.push(li);
  }
  if (!rows.length) rows.push(el('li', 'sub', 'No runs yet today. Be the first.'));
  return rows;
}

async function fillDailyBoard(day: number) {
  const list = document.getElementById('k-board');
  if (!list) return;
  if (!serverUrl()) {
    list.replaceChildren(el('li', 'sub', 'The global board opens once the game server is switched on. Your best is kept here.'));
    return;
  }
  try {
    const b = await account.api<DailyBoard>('GET', `/daily?day=${day}&pid=${playerId()}`);
    list.replaceChildren(...boardRows(b));
  } catch (e) {
    list.replaceChildren(el('li', 'sub', e instanceof Error ? e.message : "Couldn't load the board."));
  }
}

async function startEvent(c: DailyChallenge) {
  if (!worker) return;
  if (onlineRace) endOnlineRace();
  endCareer();
  leaveEndless();
  leaveFieldRace();
  leaveFreeRoam();
  const runGhost = c.kind === 'weekly' && eventGhost?.week === c.week ? eventGhost.g : null;
  dailyRun = { c, rec: new RunRecorder(), finishing: false, ghost: runGhost };
  dailyOn = true;
  applyConditions();
  mode = c.mode;
  LAPS = c.laps;
  finished = false;
  paused = false;
  racing = false;
  lastLap = 0;
  traces.restart();
  replays.clear();
  laps = [];
  steer = 0;
  try {
    game?.set_track(c.track);
    game?.set_vehicle(c.vehicle);
  } catch (e) { console.warn(e); }
  game?.set_ghost(EMPTY);
  txt('hud-laps', `/${LAPS}`);
  txt('hud-mode', `${mode.toUpperCase()} MODE · ${c.kind === 'weekly' ? 'WEEKLY' : 'DAILY'}`);
  $('p-mode').textContent = mode.toUpperCase();
  $('hud-assists').hidden = mode !== 'fun';
  txt('hud-delta', '');
  show('hud');
  if (settings.sound) void audio.start();
  // On the grid, still, until the lights: the clock starts with the first tick.
  worker.postMessage({ type: 'start', wetness: 0, mode: 'fun', vehicle: c.vehicle, track: c.track });
  worker.postMessage({ type: 'pause', paused: true });
  const run = dailyRun;
  if (runGhost) flash(`RACING ${runGhost.name.toUpperCase()}'S GHOST · ${fmtTime(runGhost.time)}`, 900);
  for (const [i, n] of ['3', '2', '1'].entries()) setTimeout(() => { if (dailyRun === run) flash(n, 900); }, i * 1000);
  setTimeout(() => {
    if (dailyRun !== run) return;
    racing = true;
    governor.reset();
    worker!.postMessage({ type: 'start', mode: c.mode, vehicle: c.vehicle, track: c.track, online: true, slot: 0 });
    flash('GO!', 1200);
  }, 3000);
}

function finishDaily() {
  if (!dailyRun || dailyRun.finishing) return;
  dailyRun.finishing = true;
  finished = true;
  racing = false;
  worker?.postMessage({ type: 'pause', paused: true });
  worker?.postMessage({ type: 'flush' });
  worker?.postMessage({ type: 'telemetry' });
  $('r-mode').textContent = `${dailyRun.c.kind === 'weekly' ? 'WEEKLY EVENT' : 'DAILY CHALLENGE'} · ${dailyRun.c.car_name.toUpperCase()} · ${dailyRun.c.mode.toUpperCase()}`;
  $('r-track').textContent = dailyRun.c.track_name.toUpperCase();
  $('r-standings').hidden = true;
  $('r-total').previousElementSibling!.textContent = 'RUN TIME';
  $('r-total').textContent = '…';
  $('r-career').textContent = 'CHECKING THE RUN…';
  $('r-career').hidden = false;
  show('results');
}

/// Time the run here exactly as the server will, keep the best, and send it to the board. The server checks it by
/// replaying it a slice at a time, so this waits on its ticket.
async function judgeDaily() {
  const run = dailyRun;
  if (!run) return;
  const c = run.c;
  const weekly = c.kind === 'weekly';
  const id = eventId(c);
  const line = $('r-career');
  if (run.rec.broken) { line.textContent = "THIS RUN WASN'T RECORDED WHOLE, SO IT CAN'T COUNT"; return; }
  let r: { ok: boolean; time?: number; laps?: number[]; error?: string };
  try {
    r = JSON.parse(await garageCall('event-judge', eventKey(c), JSON.stringify(run.rec.inputs)));
  } catch (e) {
    r = { ok: false, error: e instanceof Error ? e.message : String(e) };
  }
  if (dailyRun !== run) return;
  if (!r.ok || r.time === undefined) {
    $('r-total').textContent = '-';
    line.textContent = `THIS RUN DOESN'T COUNT: ${String(r.error).toUpperCase()}`;
    return;
  }
  const time = r.time;
  $('r-total').textContent = fmtTime(time);
  const bests = weekly ? weeklyBests : dailyBests;
  const span = weekly ? 'THIS WEEK' : 'TODAY';
  const better = recordBest(bests, id, time);
  if (better) {
    saveValue(weekly ? 'apex.weekly' : 'apex.daily', bests);
    scheduleSync();
  }
  let head = better ? `NEW PERSONAL BEST ${span}` : `YOUR BEST ${span} ${fmtTime(bests[String(id)])}`;
  if (run.ghost) {
    const gap = Math.abs(time - run.ghost.time).toFixed(2);
    head += ` · ${time < run.ghost.time ? 'BEAT' : time > run.ghost.time ? 'BEHIND' : 'DEAD LEVEL WITH'} ${run.ghost.name.toUpperCase()}${time === run.ghost.time ? '' : ` BY ${gap} S`}`;
  }
  line.textContent = head;
  if (!serverUrl()) return;
  line.textContent = `${head} · SENDING TO THE BOARD…`;
  const lead = better ? 'NEW PERSONAL BEST · ' : '';
  try {
    const name = loadString('apex.nick', '') || 'DRIVER';
    const sent = await account.api<Ticket & { ticket: number }>('POST', weekly ? '/weekly' : '/daily', {
      [weekly ? 'week' : 'day']: id, pid: playerId(), name, inputs: encodeInputs(run.rec.inputs), claim: time,
    });
    let t: Ticket = sent;
    if (t.state === 'wait' && !t.tomorrow) notify('info', 'RUN SENT', 'The server is checking it. Your board place shows up when it is done.', { key: 'run', ms: 0 });
    let misses = 0;
    // The server replays the run a slice at a time (the free plan's small CPU allowance per request).
    while (t.state === 'wait') {
      if (dailyRun !== run) return;
      if (t.tomorrow) {
        line.textContent = `${head} · THE SERVER CHECKS IT TOMORROW (TODAY'S CHECKS ARE USED UP)`;
        notify('warn', 'QUEUED FOR TOMORROW', `Today's run checks are used up. Your run waits in the queue and gets its board place after ${backAt()}.`, { key: 'run', ms: 12000 });
        return;
      }
      const pct = t.of ? Math.round((100 * t.at) / t.of) : 0;
      line.textContent = `${head} · SERVER CHECKING ${t.ahead ? `(${t.ahead} AHEAD) ` : `${pct}%`}`;
      await new Promise((ok) => setTimeout(ok, 2000 * (1 + misses)));
      try {
        t = await account.api<Ticket>('GET', `/run?ticket=${sent.ticket}`);
        if (misses) notify('info', 'RECONNECTED', 'Still checking your run.', { key: 'run', ms: 0 });
        misses = 0;
      } catch (e) {
        // The run stays queued on the server: lost touch only means asking again a little later.
        if (++misses > 5 || (e instanceof account.ApiError && e.status > 0 && e.status < 500)) throw e;
        notify('info', 'RECONNECTING…', 'Lost touch with the server. Your run is still queued there.', { key: 'run', ms: 0 });
      }
    }
    if (dailyRun !== run) return;
    if (t.state === 'done' && t.ok) {
      line.textContent = `${head} · ${t.rank ? `${ordinal(t.rank)} OF ${t.entries} ${span}` : 'SENT'}`;
      notify('good', t.rank ? `${ordinal(t.rank)} OF ${t.entries} ${span}` : 'RUN COUNTED', t.better ? 'Your new best is on the board.' : 'Checked. Your best stays on the board.', { key: 'run' });
    } else if (t.state === 'done') {
      line.textContent = `${head} · THE SERVER DIDN'T COUNT IT: ${t.error.toUpperCase()}`;
      notify('bad', 'RUN NOT COUNTED', t.error, { key: 'run', ms: 9000 });
    } else {
      line.textContent = `${head} · SENT`;
      notify('good', 'RUN SENT', '', { key: 'run', ms: 3000 });
    }
  } catch (e) {
    if (dailyRun !== run) return;
    const msg = e instanceof Error ? e.message : String(e);
    line.textContent = `${lead}THE BOARD DIDN'T TAKE IT: ${msg.toUpperCase()}`;
    notify('bad', "THE BOARD DIDN'T GET THIS RUN", `${msg} Your time is still saved on this device.`, { key: 'run', ms: 9000 });
  }
}

// ---------- Weekly event: one car on one real circuit for a week, a shared board, and friends' ghosts ----------

let weeklyNow: DailyChallenge | null = null;
let weeklyBests = cleanBests(loadObject('apex.weekly', {}), thisWeek());
let friends = cleanFriends(loadArray('apex.friends', []));
/// This player's friend code (worked out from their player id, as the server does).
let myCode = '';
/// The ghost picked for the next weekly drive.
let eventGhost: { week: number; g: RunGhost } | null = null;

async function loadWeekly(): Promise<DailyChallenge | null> {
  const w = thisWeek();
  if (weeklyNow?.week === w) return weeklyNow;
  try {
    weeklyNow = JSON.parse(await garageCall('event', `weekly:${w}`)) as DailyChallenge;
  } catch (e) {
    console.warn('no weekly event:', e);
    return null;
  }
  return weeklyNow;
}

function weeklyMsg(text: string, bad = false) {
  const m = $('w-msg');
  m.textContent = text;
  m.classList.toggle('warn', bad);
  m.hidden = !text;
}

async function openWeekly() {
  show('weekly');
  weeklyMsg('');
  myCode ||= await friendCode(playerId());
  $('w-code').textContent = showCode(myCode);
  const c = await loadWeekly();
  if (!c) {
    $('w-event').replaceChildren(el('p', 'body', "This week's event could not load."));
    return;
  }
  fillWeeklyEvent(c);
  void fillWeeklyBoards(c);
}

function fillWeeklyEvent(c: DailyChallenge) {
  $('w-left').textContent = `NEW EVENT IN ${untilNextWeek()}`;
  const best = weeklyBests[String(c.week)];
  const info = el('div', 'stack-4');
  const g = eventGhost?.week === c.week ? eventGhost.g : null;
  info.append(
    el('span', 'eyebrow accent', `THIS WEEK · ${c.mode.toUpperCase()} MODE · STANDING START · ${c.laps} CLEAN LAP${c.laps > 1 ? 'S' : ''}`),
    el('span', 'h2', `${c.car_name.toUpperCase()} · ${c.track_name.toUpperCase()}`),
    el('span', 'small', `YOUR BEST ${best ? fmtTime(best) : '-'} · ${g ? `GHOST: ${g.name.toUpperCase()} ${fmtTime(g.time)}` : 'PICK GHOST ON ANY TIME TO RACE IT'}`),
  );
  const buttons = el('div', 'row gap-8');
  const go = el('button', 'btn primary', g ? `RACE ${g.name.toUpperCase()}'S GHOST` : 'DRIVE IT');
  go.onclick = () => void startEvent(c);
  buttons.append(go);
  if (g) {
    const clear = el('button', 'btn small', 'NO GHOST');
    clear.onclick = () => { eventGhost = null; fillWeeklyEvent(c); void fillWeeklyBoards(c); };
    buttons.append(clear);
  }
  $('w-event').replaceChildren(info, buttons);
}

function ghostButton(c: DailyChallenge, code: string, name: string): HTMLElement {
  const b = el('button', 'btn tiny-btn', eventGhost?.g.code === code ? 'PICKED' : 'GHOST');
  b.onclick = () => void pickGhost(c, code, name);
  return b;
}

async function fillWeeklyBoards(c: DailyChallenge) {
  const board = $('w-board');
  const list = $('w-friends');
  const mine = (code: string) => code === myCode;
  if (!serverUrl()) {
    board.replaceChildren(el('li', 'sub', 'The board opens once the game server is switched on. Your best is kept here.'));
    list.replaceChildren(...friends.map((f) => friendRow(c, f.code, f.name, null)));
    return;
  }
  try {
    const b = await account.api<WeekBoard>('GET', `/weekly?week=${c.week}&pid=${playerId()}&friends=${friends.map((f) => f.code).join(',')}`);
    $('w-entries').textContent = `${b.entries} DRIVER${b.entries === 1 ? '' : 'S'}`;
    const rows = b.top.map((e, i) => {
      const li = el('li', `${mine(e.code) ? 'me' : ''} ${eventGhost?.g.code === e.code ? 'ghosting' : ''}`);
      li.append(el('span', '', String(i + 1)), el('span', '', mine(e.code) ? `${e.name} (YOU)` : e.name), el('span', '', fmtTime(e.time)), ghostButton(c, e.code, e.name));
      return li;
    });
    if (b.me && b.me.rank > b.top.length) {
      const li = el('li', 'me');
      li.append(el('span', '', String(b.me.rank)), el('span', '', 'YOU'), el('span', '', fmtTime(b.me.time)), ghostButton(c, b.me.code, 'YOU'));
      rows.push(li);
    }
    if (!rows.length) rows.push(el('li', 'sub', 'No times yet this week. Set the first.'));
    board.replaceChildren(...rows);
    const times = new Map(b.friends.map((f) => [f.code, f]));
    const sorted = [...friends].sort((x, y) => (times.get(x.code)?.time ?? Infinity) - (times.get(y.code)?.time ?? Infinity));
    list.replaceChildren(...sorted.map((f) => friendRow(c, f.code, f.name || times.get(f.code)?.name || showCode(f.code), times.get(f.code) ?? null)));
  } catch (e) {
    board.replaceChildren(el('li', 'sub', e instanceof Error ? e.message : "Couldn't load the board."));
    list.replaceChildren(...friends.map((f) => friendRow(c, f.code, f.name, null)));
  }
  if (!friends.length) list.replaceChildren(el('li', 'sub', 'No friends yet. Send them your invite link, or add their code.'));
}

function friendRow(c: DailyChallenge, code: string, name: string, t: { time: number; rank: number } | null): HTMLElement {
  const li = el('li', eventGhost?.g.code === code ? 'ghosting' : '');
  const drop = el('button', 'btn tiny-btn', '✕');
  drop.setAttribute('aria-label', `Remove ${name}`);
  drop.onclick = () => {
    friends = friends.filter((f) => f.code !== code);
    saveValue('apex.friends', friends);
    scheduleSync();
    void fillWeeklyBoards(c);
  };
  const right = el('span', 'row gap-6');
  if (t) right.append(ghostButton(c, code, name));
  right.append(drop);
  li.append(el('span', '', t ? String(t.rank) : '-'), el('span', '', name || showCode(code)), el('span', t ? '' : 'sub', t ? fmtTime(t.time) : 'NO TIME YET'), right);
  return li;
}

/// Download someone's best run this week and replay it here into a ghost.
async function pickGhost(c: DailyChallenge, code: string, name: string) {
  weeklyMsg('LOADING THE GHOST…');
  try {
    const g = await account.api<{ name: string; time: number; inputs: string }>('GET', `/weekly/ghost?week=${c.week}&code=${code}`);
    const inputs = decodeInputs(g.inputs);
    if (!inputs) throw new Error('that run is not readable');
    const samples = JSON.parse(await garageCall('event-ghost', eventKey(c), JSON.stringify(Array.from(inputs)))) as number[];
    eventGhost = { week: c.week, g: { code, name: name === 'YOU' ? 'YOUR BEST' : name || g.name, time: g.time, samples: Float32Array.from(samples) } };
    weeklyMsg('');
    fillWeeklyEvent(c);
    void fillWeeklyBoards(c);
  } catch (e) {
    weeklyMsg(`COULDN'T LOAD THAT GHOST: ${(e instanceof Error ? e.message : String(e)).toUpperCase()}`, true);
  }
}

function addFriendFrom(codeText: string, name: string): boolean {
  const code = readCode(codeText);
  if (!code) { weeklyMsg("THAT ISN'T A FRIEND CODE: IT'S 8 LETTERS AND DIGITS, LIKE ABCD-EF23", true); return false; }
  if (!addFriend(friends, code, name, myCode)) {
    weeklyMsg(code === myCode ? "THAT'S YOUR OWN CODE" : 'YOUR FRIENDS LIST IS FULL (50)', true);
    return false;
  }
  saveValue('apex.friends', friends);
  scheduleSync();
  weeklyMsg(`ADDED ${(name || showCode(code)).toUpperCase()}`);
  return true;
}

$('play-weekly').onclick = () => void openWeekly();
$('w-add').onclick = () => {
  if (!addFriendFrom($<HTMLInputElement>('w-friend').value, $<HTMLInputElement>('w-friend-name').value.trim())) return;
  $<HTMLInputElement>('w-friend').value = '';
  $<HTMLInputElement>('w-friend-name').value = '';
  if (weeklyNow) void fillWeeklyBoards(weeklyNow);
};
$('w-invite').onclick = async () => {
  myCode ||= await friendCode(playerId());
  const link = inviteLink(location.href, myCode, loadString('apex.nick', ''));
  try {
    await navigator.clipboard.writeText(link);
    weeklyMsg('INVITE LINK COPIED. WHOEVER OPENS IT ADDS YOU AS A FRIEND.');
  } catch {
    weeklyMsg(link);
  }
};

/// Opened from a friend's invite link: add them and show the week's event.
async function takeInvite() {
  const f = readInvite(location.hash);
  if (!f) return;
  history.replaceState(null, '', `${location.pathname}${location.search}`);
  myCode ||= await friendCode(playerId());
  await openWeekly();
  addFriendFrom(f.code, f.name);
  if (weeklyNow) void fillWeeklyBoards(weeklyNow);
}

/// Leave the daily: the player's own car and track come back. Answers whether a daily was on.
function endDaily(): false | 'daily' | 'weekly' {
  if (!dailyRun && !dailyOn) return false;
  const kind = dailyRun?.c.kind === 'weekly' ? 'weekly' : 'daily';
  dailyRun = null;
  dailyOn = false;
  applyConditions();
  try {
    game?.set_vehicle(vehicle);
    game?.set_track(trackJson || JSON.stringify(stockTracks[0]));
  } catch (e) { console.warn(e); }
  return kind;
}

// ---------- Free roam: no finish, and a test bench that times launches, stops and corners ----------

/// Laps in free roam: never reached.
const FREE_ROAM_LAPS = 1e6;
let freeRoam = false;
const bench = new TestBench();
let benchDist = 0;
let benchT = -1;
let benchShown: BenchResult | null = null;

function updateBench(s: Float32Array) {
  const t = s[S.simTime];
  const v = Math.abs(s[S.speed]);
  // Distance from speed over sim time (the worker's own clock, so pauses and slow frames don't count).
  if (benchT >= 0 && t > benchT) benchDist += (v / 3.6) * (t - benchT);
  benchT = t;
  bench.update(t, benchDist, v, s[S.throttle], s[S.brake], s[S.latG]);
  $('hb-status').textContent = bench.status;
  $('hb-top').textContent = `TOP ${Math.round(settings.mph ? bench.top * 0.621371 : bench.top)} ${settings.mph ? 'MPH' : 'KM/H'}`;
  if (bench.last && bench.last !== benchShown) {
    benchShown = bench.last;
    const best = bench.best.get(bench.last.id) === bench.last;
    if (!showProof(bench.last)) flash(`${bench.last.label} ${fmtBench(bench.last)}${best ? ' · BEST' : ''}`, 2500);
    fillBench();
  } else {
    // The cornering figure improves without a flash, so the list may not show it yet.
    const lateral = bench.best.get('lateral');
    if (lateral && document.getElementById('hb-lateral')?.textContent !== fmtBench(lateral)) fillBench();
  }
}

/// The fitted car's published figures, and whether parts change it from the car they were measured on.
let realCache: { text: string; figures: RealFigure[] } = { text: '', figures: [] };
function realFigures(): { figures: RealFigure[]; stock: boolean } {
  const car = garage.fittedCar();
  if (!car) return { figures: [], stock: false };
  if (realCache.text !== car.text) realCache = { text: car.text, figures: figuresOf(car.text) };
  return { figures: realCache.figures, stock: car.stock };
}

/// A bench result next to the real car's figure for the same test, when the car's file has one. With parts fitted
/// it compares with the stock car and says so.
let proofUntil = 0;
function showProof(r: BenchResult): boolean {
  const { figures, stock } = realFigures();
  const real = realFor(r.id, figures);
  if (!real) return false;
  $('proof-test').textContent = r.label;
  $('proof-you').textContent = fmtBench(r);
  $('proof-real-label').textContent = stock ? 'REAL CAR' : 'STOCK REAL CAR';
  $('proof-real').textContent = `${real.v} S`;
  const v = verdict(r.value, real.v);
  const line = $('proof-verdict');
  line.textContent = stock ? v.text : 'YOUR BUILD HAS PARTS FITTED';
  line.classList.toggle('good', stock && v.close);
  $('proof-src').textContent = `${real.conditions ?? 'Published figure'} Same specs, same physics.`;
  $('proof').hidden = false;
  $('hud-message').hidden = true;
  proofUntil = performance.now() + 6000;
  hideFirstDriveHints();
  return true;
}

function fillBench() {
  const list = $('hb-list');
  list.replaceChildren();
  for (const id of ['0-100', '0-200', 'quarter', 'trap', '100-0', 'lateral']) {
    const r = bench.best.get(id);
    if (!r) continue;
    const li = el('li', 'kv tight');
    const v = el('span', 'strong', fmtBench(r));
    if (id === 'lateral') v.id = 'hb-lateral';
    li.append(el('span', 'label', r.label), v);
    list.append(li);
    const real = realFor(id, realFigures().figures);
    if (real) {
      const row = el('li', 'kv tight real');
      row.append(el('span', 'label', realFigures().stock ? 'REAL CAR' : 'STOCK REAL CAR'), el('span', '', `${real.v} S`));
      list.append(row);
    }
  }
}

// ---------- Races against the field ----------

const learned = new LearnedCache();
let raceSetup: RaceSetup = loadObject('apex.race', DEFAULT_SETUP);
if (!(raceSetup.format in FORMATS)) raceSetup = { ...DEFAULT_SETUP };
/// The assists you chose per mode; a mode missing here uses its own.
const assistsByMode: Record<string, Assists> = loadObject('apex.assists', {});
/// A race against the field is under way (or just finished).
let raceOn = false;
let raceState: Float32Array | null = null;
let standings: Standings | null = null;
let lightsShown = -1;
let lightsTimer = 0;
let racePhase = 0;
let raceMsg = '';

const assists = (): Assists => assistsByMode[mode] ?? modeAssists(mode);
/// What to send the worker: nothing when the mode's own assists are in use.
const assistsJson = () => (assistsByMode[mode] ? JSON.stringify(assistsByMode[mode]) : '');
const learnedKey = () => `${buildId}|${trackKey || 'stock'}|${mode}${wetness() > 0 ? '|wet' : ''}`;

// ---------- Time of day and weather ----------

interface Weather { hour: number; weather: 'clear' | 'cloudy' | 'rain' | 'fog' }
const conditions: Weather = loadObject('apex.conditions', { hour: -1, weather: 'clear' });
const WEATHER_LINES: Record<Weather['weather'], string> = {
  clear: 'Dry track.',
  cloudy: 'Grey skies, soft light. Dry track.',
  rain: 'Wet track: about a third less grip, longer braking, spray behind every car. Headlights on.',
  fog: 'Fog closes the view to a couple of hundred metres. Dry track. Headlights on.',
};
/// Water on the road for the physics (rain only, and never online).
function wetness(): number {
  return conditions.weather === 'rain' && !onlineRace && !dailyOn ? 1 : 0;
}
/// Show the chosen conditions (online races are drawn clear, as they are raced dry).
function applyConditions() {
  // NIGHT RUN (-2) is a look with its own clock: the game follows the look's hour.
  // Always night: the Night Run look keeps its own clock, so the game gets no hour of its own.
  const hour = -1;
  game?.set_conditions(hour, onlineRace || dailyOn ? 'clear' : conditions.weather);
}
/// The NIGHT RUN time chip: switches to the Night Run look (and back to the arcade look when another time is picked).
const NIGHT_RUN = -2;
function isNightRunLook() {
  const name = game ? JSON.parse(game.style_json()).name : style?.name;
  return String(name ?? '').replace(/\s/g, '').toLowerCase() === 'nightrun';
}
function pickHour(hour: number) {
  const was = conditions.hour;
  conditions.hour = hour;
  if (hour === NIGHT_RUN && !isNightRunLook()) {
    style = JSON.parse(Game.preset('nightrun') ?? '{}');
    applyStyle();
  } else if (hour !== NIGHT_RUN && was === NIGHT_RUN && isNightRunLook()) {
    style = JSON.parse(Game.preset('arcade') ?? '{}');
    applyStyle();
  }
  fillConditions();
}
function fillConditions() {
  for (const b of all('[data-hour]')) b.setAttribute('aria-checked', String(Number(b.dataset.hour) === conditions.hour));
  for (const b of all('[data-weather]')) b.setAttribute('aria-checked', String(b.dataset.weather === conditions.weather));
  $('setup-weather-line').textContent = WEATHER_LINES[conditions.weather];
  saveValue('apex.conditions', conditions);
  applyConditions();
}
for (const b of all('[data-hour]')) b.onclick = () => pickHour(Number(b.dataset.hour));
for (const b of all('[data-weather]')) b.onclick = () => {
  const wasWet = wetness() > 0;
  conditions.weather = b.dataset.weather as Weather['weather'];
  fillConditions();
  // The car in the background drives on the new surface.
  if (wasWet !== wetness() > 0 && !racing) worker?.postMessage({ type: 'start', wetness: wetness(), mode: 'fun', vehicle, track: trackJson });
};

function raceIntro(): string {
  const f = FORMATS[raceSetup.format].name;
  return raceSetup.format === 'endurance' ? `${f} · THE PIT BOX IS JUST PAST THE LINE, ON THE RIGHT` : `${f} · GET READY`;
}

function showAssistChips() {
  const a = assists();
  $('hud-assists').hidden = !(a.abs || a.traction_control || a.stability_control);
  $('as-abs').hidden = !a.abs;
  $('as-tc').hidden = !a.traction_control;
  $('as-esc').hidden = !a.stability_control;
  // Fun mode shifts for you; the others get gear buttons above the pedals.
  touch.showShift(mode !== 'fun');
  touch.release();
}

function fillSetup() {
  const s = raceSetup;
  for (const b of all('[data-format]')) b.setAttribute('aria-checked', String(b.dataset.format === s.format));
  for (const b of all('[data-grid]')) b.setAttribute('aria-checked', String(b.dataset.grid === s.grid));
  $('setup-format-line').textContent = FORMATS[s.format].line;
  const field = hasField(s.format);
  $('setup-opp-row').hidden = !field;
  $('setup-diff-row').hidden = !field;
  $('setup-grid-row').hidden = !field;
  $('setup-laps-row').hidden = s.format === 'elimination' || s.format === 'time_trial';
  $<HTMLInputElement>('setup-opp').value = String(s.opponents);
  $('setup-opp-v').textContent = `${s.opponents} CAR${s.opponents === 1 ? '' : 'S'}`;
  $<HTMLInputElement>('setup-diff').value = String(s.difficulty);
  $('setup-diff-v').textContent = difficultyName(s.difficulty);
  const lapsIn = $<HTMLInputElement>('setup-laps-in');
  lapsIn.max = s.format === 'drift' ? '5' : '30';
  lapsIn.value = String(s.laps);
  $('setup-laps-v').textContent = `${s.format === 'drift' ? Math.min(s.laps, 5) : s.laps}`;
  const a = assists();
  for (const b of all('[data-assist]')) b.setAttribute('aria-pressed', String(a[b.dataset.assist as keyof Assists]));
  $('setup-assists-reset').hidden = !assistsByMode[mode];
  $('setup-gearbox').textContent = a.auto_shift ? 'AUTOMATIC' : 'MANUAL (E / Q)';
  saveValue('apex.race', s);
  fillConditions();
}

for (const b of all('[data-format]')) b.onclick = () => { raceSetup.format = b.dataset.format as Format; fillSetup(); };
for (const b of all('[data-grid]')) b.onclick = () => { raceSetup.grid = b.dataset.grid as Grid; fillSetup(); };
$<HTMLInputElement>('setup-opp').oninput = (e) => { raceSetup.opponents = Number((e.target as HTMLInputElement).value); fillSetup(); };
$<HTMLInputElement>('setup-diff').oninput = (e) => { raceSetup.difficulty = Number((e.target as HTMLInputElement).value); fillSetup(); };
$<HTMLInputElement>('setup-laps-in').oninput = (e) => { raceSetup.laps = Number((e.target as HTMLInputElement).value); fillSetup(); };
for (const b of all('[data-assist]')) b.onclick = () => {
  const a = { ...assists() };
  const k = b.dataset.assist as keyof Assists;
  a[k] = !a[k];
  if (sameAssists(a, modeAssists(mode))) delete assistsByMode[mode];
  else assistsByMode[mode] = a;
  saveValue('apex.assists', assistsByMode);
  fillSetup();
};
$('setup-assists-reset').onclick = () => {
  delete assistsByMode[mode];
  saveValue('apex.assists', assistsByMode);
  fillSetup();
};

function startFieldRace() {
  leaveDrag();
  leaveFreeRoam();
  endDaily();
  careerScored = false;
  $('r-career').hidden = true;
  if (!worker) return;
  if (onlineRace) endOnlineRace();
  leaveEndless();
  clearTimeout(lightsTimer);
  lightsTimer = 0;
  finished = false;
  paused = false;
  racing = true;
  governor.reset();
  raceOn = true;
  raceState = null;
  standings = null;
  lightsShown = -1;
  racePhase = 0;
  raceMsg = '';
  lastLap = 0;
  traces.restart();
  replays.clear();
  laps = [];
  steer = 0;
  LAPS = plannedLaps(raceSetup);
  txt('hud-laps', `/${LAPS}`);
  if (settings.sound) void audio.start();
  game?.set_ghost(EMPTY);
  const seed = (Math.random() * 0x7fffffff) >>> 0;
  const known = learned.get(learnedKey());
  worker.postMessage({
    type: 'start', wetness: wetness(), mode, vehicle, track: trackJson, assists: assistsJson(),
    race: raceConfig(raceSetup, seed, known),
  });
  const label = mode.toUpperCase();
  txt('hud-mode', `${label} MODE`);
  $('p-mode').textContent = label;
  showAssistChips();
  txt('hud-delta', '');
  const field = hasField(raceSetup.format);
  $('hud-pos-box').hidden = !field;
  $('hud-order').hidden = !field;
  $('hud-drift').hidden = raceSetup.format !== 'drift';
  $('hud-cond').hidden = false;
  $('hud-fuel-row').hidden = raceSetup.format !== 'endurance';
  if (known) flash(raceIntro(), 3000);
  else flash('THE FIELD IS LEARNING THE TRACK…', 4000);
  show('hud');
}

/// Back from a race to driving alone.
function leaveFieldRace() {
  clearTimeout(lightsTimer);
  lightsTimer = 0;
  if (!raceOn && $('hud-pos-box').hidden) return;
  raceOn = false;
  raceState = null;
  $('hud-pos-box').hidden = true;
  $('hud-drift').hidden = true;
  $('hud-cond').hidden = true;
  $('hud-lights').hidden = true;
  if (!onlineRace) $('hud-order').hidden = true;
  game?.set_others(EMPTY);
  rivalDots?.replaceChildren();
}

const fmtGap = (g: number) => (g < 0 ? '' : g < 60 ? `${g.toFixed(1)}` : fmtTime(g));

let raceHudTick = 0;
function updateRaceHud(r: Float32Array) {
  const phase = r[R.phase];
  // Start lights: one more lit each second, then all out for GO.
  const lights = $('hud-lights');
  if (phase === PHASE.countdown) {
    const lit = Math.max(0, Math.min(5, Math.floor(5 - r[R.countdown] + 1)));
    if (lit !== lightsShown) {
      clearTimeout(lightsTimer);
      lightsTimer = 0;
      lightsShown = lit;
      lights.hidden = false;
      lights.classList.remove('go');
      all('i', lights).forEach((el, i) => el.classList.toggle('on', i < lit));
    }
  } else if (racePhase === PHASE.countdown && phase === PHASE.green) {
    lights.classList.add('go');
    all('i', lights).forEach((el) => el.classList.remove('on'));
    clearTimeout(lightsTimer);
    lightsTimer = window.setTimeout(() => { lightsTimer = 0; lights.hidden = true; }, 900);
  }
  if (phase === PHASE.finished && racePhase !== PHASE.finished && racing) finishRace();
  racePhase = phase;

  if (hasField(raceSetup.format)) {
    txt('hud-pos', String(r[R.position] | 0));
    txt('hud-of', `/${r[R.inRace] | 0}`);
    const ahead = fmtGap(r[R.ahead]);
    const behind = fmtGap(r[R.behind]);
    txt('hud-gaps', [ahead && `▲ ${ahead}`, behind && `▼ ${behind}`].filter(Boolean).join('  '));
  }
  if (raceSetup.format === 'drift') {
    txt('hud-drift-score', Math.round(r[R.driftScore]).toLocaleString('en-US'));
    const chain = r[R.chain];
    txt('hud-drift-chain', chain > 0 ? `+${Math.round(chain)} x${r[R.multiplier].toFixed(1)}` : '');
  }
  if (++raceHudTick % 6) return;
  // Car condition.
  const heat = r[R.heat] > 0.5;
  txt('hud-tyre-label', heat ? 'TYRES' : 'TYRE WEAR');
  all('#hud-tyre-cond i').forEach((el, i) => {
    const t = r[R.tyres + i * 3];
    const w = r[R.tyres + i * 3 + 1];
    el.className = tyreClass(t, w, heat);
    el.title = heat ? `${Math.round(t)} °C · ${Math.round(w * 100)}% worn` : `${Math.round(w * 100)}% worn`;
  });
  const dmg = Math.min(1, (r[R.damage] + r[R.damage + 1] + r[R.damage + 2] + r[R.damage + 3]) / 2);
  const bar = $('hud-damage');
  (bar.firstElementChild as HTMLElement).style.width = `${Math.round(dmg * 100)}%`;
  bar.classList.toggle('bad', dmg > 0.5);
  if (raceSetup.format === 'endurance') {
    const fuel = r[R.fuel];
    const perLap = r[R.fuelLap];
    const lapsLeft = perLap > 0 ? fuel / perLap : 0;
    const el = $('hud-fuel-left');
    el.textContent = `${lapsLeft.toFixed(1)} LAPS`;
    el.title = `${fuel.toFixed(2)} L in the tank`;
    el.className = lapsLeft < 1.2 ? 'strong warn' : 'strong';
    if (r[R.service] > 0) {
      flash(`IN THE PITS · ${r[R.service].toFixed(1)} S`, 300);
    } else if (state && state[S.lap] >= 1 && state[S.lap] <= LAPS) {
      // Guide the car into the box when it needs fuel, tyres or repairs (decided as the AI does).
      const left = LAPS - state[S.lap] + 1;
      let worn = 0;
      for (let i = 0; i < 4; i++) worn = Math.max(worn, r[R.tyres + i * 3 + 1]);
      const need = lapsLeft < Math.min(left, 1.3) || (worn > 0.6 && left > 1) || dmg > 0.5;
      const box = r[R.box];
      if (need && box > -2 && box < 150) {
        const side = r[R.boxSide] < -0.8 ? 'RIGHT' : r[R.boxSide] > 0.8 ? 'LEFT' : '';
        const speed = Math.abs(state[S.speed]);
        flash(box < 4 ? (speed > 2 ? 'BRAKE! STOP IN THE BOX' : 'STOP') : `PIT BOX ${Math.round(box)} M${side ? ` · KEEP ${side}` : ''}`, 300);
      } else if (need && box >= 150 && box < 400) {
        flash('BOX THIS LAP', 300);
      }
    }
  }
  if (standings) {
    fillRaceOrder(standings);
    const m = standings.message ?? '';
    if (m && m !== raceMsg) flash(m, 2000);
    raceMsg = m;
  }
}

function fillRaceOrder(st: Standings) {
  const list = $('hud-order');
  // Only the cars around you on a small screen; all of them otherwise.
  const me = st.cars.findIndex((c) => c.player);
  const room = innerHeight < 560 ? 2 : 6;
  const from = Math.max(0, Math.min(me - room, st.cars.length - (2 * room + 1)));
  const shown = st.cars.slice(from, from + 2 * room + 1);
  list.replaceChildren(...shown.map((c) => {
    const item = el('li', `${c.player ? 'me' : ''}${c.out !== null ? ' out' : ''}`);
    const status = c.out !== null ? 'OUT' : c.finish !== null ? fmtTime(c.finish) : c.stops > 0 ? `${c.stops} STOP${c.stops > 1 ? 'S' : ''}` : '';
    item.append(el('span', '', String(c.position)), el('span', '', c.name), el('span', 'gap', status));
    return item;
  }));
}

function fillRaceResults() {
  const st = standings;
  if (!st) return;
  const me = st.cars.find((c) => c.player);
  const f = FORMATS[st.format].name;
  if (st.format === 'drift') {
    $('r-mode').textContent = `${f} · ${mode.toUpperCase()}`;
  } else if (me?.out !== null && me?.out !== undefined) {
    $('r-mode').textContent = `${f} · ELIMINATED ON LAP ${me.out} · ${ordinal(me.position)}`;
  } else {
    $('r-mode').textContent = `${f} · ${me ? `${ordinal(me.position)} OF ${st.cars.length}` : ''} · ${mode.toUpperCase()}`;
  }
  const list = $('r-standings');
  list.hidden = st.format === 'drift';
  const winner = st.cars[0]?.finish ?? null;
  list.replaceChildren(...st.cars.map((c) => {
    const item = el('li', c.player ? 'me' : '');
    let result: string;
    if (c.out !== null) result = `OUT · LAP ${c.out}`;
    else if (c.finish !== null) result = winner !== null && c.position > 1 ? `+${(c.finish - winner).toFixed(2)}` : fmtTime(c.finish);
    else if (c.projected !== null && c.laps >= 1) result = `~${fmtTime(c.projected)}`;
    else result = st.finished ? 'DNF' : `${c.laps} LAP${c.laps === 1 ? '' : 'S'}`;
    const sub = el('span', 'sub', `BEST ${c.best ? fmtTime(c.best) : '-'}${c.stops ? ` · ${c.stops} STOP${c.stops > 1 ? 'S' : ''}` : ''}`);
    const name = el('span', 'stack-0');
    name.append(el('span', '', c.name), sub);
    item.append(el('span', '', String(c.position)), name, el('span', '', result));
    return item;
  }));
  if (st.format === 'drift') {
    $('r-total').textContent = `${Math.round(st.drift.score).toLocaleString('en-US')} PTS`;
    $('r-total').previousElementSibling!.textContent = 'SCORE';
  } else {
    $('r-total').textContent = me?.finish != null ? fmtTime(me.finish) : '-';
    $('r-total').previousElementSibling!.textContent = 'RACE TIME';
  }
  $('r-laps').hidden = laps.length === 0;
  if (careerEvent && st.finished && !careerScored) scoreCareer(careerEvent, me ?? null);
}

function togglePause() {
  if (!racing || finished) return;
  paused = !paused;
  touch.release();
  // An online race can't be paused: the menu opens and the car brakes, but the clock keeps running.
  if (!onlineRace) worker?.postMessage({ type: 'pause', paused });
  if (paused) {
    closeDrawers(false);
    fillPause();
    show('pause');
    if (firstDrive) {
      firstDrive = false;
      hideFirstDriveHints();
      showWelcome();
    }
  } else {
    show('hud');
  }
}

function leaveFreeRoam() {
  freeRoam = false;
  firstDrive = false;
  hideFirstDriveHints();
  $('proof').hidden = true;
  $('hud-bench').hidden = true;
}

// ---------- Drag strip: a christmas tree, two lanes, and a timeslip (drag.ts) ----------

interface DragSetup { distance: Distance; opp: 'stock' | 'build' | 'best' | 'friend' }
let dragSetup: DragSetup = loadObject('apex.dragsetup', { distance: 'quarter', opp: 'stock' } as DragSetup);
/// A friend's run from a link, to race (this visit only).
let dragFriend: DragRun | null = null;
/// The computer driver's runs, by car file, mode and distance (they take a moment to work out).
const robotRuns = new Map<string, Promise<DragRun>>();

interface DragLive {
  distance: Distance;
  opp: DragRun | null;
  /// Draw the opponent as a solid car (the computer) rather than a ghost.
  solid: boolean;
  /// The new session is running (states before its ready message are the old one's).
  ready: boolean;
  /// Sim time the tree started, and its random hold before the ambers.
  treeT: number | null;
  hold: number;
  /// The car's place on the line: position, and its pose for placing the other lane's car.
  base: Float32Array | null;
  /// Holding the brake on the line (else the throttle on green launches).
  armed: boolean;
  /// Released from the line (s after green), and whether that was before the green.
  released: number | null;
  jumped: boolean;
  path: Path;
  mine: Slip | null;
  theirs: Slip | null;
  doneAt: number | null;
  /// This run became your best (and your ghost).
  newBest: boolean;
}
let drag: DragLive | null = null;

const dragLen = () => LENGTH[drag?.distance ?? dragSetup.distance];
const kmhText = (kmh: number | null) => (kmh === null ? '-' : settings.mph ? `${(kmh * 0.621371).toFixed(1)} MPH` : `${kmh.toFixed(1)} KM/H`);
/// A speed for the slip's table (the unit is in the row's label).
const speedNum = (kmh: number | null) => (kmh === null ? '-' : (settings.mph ? kmh * 0.621371 : kmh).toFixed(1));
const dragBestKey = (d: Distance) => `apex.drag.${buildId}.${mode}.${d}`;
const dragBest = (d: Distance): DragRun | null => readRun(loadObject<Record<string, unknown>>(dragBestKey(d), {}));

function robotRun(text: string, carName: string, d: Distance): Promise<DragRun> {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  const key = `${h >>> 0}|${text.length}|${mode}|${d}`;
  let p = lruGet(robotRuns, key);
  if (!p) {
    p = garageCall('drag', text, `${mode}|${LENGTH[d] + 30}`).then((j) => ({
      name: 'COMPUTER', car: carName, mode, distance: d, lead: 0, path: pathOf(JSON.parse(j) as number[]),
    }));
    p.catch(() => robotRuns.delete(key));
    lruSet(robotRuns, key, p);
  }
  return p;
}

function openDrag() {
  $('dg-mode').textContent = `${mode.toUpperCase()} MODE`;
  $('dg-msg').hidden = true;
  fillDragSetup();
  show('drag');
}

function fillDragSetup() {
  const d = dragSetup.distance;
  for (const b of all('.dg-dist')) b.setAttribute('aria-checked', String(b.dataset.dist === d));
  const best = dragBest(d);
  const car = garage.fittedCar();
  $('dg-best-what').textContent = best ? `Your ghost: ${fmtS(runSlip(best).et)} s.` : 'No run yet in this build and mode: set one first.';
  $('dg-friend-what').textContent = dragFriend
    ? `${dragFriend.name}'s run in the ${dragFriend.car || 'their car'}: ${fmtS(runSlip(dragFriend).et)} s over ${dragFriend.distance === 'quarter' ? '1/4' : '1/8'} mile.`
    : "Open a friend's drag link to race their run.";
  $('dg-stock-what').textContent = car ? `The computer drives a stock ${shortName(car.name)}.` : 'The computer drives the stock version of your car.';
  for (const b of all<HTMLButtonElement>('.dg-opp')) {
    const o = b.dataset.opp;
    b.disabled = (o === 'best' && !best) || (o === 'friend' && !dragFriend);
    if (b.disabled && dragSetup.opp === o) dragSetup.opp = 'stock';
  }
  for (const b of all('.dg-opp')) b.setAttribute('aria-checked', String(b.dataset.opp === dragSetup.opp));
  $<HTMLButtonElement>('dg-share').disabled = !best;
  void fillRobot();
}

/// What the robot driver gets out of the stock car and your build, next to the real car's published figure.
async function fillRobot() {
  const car = garage.fittedCar();
  const out = $('dg-robot-text');
  if (!car) { out.textContent = ''; return; }
  const d = dragSetup.distance;
  const name = shortName(car.name);
  try {
    const stock = runSlip(await robotRun(car.text, name, d));
    const parts = [`Stock ${name}: ${fmtS(stock.et)} s at ${kmhText(stock.trapKmh)}`];
    if (!car.stock && vehicle) {
      const mine = runSlip(await robotRun(vehicle, name, d));
      const gain = (stock.et ?? 0) - (mine.et ?? 0);
      parts.push(`your build: ${fmtS(mine.et)} s at ${kmhText(mine.trapKmh)} (${gain >= 0 ? `${gain.toFixed(2)} s quicker` : `${(-gain).toFixed(2)} s slower`})`);
    }
    const real = d === 'quarter' ? figuresOf(car.text).find((f) => f.metric === 'quarter_mile_s') : undefined;
    if (real) parts.push(`the real car's published quarter mile: ${real.v} s`);
    out.textContent = `${parts.join(' · ')}. ${mode === 'realistic' ? '' : `In ${mode.toUpperCase()} mode.`}`;
  } catch (e) {
    out.textContent = `The robot couldn't run this car: ${e instanceof Error ? e.message : e}`;
  }
}

for (const b of all('.dg-dist')) b.addEventListener('click', () => { dragSetup.distance = b.dataset.dist as Distance; saveValue('apex.dragsetup', dragSetup); fillDragSetup(); });
for (const b of all('.dg-opp')) b.addEventListener('click', () => { dragSetup.opp = b.dataset.opp as DragSetup['opp']; saveValue('apex.dragsetup', dragSetup); fillDragSetup(); });
$('play-drag').onclick = openDrag;
$('dg-start').onclick = () => void startDrag();
$('dg-again').onclick = () => void startDrag();
$('dg-slip-menu').onclick = () => { quit(); openDrag(); };
$('dg-share').onclick = () => void shareDrag(dragBest(dragSetup.distance), $('dg-msg'));
$('dg-slip-share').onclick = () => void shareDrag(dragBest(drag?.distance ?? dragSetup.distance), $('dg-slip-note'));

async function shareDrag(run: DragRun | null, msg: HTMLElement) {
  if (!run) return;
  const named = { ...run, name: (loadString('apex.nick', '') || 'A FRIEND').toUpperCase() };
  const link = `${location.origin}${location.pathname}#drag=${encodeRun(named)}`;
  msg.hidden = false;
  try {
    await navigator.clipboard.writeText(link);
    msg.textContent = `LINK TO YOUR ${fmtS(runSlip(run).et)} S RUN COPIED. WHOEVER OPENS IT RACES YOUR GHOST.`;
  } catch {
    msg.textContent = link;
  }
}

/// Opened from a friend's drag link: their run is ready to race.
function takeDragLink() {
  const code = location.hash.match(/^#drag=([A-Za-z0-9_-]+)$/)?.[1];
  history.replaceState(null, '', location.pathname + location.search);
  const run = code ? decodeRun(code) : null;
  if (!run) { flash('THAT DRAG LINK IS DAMAGED', 2500); return; }
  dragFriend = run;
  dragSetup = { distance: run.distance, opp: 'friend' };
  openDrag();
  $('dg-msg').hidden = false;
  $('dg-msg').textContent = `${run.name} CHALLENGES YOU: ${fmtS(runSlip(run).et)} S IN THE ${run.car.toUpperCase() || 'THEIR CAR'}${run.mode !== mode ? ` (${run.mode.toUpperCase()} MODE)` : ''}.`;
}

async function startDrag() {
  if (!worker) return;
  const d = dragSetup.distance;
  let opp: DragRun | null = null;
  const car = garage.fittedCar();
  try {
    if (dragSetup.opp === 'stock' && car) opp = await robotRun(car.text, shortName(car.name), d);
    else if (dragSetup.opp === 'build') opp = await robotRun(vehicle, shortName(car?.name ?? ''), d);
    else if (dragSetup.opp === 'best') opp = dragBest(d);
    else if (dragSetup.opp === 'friend' && dragFriend?.distance === d) opp = dragFriend;
  } catch (e) {
    console.warn('no computer opponent:', e);
  }
  const solid = dragSetup.opp === 'stock' || dragSetup.opp === 'build';
  // The computer reacts like a quick human.
  if (opp && solid) opp = { ...opp, lead: aiReaction(Math.random()) };
  if (racing) quit();
  endCareer();
  endDaily();
  leaveEndless();
  leaveFieldRace();
  leaveFreeRoam();
  drag = { distance: d, opp, solid, ready: false, treeT: null, hold: 0.4 + Math.random() * 1.2, base: null, armed: false, released: null, jumped: false, path: [], mine: null, theirs: null, doneAt: null, newBest: false };
  try { game?.set_track(JSON.stringify(DRAG_STRIP)); } catch (e) { console.warn(e); }
  game?.clear_other_cars();
  otherCarsKey = 'drag';
  if (opp && solid) {
    try { game?.set_other_car(0, dragSetup.opp === 'stock' ? car?.text ?? '' : vehicle, ''); } catch (e) { console.warn(e); }
  }
  LAPS = FREE_ROAM_LAPS;
  finished = false;
  paused = false;
  racing = true;
  governor.reset();
  lastLap = 0;
  traces.restart();
  replays.clear();
  steer = 0;
  if (settings.sound) void audio.start();
  game?.set_ghost(EMPTY);
  worker.postMessage({ type: 'start', wetness: 0, mode, vehicle, track: JSON.stringify(DRAG_STRIP), slot: 0, assists: assistsJson() });
  txt('hud-mode', `${mode.toUpperCase()} MODE`);
  showAssistChips();
  $('hud').classList.add('drag');
  $('hud-drag').hidden = false;
  $('dg-slip').hidden = true;
  $('dg-them-row').hidden = !opp;
  $('dg-them-name').textContent = opp ? (solid ? 'CPU' : dragSetup.opp === 'best' ? 'GHOST' : opp.name.slice(0, 6)) : '';
  for (const i of all('#dg-tree i')) i.classList.remove('on');
  flash('HOLD BRAKE, REV, LET GO ON GREEN', 2500);
  show('hud');
}

function leaveDrag() {
  if (!drag) return;
  drag = null;
  $('hud').classList.remove('drag');
  $('hud-drag').hidden = true;
  $('dg-slip').hidden = true;
  game?.clear_other_cars();
  game?.set_others(EMPTY);
  game?.set_ghost(EMPTY);
  otherCarsKey = '';
  try { game?.set_track(trackJson || JSON.stringify(stockTracks[0])); } catch (e) { console.warn(e); }
}

type Controls = ReturnType<typeof readControls>;

/// On the line the car is held (clutch in, so it can rev) until it's released: by letting go of the brake if you
/// held it, else by the throttle. Releasing before the green is a red light, but the car still waits for it.
function dragControls(c: Controls): Controls {
  const g = drag;
  if (!g || g.released !== null || g.treeT === null || !state) return c;
  const since = state[S.simTime] - g.treeT - greenAt(g.hold);
  if (c.brake > 0.5) g.armed = true;
  const leaving = g.armed ? c.brake < 0.2 : c.throttle > 0.5;
  if (leaving && since < 0 && !g.jumped && treeAt(state[S.simTime] - g.treeT, g.hold) !== 'prestage') g.jumped = true;
  if (since >= 0 && (leaving || g.jumped)) {
    g.released = since;
    return c;
  }
  return { ...c, brake: 0, handbrake: 1, clutch: 1 };
}

function updateDrag(s: Float32Array) {
  const g = drag!;
  const t = s[S.simTime];
  if (!g.ready) return;
  if (!g.base) {
    g.base = s.slice(0, 7);
    g.treeT = t;
  }
  const lights = treeAt(t - g.treeT!, g.hold);
  const order = ['prestage', 'stage', 'amber1', 'amber2', 'amber3', 'green'];
  const k = order.indexOf(lights);
  for (const i of all('#dg-tree i')) {
    const l = i.dataset.l!;
    // Prestage and stage stay lit; the ambers light together as on a sportsman tree's countdown.
    const on = l === 'red' ? g.jumped : l === 'green' ? k === 5 && !g.jumped : order.indexOf(l) <= k && (l === 'prestage' || l === 'stage' || k < 5);
    i.classList.toggle('on', on);
  }
  const sinceGreen = t - g.treeT! - greenAt(g.hold);
  const d = s[0] - g.base[0];
  if (sinceGreen >= -0.5 && g.path.length === 0) g.path.push([sinceGreen, 0, 0]);
  if (g.path.length && g.mine === null && sinceGreen > g.path[g.path.length - 1][0]) g.path.push([sinceGreen, Math.max(0, d), Math.abs(s[S.speed])]);
  const len = LENGTH[g.distance];
  if (g.mine === null && d >= len) {
    const roll = timeAt(g.path, FOOT) ?? 0;
    g.mine = slipOf(g.path, roll, g.distance, g.jumped);
    g.doneAt = t;
    keepDragBest(g);
  }
  if (g.opp && g.theirs === null && sinceGreen > 0 && runAt(g.opp, sinceGreen).d >= len) g.theirs = runSlip(g.opp);
  // Status line and the two lanes' progress.
  const st = $('dg-status');
  st.textContent = g.mine ? (g.theirs || !g.opp ? 'FINISHED' : 'WAITING…')
    : sinceGreen < 0 ? (lights === 'prestage' ? 'STAGING' : g.jumped ? 'RED LIGHT' : g.armed ? 'STAGED · ON THE BRAKE' : 'STAGED')
    : g.released === null ? 'GO!' : `${(sinceGreen - (g.released ?? 0)).toFixed(2)} S`;
  const pct = (x: number) => `${Math.min(100, Math.max(0, (x / len) * 100))}%`;
  $('dg-me').style.width = pct(d);
  txt('dg-me-d', `${Math.max(0, Math.round(d))} M`);
  if (g.opp) {
    const od = sinceGreen > 0 ? runAt(g.opp, sinceGreen).d : 0;
    $('dg-them').style.width = pct(od);
    txt('dg-them-d', `${Math.round(od)} M`);
  }
  // The slip once both are through, or 8 s after you are if they never get there.
  if (g.mine && $('dg-slip').hidden && (g.theirs || !g.opp || t - g.doneAt! > 8)) showSlip(g);
}

function keepDragBest(g: DragLive) {
  if (!g.mine || g.mine.redLight || g.mine.et === null) return;
  const old = dragBest(g.distance);
  if (old && (runSlip(old).et ?? 1e9) <= g.mine.et) return;
  const car = garage.fittedCar();
  const run: DragRun = { name: 'YOU', car: car ? shortName(car.name) : '', mode, distance: g.distance, lead: 0, path: trimPath(g.path, g.distance) };
  saveValue(dragBestKey(g.distance), run);
  g.newBest = true;
}

function showSlip(g: DragLive) {
  const me = g.mine!, them = g.theirs;
  const v = verdictOf(me, them);
  $('dg-verdict').textContent = v.text;
  $('dg-verdict').className = `h2 ${v.won ? 'good' : 'warn'}`;
  $('dg-slip-them').textContent = g.opp ? (g.solid ? 'CPU' : g.opp.name.slice(0, 10)) : '';
  const unit = settings.mph ? 'MPH' : 'KM/H';
  const rows: [string, (x: Slip) => string, (x: Slip) => number | null][] = [
    ['R/T', (x) => (x.redLight ? 'RED' : fmtS(x.rt)), (x) => (x.redLight ? null : x.rt)],
    ['60 FT', (x) => fmtS(x.sixty), (x) => x.sixty],
    ['330 FT', (x) => fmtS(x.s330), (x) => x.s330],
    ['1/8 ET', (x) => fmtS(x.eighth), (x) => x.eighth],
    [`1/8 ${unit}`, (x) => speedNum(x.eighthKmh), (x) => (x.eighthKmh === null ? null : -x.eighthKmh)],
  ];
  if (g.distance === 'quarter') rows.push(
    ['1000 FT', (x) => fmtS(x.s1000), (x) => x.s1000],
    ['1/4 ET', (x) => fmtS(x.quarter), (x) => x.quarter],
  );
  rows.push([`TRAP ${unit}`, (x) => speedNum(x.trapKmh), (x) => (x.trapKmh === null ? null : -x.trapKmh)]);
  $('dg-slip-rows').replaceChildren(...rows.map(([label, f, key]) => {
    const tr = el('tr');
    const a = key(me), b = them ? key(them) : null;
    const td1 = el('td', a !== null && (b === null || a <= b) && them ? 'win' : '', f(me));
    const td2 = el('td', b !== null && (a === null || b < a) ? 'win' : '', them ? f(them) : '');
    tr.append(el('td', '', label), td1, td2);
    return tr;
  }));
  const car = garage.fittedCar();
  const real = g.distance === 'quarter' && car ? figuresOf(car.text).find((f) => f.metric === 'quarter_mile_s') : undefined;
  const notes = [];
  if (g.newBest) notes.push('NEW BEST: SAVED AS YOUR GHOST.');
  if (g.opp && g.solid) notes.push(dragSetup.opp === 'stock' ? `CPU: A STOCK ${g.opp.car.toUpperCase()}.` : 'CPU: YOUR BUILD, TEST-DRIVER LAUNCH.');
  if (real) notes.push(`THE REAL ${shortName(car!.name).toUpperCase()}'S PUBLISHED QUARTER MILE: ${real.v} S${car!.stock ? '' : ' (STOCK)'}.`);
  $('dg-slip-note').textContent = notes.join(' ');
  $<HTMLButtonElement>('dg-slip-share').disabled = !dragBest(g.distance);
  $('dg-slip').hidden = false;
}

/// The other lane: the computer's car or the ghost, alongside on the line and then down the strip.
function dragFrame() {
  const g = drag!;
  if (!g.opp || !g.base || g.treeT === null || !state) {
    game?.set_others(EMPTY);
    game?.set_ghost(EMPTY);
    return;
  }
  const since = state[S.simTime] - g.treeT - greenAt(g.hold);
  const d = since > 0 ? runAt(g.opp, since).d : 0;
  // The strip runs along +x; the player stages in the left lane, the other car in the right one.
  const lane = DRAG_STRIP.width_m * 0.45;
  const pose = [g.base[0] + d, g.base[1] - lane, g.base[2], g.base[3], g.base[4], g.base[5], g.base[6]];
  if (g.solid) {
    game?.set_others(Float32Array.from([...pose, 0.92, 0.93, 0.95]));
    game?.set_ghost(EMPTY);
  } else {
    game?.set_others(EMPTY);
    game?.set_ghost(Float32Array.from(pose));
  }
}

function quit() {
  racing = false;
  leaveFreeRoam();
  leaveDrag();
  const fromDaily = endDaily();
  paused = false;
  finished = false;
  if (endlessSeed !== null) saveValue('apex.endless.best', endlessBest);
  leaveEndless();
  leaveFieldRace();
  worker?.postMessage({ type: 'start', wetness: wetness(), mode: 'fun', vehicle, track: trackJson });
  if (onlineRace) {
    endOnlineRace();
    show('online');
    return;
  }
  if (fromDaily === 'weekly') {
    void openWeekly();
    return;
  }
  if (careerEvent || fromDaily) {
    endCareer();
    void openCareer();
    show('career');
    return;
  }
  show('play');
}

function resetCar() {
  worker?.postMessage({ type: 'reset' });
  flash(endlessSeed !== null ? 'BACK ON THE ROAD' : 'BACK ON TRACK · THIS LAP WON\'T COUNT', 2000);
}

function cycleView() {
  settings.view = (settings.view + 1) % 4;
  game?.set_view(settings.view);
  saveSettings();
  syncSettings();
  flash(['CHASE CAMERA', 'FAR CAMERA', 'BONNET CAMERA', 'COCKPIT'][settings.view], 1000);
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
  $('r-standings').hidden = true;
  $('r-total').previousElementSibling!.textContent = 'TOTAL';
  if (raceOn) {
    // The final order, once the worker has it (it keeps answering while paused).
    worker?.postMessage({ type: 'standings' });
    fillRaceResults();
  }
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
let rivalDots: SVGGElement | null = null;

/// The field on the minimap, in their paint.
function updateRaceDots(r: Float32Array) {
  if (!rivalDots || screen !== 'hud' || hudTick % 6) return;
  const k = r[R.cars] | 0;
  while (rivalDots.childElementCount < k) {
    const c = document.createElementNS(SVG, 'circle');
    c.setAttribute('r', '3.5');
    rivalDots.append(c);
  }
  while (rivalDots.childElementCount > k) rivalDots.lastElementChild!.remove();
  for (let j = 0; j < k; j++) {
    const o = R.first + j * R.stride;
    const [x, y] = mapTransform(r[o], r[o + 1]);
    const c = rivalDots.children[j] as SVGCircleElement;
    c.setAttribute('cx', x.toFixed(1));
    c.setAttribute('cy', y.toFixed(1));
    c.setAttribute('fill', `rgb(${r[o + 7] * 255 | 0},${r[o + 8] * 255 | 0},${r[o + 9] * 255 | 0})`);
  }
}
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
      rivalDots = document.createElementNS(SVG, 'g');
      svg.append(rivalDots);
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
  txt('hud-rpm-text', `${Math.round(rpm / 50) * 50} RPM`);

  if (freeRoam) updateBench(s);
  if (drag) updateDrag(s);
  if (endlessSeed !== null) {
    updateEndlessHud(s);
  } else {
  // Lap and times.
  txt('hud-lap', lap > 0 ? String(Math.min(lap, LAPS)) : '-');
  txt('hud-time', lap > 0 ? fmtTime(s[S.lapTime]) : '0:00.00');
  txt('hud-best', `BEST ${s[S.best] > 0 ? fmtTime(s[S.best]) : '-'}`);
  if (lap > 0) traces.push(s[S.simTime], s[S.speed], s[S.throttle], s[S.brake], s[S.gear]);
  if (lap !== lastLap) {
    if (lastLap > 0) traces.endLap(lastLap, Math.abs(s[S.last]), s[S.last] > 0);
    if (!$('telemetry').hidden) drawTraces('tele');
    if (lastLap > 0 && s[S.last] > 0) {
      const best = s[S.best];
      const last = s[S.last];
      const d = $('hud-delta');
      const newGhost = !raceOn && ghost.lapFinished(last, Math.abs(last - best) < 1e-3);
      if (Math.abs(last - best) < 1e-3) {
        d.textContent = newGhost ? `NEW GHOST ${fmtTime(last)}` : lastLap === 1 ? `LAP ${fmtTime(last)}` : `NEW BEST ${fmtTime(last)}`;
        d.className = 'good small';
      } else {
        d.textContent = `+${(last - best).toFixed(2)} VS BEST`;
        d.className = 'warn small';
      }
    } else if (lastLap > 0) {
      if (!raceOn) ghost.lapFinished(s[S.last], false);
      txt('hud-delta', 'LAP NOT COUNTED');
      $('hud-delta').className = 'warn small';
    }
    if (lastLap === 0 && lap === 1 && !raceOn && !drag) flash('CLOCK RUNNING', 1200);
    if (raceOn && lap > 1 && lap === LAPS && LAPS > 1) flash('FINAL LAP', 1500);
    lastLap = lap;
    if (racing && lap > LAPS && !raceOn) {
      if (onlineRace) flash('FINISHED! WAITING FOR THE OTHERS', 4000);
      else if (dailyRun) finishDaily();
      else finishRace();
    }
  }
  $('hud-offtrack').hidden = !(lap > 0 && s[S.valid] < 0.5);
  if (raceOn && raceState) {
    if (raceState[R.laps] > 0 && raceState[R.laps] !== LAPS) {
      LAPS = raceState[R.laps];
      txt('hud-laps', `/${LAPS}`);
    }
    updateRaceHud(raceState);
  }
  }

  // Every few frames is plenty for the rest.
  if (++hudTick % 6) return;
  const l100 = s[S.l100];
  txt('hud-fuel', l100 > 0 && l100 < 200 ? `${l100.toFixed(1)} L/100` : '-');
  tyreEls.forEach((el, i) => {
    const g = s[S.grip + i];
    el.className = g > 1.0 ? 'over' : g > 0.8 ? 'hi' : '';
  });
  if (!$('hud-assists').hidden) {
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
  if (now > proofUntil) $('proof').hidden = true;
}

function fillPause() {
  if (!state) return;
  const s = state;
  $('p-biomes-row').hidden = endlessSeed === null;
  if (endlessSeed !== null) {
    $('p-lap').textContent = `${(Math.max(0, s[S.road]) / 1000).toFixed(2)} KM`;
    $('p-best').textContent = `${(endlessBest / 1000).toFixed(1)} KM`;
    const kinds = new Set(endlessTrail).size;
    $('p-biomes').textContent = `${endlessTrail.length} crossed · ${kinds} of 7 kinds`;
  } else {
    $('p-lap').textContent = s[S.lap] > 0 ? (freeRoam ? String(s[S.lap]) : `${Math.min(s[S.lap], LAPS)} / ${LAPS}`) : '-';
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
  $('r-laps').hidden = false;
  drawTraces('r-tele');
  if (raceOn) fillRaceResults();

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
  closeDrawers(false);
  if (!open) return;
  d.hidden = false;
  if (name === 'look') fillLook();
  if (name === 'telemetry') {
    drawTraces('tele');
    worker?.postMessage({ type: 'telemetry' });
    teleTimer = window.setInterval(() => worker?.postMessage({ type: 'telemetry' }), 250);
  }
  pushDialog(d, name === 'look' ? $('look-close') : $('tele-close'));
}

function closeDrawers(restoreFocus = true) {
  const lookWasOpen = !$('look').hidden;
  const teleWasOpen = !$('telemetry').hidden;
  $('look').hidden = true;
  $('telemetry').hidden = true;
  clearInterval(teleTimer);
  if (lookWasOpen) popDialog($('look'), restoreFocus);
  if (teleWasOpen) popDialog($('telemetry'), restoreFocus);
}

$('look-close').onclick = () => closeDrawers(true);
$('tele-close').onclick = () => closeDrawers(true);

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
    saveValue('apex.style', game.style_json());
  } catch (e) {
    console.warn('style rejected', e);
  }
}

function fillLook() {
  if (!game) return;
  style = JSON.parse(game.style_json());
  const presets = Game.preset_names();
  $('look-presets').replaceChildren(...presets.map((name) => {
    const b = el('button', 'chip-btn', name === 'nightrun' ? 'NIGHT RUN' : name.toUpperCase()) as HTMLButtonElement;
    b.setAttribute('aria-pressed', String(String(style.name).replace(/\s/g, '').toLowerCase() === name));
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
  txt('hud-unit', settings.mph ? 'MPH' : 'KM/H');
  $('fps').hidden = !settings.fps;
  $('touch').hidden = !settings.touch;
  $('set-tsteer-row').hidden = !settings.touch;
  for (const b of all('[data-tsteer]')) b.setAttribute('aria-checked', String(b.dataset.tsteer === settings.touchSteer));
  $<HTMLInputElement>('set-sound').checked = settings.sound;
  $<HTMLInputElement>('set-ghost').checked = settings.ghost;
  $<HTMLInputElement>('set-line').checked = settings.line;
  $<HTMLInputElement>('set-share').checked = settings.shareGhosts;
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
  for (const b of all('[data-quality]')) b.setAttribute('aria-checked', String(b.dataset.quality === settings.quality));
  for (const b of all('[data-traffic]')) b.setAttribute('aria-checked', String(Number(b.dataset.traffic) === settings.traffic));
  $<HTMLInputElement>('set-volume').value = String(settings.volume);
  $<HTMLInputElement>('set-music').value = String(settings.music);
  audio.setVolume(settings.volume);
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
// Browsers only allow sound after a click or key press, so turning it on is a good moment to start it.
$('set-sound').addEventListener('change', () => {
  if (settings.sound) void audio.start();
});
$('clear-ghost').onclick = () => {
  ghost.use(buildId, mode, trackKey);
  ghost.clear();
  $('clear-ghost').textContent = 'GHOST CLEARED';
};
for (const [id, key] of [['set-mph', 'mph'], ['set-fps', 'fps'], ['set-touch', 'touch'], ['set-sound', 'sound'], ['set-ghost', 'ghost'], ['set-line', 'line'], ['set-share', 'shareGhosts']] as const) {
  $<HTMLInputElement>(id).onchange = (e) => {
    settings[key] = (e.target as HTMLInputElement).checked;
    saveSettings();
    syncSettings();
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
$('export-ghost').onclick = () => {
  ghost.use(buildId, mode, trackKey);
  const f = ghost.exportFile({ name: loadString('apex.nick', '') || 'DRIVER', build: buildId, mode, track: trackJson });
  if (!f) { $('export-ghost').textContent = 'NO GHOST YET ON THIS TRACK'; return; }
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([JSON.stringify(f)], { type: 'application/json' }));
  a.download = `apex-ghost-${mode}-${fmtTime(f.time).replace(/[:.]/g, '-')}.json`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
};
$('import-ghost').onclick = () => $('ghost-file').click();
$<HTMLInputElement>('ghost-file').onchange = async (e) => {
  const input = e.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  try {
    const f = JSON.parse(await file.text()) as GhostFile;
    if (f.apexGhost !== 1) throw new Error('not a ghost file');
    await raceGhost({ ...f, name: String(f.name ?? 'GHOST').slice(0, 16) });
  } catch {
    $('import-ghost').textContent = "THAT FILE ISN'T A GHOST";
  }
};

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
    if (to === 'setup' && screen === 'play') pickEndless(false);
    if (to === 'garage') { garage.mode = mode; garage.open(); showGarageTab('', false); }
    if (to === 'hub') openHub();
    if (to === 'career') void openCareer();
    if (to === 'title' || to === 'play' || to === 'setup') endCareer();
    show(to);
  });
}
for (const b of all('[data-action]')) {
  b.addEventListener('click', () => {
    switch (b.dataset.action) {
      case 'resume': togglePause(); break;
      case 'restart': if (drag) void startDrag(); else if (dailyRun) void startEvent(dailyRun.c); else if (endlessSeed !== null) startEndless(); else startRace(freeRoam); break;
      case 'quit': quit(); break;
      case 'look': toggleDrawer('look'); break;
      case 'replay': openViewer(); break;
      case 'photo': openPhoto(screen === 'replay' ? 'replay' : 'pause'); break;
      case 'telemetry': toggleDrawer('telemetry'); break;
    }
  });
}
for (const c of all('.mode-card[data-mode]')) c.addEventListener('click', () => setMode(c.dataset.mode!));
$('start').onclick = start;
$('free-roam').onclick = () => { pickEndless(false); startRace(true); };
$('play-quick').onclick = () => { pickEndless(false); startRace(); };
$('play-endless').onclick = () => { pickEndless(true); startEndless(); };
$('play-daily').onclick = async () => {
  const c = await loadDaily();
  if (c) void startEvent(c);
  else { void openCareer(); show('career'); }
};
$('setup-more-btn').onclick = () => {
  const box = $('setup-more');
  box.hidden = !box.hidden;
  $('setup-more-btn').setAttribute('aria-expanded', String(!box.hidden));
  $('setup-more-hint').textContent = box.hidden ? 'START · WEATHER · ASSISTS ▾' : 'HIDE ▴';
};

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
$('g-fit').onclick = () => void garage.fit();
$('g-stock').onclick = () => garage.stock();
const fileInput = $<HTMLInputElement>('g-file');
$('g-import').onclick = () => fileInput.click();
fileInput.onchange = () => {
  if (fileInput.files?.length) void garage.import(fileInput.files);
  fileInput.value = '';
};
// Bring your own AI: the prompt for any AI tool, and its answer pasted back (see byo.ts).
const byoMsg = (t: string) => { $('g-byo-msg').textContent = t; };
let kitText: Promise<[string, string]> | null = null;
$('g-prompt').onclick = async () => {
  try {
    kitText ??= Promise.all(['kit/AI-INSTRUCTIONS.md', 'kit/RANGES.md'].map(async (f) => {
      const r = await fetch(f);
      if (!r.ok) throw new Error(`${f}: ${r.status}`);
      return r.text();
    })) as Promise<[string, string]>;
    const [instructions, ranges] = await kitText;
    const prompt = aiPrompt(instructions, ranges, garage.promptCar(), $<HTMLInputElement>('g-ask').value);
    await navigator.clipboard.writeText(prompt);
    byoMsg('Prompt copied. Paste it into any AI, then paste its answer below.');
  } catch (e) {
    kitText = null;
    byoMsg(`Couldn't copy the prompt (${e instanceof Error ? e.message : e}). The PART KIT has the same instructions.`);
  }
};
$('g-check').onclick = async () => {
  const box = $<HTMLTextAreaElement>('g-paste');
  const text = extractPart(box.value);
  if (!text) return byoMsg("There's no part file in that answer. Paste the whole reply, with its JSON block.");
  byoMsg('');
  if (await garage.check([{ name: 'Pasted part', text }])) box.value = '';
};
$('pause-btn').onclick = togglePause;
$('film-btn').onclick = () => toggleCinema();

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
const currentId = () => loadString('apex.track', '');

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
  saveValue('apex.track', t.id);
  try { game?.set_track(JSON.stringify(t)); } catch (e) { console.warn('could not draw this track:', e); }
  $('setup-track').textContent = t.name.toUpperCase();
  $('setup-track-line').textContent = stock
    ? 'About 1.1 km, 11 m wide, kerbs on every tight corner. Asphalt, kerbs and grass each grip differently.'
    : isStock(t) && t.description
      ? `${(r.length_m / 1000).toFixed(2)} km, ${t.width_m} m wide. ${t.description}`
      : `${(r.length_m / 1000).toFixed(2)} km, ${t.width_m} m wide, ${t.control_points.length} corners. Your track: kerbs go on the tight corners.`;
  if (!racing) worker?.postMessage({ type: 'start', wetness: wetness(), mode: 'fun', vehicle, track: trackJson });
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
    b.setAttribute('aria-checked', String(t === editing));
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
/// Our car's slide after a server push (see netcode.ts).
let nudge = new Nudge();
/// Times in a row we've tried to get back into a room that dropped.
let rejoinTries = 0;
/// The room being rejoined (its public/class settings).
let lastRoom: RoomState | null = null;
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

let onlineCountTimer = 0;
let onlineGoTimer = 0;

function clearOnlineTimers() {
  clearTimeout(onlineCountTimer);
  clearTimeout(onlineGoTimer);
  onlineCountTimer = onlineGoTimer = 0;
}

function openOnline() {
  const code = location.hash.match(/^#room=([A-Za-z0-9]{4,12})$/)?.[1];
  if (code) $<HTMLInputElement>('o-code').value = code.toUpperCase();
  $<HTMLInputElement>('o-name').value = loadString('apex.nick', '');
  if (!serverUrl()) setOnlineStatus('Online racing is not switched on for this copy of the game yet (no server is set up).', true);
  for (const id of ['o-match', 'o-create', 'o-join-btn', 'o-refresh']) $<HTMLButtonElement>(id).disabled = !serverUrl();
  fillLobby();
  if (serverUrl()) {
    void fillPublicRooms();
    myRating().then(showRating).catch(() => { /* shown as - */ });
  }
}

async function createRoom(makePublic: boolean) {
  const cap = $<HTMLSelectElement>('o-class-new').value;
  if (cap) {
    // Opening a room your own car isn't allowed in would leave you watching: say so first.
    const mine = await garage.fittedClass();
    const order = CLASSES.map((c) => c.id);
    if (mine && order.indexOf(mine.cls) > order.indexOf(cap)) {
      setOnlineStatus(`Your car is class ${mine.cls} (${mine.pi}), faster than the class ${cap} limit. Pick a higher limit or change the car.`, true);
      return;
    }
  }
  joinRoom(newRoomCode(), makePublic, cap);
}

function joinRoom(code: string, makePublic = false, classCap = '') {
  if (!serverUrl()) return;
  const name = $<HTMLInputElement>('o-name').value.trim();
  if (!name) { setOnlineStatus('Pick a nickname first.', true); $('o-name').focus(); return; }
  saveValue('apex.nick', name);
  room?.leave();
  const r = new OnlineRoom(code.toUpperCase());
  room = r;
  const current = trackJson ? (JSON.parse(trackJson) as { name: string }).name : 'Garage Test Loop';
  r.onRoom = (s) => {
    if (rejoinTries) { rejoinTries = 0; notify('good', 'RECONNECTED', `Back in room ${r.code}.`, { key: 'server', ms: 3000 }); }
    fillLobby();
    if (s.phase === 'lobby' && screen !== 'online' && !racing) show('online');
  };
  r.onGo = (startEpoch, grid) => void goOnline(startEpoch, grid);
  r.onClock = (startEpoch) => { if (onlineRace) worker?.postMessage({ type: 'clock', startEpoch }); };
  r.onKick = (tick, k) => worker?.postMessage({ type: 'kick', tick, k });
  r.onLap = (l) => {
    if (!onlineRace) return;
    if (l.id === r.me && l.valid && settings.shareGhosts) {
      // The server counted our lap: offer its ghost to the track's board (kept if it is among the fastest).
      const top = r.ghosts[r.room?.mode ?? mode] ?? [];
      const worth = top.length < 3 || l.time < top[top.length - 1].time;
      const samples = lapRec.lapSamples(l.lap);
      if (worth && samples) r.send({ t: 'ghost', time: l.time, ghost: { samples } });
    }
    if (l.id !== r.me) flash(`${l.name.toUpperCase()} ${l.finished ? 'FINISHED' : `LAP ${l.lap}`} ${fmtTime(l.time)}`, 1800);
  };
  r.onResults = (order) => {
    lastResults = order;
    racing = false;
    worker?.postMessage({ type: 'start', wetness: wetness(), mode: 'fun', vehicle, track: trackJson });
    endOnlineRace();
    fillLobby();
    show('online');
  };
  r.onBoard = (b) => fillBoard(b);
  r.onRating = (m) => showRating(m);
  r.onGhostKept = (t) => flash(`YOUR ${fmtTime(t)} GHOST IS NOW ON THIS TRACK'S BOARD`, 2500);
  r.onSelf = (tick, x, y) => worker?.postMessage({ type: 'check', tick, x, y });
  r.onError = (msg) => setOnlineStatus(msg, true);
  r.onClose = () => {
    if (room !== r) return;
    room = null;
    const inRace = !!onlineRace;
    if (onlineRace) quit();
    fillLobby();
    // Dropped in the lobby: join the room again a few times before giving up (a race can't be picked up again).
    if (!inRace && (r.room || rejoinTries) && rejoinTries < 3 && navigator.onLine !== false) {
      rejoinTries++;
      notify('info', 'RECONNECTING…', `Lost the room. Trying again (${rejoinTries} of 3).`, { key: 'server', ms: 0 });
      const s = r.room ?? lastRoom;
      if (r.room) lastRoom = r.room;
      setTimeout(() => { if (rejoinTries && !room) joinRoom(r.code, s?.public ?? makePublic, s?.classCap ?? classCap); }, 1500 * rejoinTries);
      return;
    }
    rejoinTries = 0;
    setOnlineStatus('Disconnected from the room.', true);
    void diagnose(serverUrl()).then((t) => {
      if (!t) notify('bad', 'DISCONNECTED', inRace ? 'The race connection dropped. Join the room again from the lobby.' : 'Lost the room. Join it again from the lobby.', { key: 'server' });
    });
  };
  r.connect({ name, vehicle, look: { paint: hexToRgb(paint.paint), livery: liveryJson(paint) }, build: buildId, track: trackJson, trackName: current, mode, laps: 3, public: makePublic,
    classCap, token: account.token(), custom: customCar });
  history.replaceState(null, '', `${location.pathname}${location.search}#room=${r.code}`);
  setOnlineStatus(`Joining room ${r.code}…${customCar ? ' Your car has your own parts, so it races unrated and its laps stay off the leaderboard.' : ''}`);
}

function leaveRoom() {
  clearOnlineTimers();
  rejoinTries = 0;
  room?.leave();
  room = null;
  lastResults = [];
  history.replaceState(null, '', location.pathname + location.search);
  fillLobby();
}

/// The race starts in `inMs`: lay out the room's track, then start the physics on the dot.
async function goOnline(startEpoch: number, grid: number[]) {
  clearOnlineTimers();
  const inMs = Math.max(0, startEpoch - localEpoch());
  leaveFieldRace();
  leaveFreeRoam();
  endDaily();
  const r = room;
  if (!r?.room || !worker) return;
  const s = r.room;
  const me = s.players.find((p) => p.id === r.me);
  if (!me?.racing) { setOnlineStatus('A race started; you will join the next one.'); return; }
  onlineRace = true;
  applyConditions();
  desyncShown = false;
  lapRec.reset();
  finished = false;
  paused = false;
  racing = false;
  LAPS = s.laps;
  lastLap = 0;
  traces.restart();
  replays.clear();
  laps = [];
  steer = 0;
  try { game?.set_track(s.track || JSON.stringify(stockTracks[0])); } catch (e) { console.warn(e); }
  mode = s.mode;
  txt('hud-laps', `/${LAPS}`);
  txt('hud-mode', `${mode.toUpperCase()} MODE · ONLINE`);
  $('hud-assists').hidden = mode !== 'fun';
  txt('hud-delta', '');
  $('hud-order').hidden = false;
  show('hud');
  if (settings.sound) void audio.start();
  const t0 = performance.now();
  const validPhase = () => room === r && onlineRace && (r.room?.phase === 'countdown' || r.room?.phase === 'race');
  const count = () => {
    if (!validPhase()) return;
    const left = Math.ceil((inMs - (performance.now() - t0)) / 1000);
    if (left > 0) {
      flash(String(left), 900);
      onlineCountTimer = window.setTimeout(count, 250);
    }
  };
  count();
  onlineGoTimer = window.setTimeout(() => {
    onlineGoTimer = 0;
    if (!validPhase()) return;
    racing = true;
    governor.reset();
    const slot = Math.max(0, grid.indexOf(r.me));
    nudge = new Nudge();
    // The car starts on the server's clock, so every player's tick N happens at the same moment.
    worker!.postMessage({ type: 'start', mode: s.mode, vehicle, track: s.track, online: true, startEpoch: r.startEpoch || startEpoch, slot });
    flash('GO!', 1200);
  }, inMs);
}

function endOnlineRace() {
  clearOnlineTimers();
  onlineRace = false;
  applyConditions();
  $('hud-order').hidden = true;
  game?.set_others(EMPTY);
  // Back to the player's own track for everything else.
  try { game?.set_track(trackJson || JSON.stringify(stockTracks[0])); } catch (e) { console.warn(e); }
}

function fillOrder() {
  const list = $('hud-order');
  list.replaceChildren();
  room?.order.forEach((o, i) => {
    const item = el('li', o.id === room!.me ? 'me' : '');
    const swatch = el('i');
    const [r, g, b] = o.id === room!.me ? hexToRgb(paint.paint) : room!.paintOf(o.id);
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
  const capSel = $<HTMLSelectElement>('o-class');
  capSel.value = s.classCap ?? '';
  capSel.disabled = !r.isHost || s.phase !== 'lobby';
  const toggle = $<HTMLButtonElement>('o-public-toggle');
  toggle.textContent = s.public ? 'PUBLIC' : 'PRIVATE';
  toggle.disabled = !r.isHost || s.phase !== 'lobby';
  toggle.title = r.isHost ? 'Public rooms are listed for anyone to join.' : 'Only the host can change this.';
  const players = $('o-players');
  players.replaceChildren(...s.players.map((p, i) => li([
    `${i + 1}`,
    `${p.name.toUpperCase()}${p.id === r.me ? ' (YOU)' : ''}${p.id === s.host ? ' · HOST' : ''}${p.rating !== null ? ` · ${p.rating}` : ''}${p.cls ? ` · ${p.cls} ${p.pi}` : ''} · ${p.car}`,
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
  const watching = s.players.find((p) => p.id === r.me)?.racing === false || !onlineRace;
  $('o-watch').hidden = !(watching && (s.phase === 'race' || s.phase === 'countdown')) || onlineRace;
  fillBoard(r.board);
}

function fillBoard(b: Board) {
  const m = room?.room?.mode ?? mode;
  const list = b[m] ?? [];
  $('o-board').replaceChildren(...(list.length
    ? list.slice(0, 10).map((e, i) => li([`${i + 1}`, `${e.name.toUpperCase()} · ${e.car}${e.build === 'stock' ? '' : ' (MODIFIED)'}`, fmtTime(e.time)]))
    : [el('li', 'sub', 'No laps yet. Set the first one.')]));
  const ghosts = room?.ghosts[m] ?? [];
  $('o-ghosts-box').hidden = !ghosts.length;
  $('o-ghosts').replaceChildren(...ghosts.map((g, i) => {
    const item = el('li');
    const race = el('button', 'btn', 'RACE');
    race.onclick = () => void raceSharedGhost(i);
    item.append(el('span', '', `${i + 1}`), el('span', 'sub', `${g.name.toUpperCase()} · ${g.car}`), el('span', '', fmtTime(g.time)), race);
    return item;
  }));
}

// ---------- Ratings, public rooms and shared ghosts ----------

const lapRec = new LapRecorder();
let rating: MyRating | null = null;

function showRating(m: MyRating) {
  rating = m;
  $('o-rating').textContent = m.races ? `${m.rating} · ${m.races} RACE${m.races === 1 ? '' : 'S'}` : `${m.rating} · NEW`;
  if (m.before !== undefined && m.before !== m.rating) {
    const d = m.rating - m.before;
    setOnlineStatus(`Rating ${m.rating} (${d > 0 ? '+' : ''}${d}).`);
  }
}

let roomsAt = 0;
async function fillPublicRooms() {
  if (!serverUrl() || room) return;
  roomsAt = performance.now();
  const list = $('o-public');
  try {
    const rooms = await publicRooms();
    list.replaceChildren(...(rooms.length ? rooms.map((r) => {
      const item = el('li');
      const join = el('button', 'btn', 'JOIN') as HTMLButtonElement;
      join.disabled = r.players >= 8;
      join.onclick = () => joinRoom(r.code);
      const state = r.phase === 'lobby' ? 'WAITING' : 'RACING';
      const cap = r.classCap ? ` · CLASS ${r.classCap} AND SLOWER` : '';
      item.append(el('span', 'sub', `${r.trackName.toUpperCase()} · ${r.mode.toUpperCase()} · ${r.laps} LAPS · ~${r.rating}${cap}`), el('span', '', `${r.players}/8 ${state}`), join);
      return item;
    }) : [el('li', 'sub', 'No public rooms right now. Open one!')]));
  } catch {
    list.replaceChildren(el('li', 'sub', "Couldn't load the public rooms."));
  }
}

async function quickMatch() {
  if (!serverUrl()) return;
  setOnlineStatus('Finding a race…');
  try {
    const mine = await garage.fittedClass();
    const code = await findMatch(mode, rating?.rating ?? 1500, mine?.cls ?? '');
    if (code) joinRoom(code);
    else joinRoom(newRoomCode(), true);
  } catch {
    setOnlineStatus("Couldn't reach the game server.", true);
  }
}

/// Download one of the track's shared ghosts and race it in a time trial on that track.
async function raceSharedGhost(i: number) {
  const r = room;
  const s = r?.room;
  if (!r || !s) return;
  try {
    const g = await sharedGhost(s.trackKey, s.mode, i);
    const lap = readGhost(g);
    if (!lap) throw new Error('unreadable ghost');
    await raceGhost({ apexGhost: 1, name: g.name, build: g.build, mode: s.mode, track: s.track, time: g.time, samples: lap.samples });
  } catch (e) {
    setOnlineStatus(`Couldn't load that ghost: ${e instanceof Error ? e.message : e}`, true);
  }
}

/// A time trial against someone else's ghost, on the track it was driven on.
async function raceGhost(f: GhostFile) {
  const lap = readGhost(f);
  if (!lap) { flash('THAT GHOST FILE COULD NOT BE READ', 2500); return; }
  if (room) leaveRoom();
  let t: TrackFile | undefined;
  if (f.track) {
    try { t = JSON.parse(f.track) as TrackFile; } catch { /* checked below */ }
  } else {
    t = stockTracks[0];
  }
  if (!t || !(await useTrack(t))) { setOnlineStatus("That ghost's track could not be loaded.", true); return; }
  if (f.mode && f.mode !== mode && ['fun', 'realistic', 'sandbox'].includes(f.mode)) setMode(f.mode);
  raceSetup.format = 'time_trial';
  fillSetup();
  startRace();
  ghost.setChallenge(lap, f.name);
  flash(`RACING ${f.name.toUpperCase()}'S ${fmtTime(f.time)}`, 3000);
}

$('o-back').onclick = () => { leaveRoom(); show('title'); };
$('o-watch').onclick = startWatching;
$('o-create').onclick = () => void createRoom($<HTMLInputElement>('o-public-new').checked);
$('o-match').onclick = () => void quickMatch();
$('o-refresh').onclick = () => void fillPublicRooms();
for (const id of ['o-class', 'o-class-new']) {
  const sel = $<HTMLSelectElement>(id);
  sel.replaceChildren(new Option('ANY CAR', ''), ...CLASSES.map((c) => new Option(`${c.id} AND SLOWER`, c.id)));
}
$<HTMLSelectElement>('o-class').onchange = () => {
  const s = room?.room;
  if (!s || !room?.isHost) return;
  room.send({ t: 'setup', public: s.public, track: s.track, trackName: s.trackName, mode: s.mode, laps: s.laps, classCap: $<HTMLSelectElement>('o-class').value });
};
$('o-public-toggle').onclick = () => {
  const s = room?.room;
  if (!s || !room?.isHost) return;
  room.send({ t: 'setup', public: !s.public, track: s.track, trackName: s.trackName, mode: s.mode, laps: s.laps });
};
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

function sizeCanvas(): [number, number] {
  return viewSize;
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

/// Whether the HUD update has thrown (logged once, so a fault can't flood the console every frame).
let hudFault = false;

function loop(now: number) {
  requestAnimationFrame(loop);
  const gap = (now - lastFrame) / 1000;
  const dt = Math.min(gap, 0.1);
  lastFrame = now;

  if (worker) {
    if (isDriving()) worker.postMessage(drag ? dragControls(readControls(dt)) : readControls(dt));
    else if ((!racing || (onlineRace && paused)) && now - controlsSent > 200) {
      worker.postMessage(idleControls);
      controlsSent = now;
    }
  }
  pollPadMenus();
  feedback(now);
  if (calibration) pollCalibration();

  if (!game || contextLost || renderFault) return;
  if (viewer) {
    syncOtherCars(null);
    stepViewer(dt);
  } else if (state) {
    framesOthers = EMPTY;
    if (onlineRace && nudge.active) {
      // After a contact the server moved our car: slide the picture there instead of jumping.
      const d = nudge.step(dt);
      const shown = state.slice();
      for (let i = 0; i < 3; i++) shown[i] += d[i];
      game.set_state(shown);
    } else game.set_state(state);
    if (screen === 'hud') {
      // A fault in the HUD must never stop the picture: the frame still draws, and the fault is logged once.
      try { updateHud(state, now); } catch (e) { if (!hudFault) { hudFault = true; console.error('HUD update failed', e); } }
    }
    const driving = racing && !finished;
    const mps = Math.abs(state[S.speed]) / 3.6;
    // Tyres and the grip limit, heard and seen (drive-feel.ts). Older states without the per-wheel slide skip it.
    const feel = state.length >= 64;
    const grip = state.subarray(S.grip, S.grip + 4), slide = state.subarray(S.slide, S.slide + 4), surf = state.subarray(S.surface, S.surface + 4);
    const live = driving && !paused;
    const wantAudio = live && settings.sound;
    if (wantAudio) {
      audioOn = true;
      audio.update(state[S.rpm], state[S.throttle], true, mps, feel ? tyreVoice(grip, slide, surf, mps) : undefined);
    } else if (audioOn) {
      audioOn = false;
      audio.update(0, 0, false);
    }
    const gear = state[S.gear];
    if (wantAudio) audio.shift(shiftOf(lastGear, gear));
    lastGear = gear;
    const showFx = live && screen === 'hud' && settings.effects >= 1;
    speedLines.update(mps, Math.min(dt, 0.1), showFx, showFx && feel ? limitCue(grip, slide, surf, mps) : 0);
    game.show_racing_line(settings.line && racing && !drag);
    // Recolour the line ahead about ten times a second as your speed changes.
    if (settings.line && driving && liveLine && now - lineAt > 100) {
      lineAt = now;
      const pts = liveLine.update(state[0], state[1], Math.abs(state[S.speed]) / 3.6);
      if (pts) game.set_racing_line(pts);
    }
    if (raceOn && raceState) {
      syncOtherCars(null);
      game.set_others(framesOthers = othersFrom(raceState));
      game.set_ghost(EMPTY);
      updateRaceDots(raceState);
    } else if (drag) {
      dragFrame();
    } else if (onlineRace && room) {
      if (racing && !paused) lapRec.record(state[S.lap], state[S.lapTime], state);
      syncOtherCars(room);
      game.set_others(framesOthers = room.others(now));
      game.set_ghost(EMPTY);
      if (now - orderAt > 250) {
        orderAt = now;
        fillOrder();
        txt('hud-mode', `${mode.toUpperCase()} MODE · ONLINE${room.ping ? ` · ${room.ping} MS` : ''}`);
      }
    } else if (dailyRun?.ghost && driving) {
      game.set_ghost(settings.ghost ? runGhostPose(dailyRun.ghost.samples, state[S.simTime]) : EMPTY);
    } else if (driving && state[S.lap] > 0) {
      const t = state[S.lapTime];
      if (!paused) ghost.record(t, state);
      game.set_ghost(settings.ghost ? ghost.pose(ghostTime(state[S.lap], t)) : EMPTY);
    } else {
      game.set_ghost(EMPTY);
    }
  }
  if (state && racing && !paused && !finished && !viewer && !photo) replays.record(dt, state, framesOthers);
  if (screen === 'online' && !room && now - roomsAt > 8000) void fillPublicRooms();
  const [w, h] = sizeCanvas();
  if (screen === 'garage' && previewFrameDirty) framePreview();
  const frozen = paused || !!photo || (viewer !== null && !viewer.playing);
  if (screen === 'hud' && racing && !paused && !viewer && !photo) governor.frame(gap);
  applyQuality(h);
  let res: ReturnType<Game['frame']>;
  try {
    res = game.frame(w, h, frozen ? 0 : dt * (viewer?.speed ?? 1));
  } catch (e) {
    renderFault = true;
    console.error('renderer frame failed:', e);
    if (racing && !paused) togglePause();
    notify('bad', 'GRAPHICS STOPPED', 'The renderer hit an error. Reload the page to continue.', { key: 'webgl', ms: 0 });
    fail('The renderer stopped unexpectedly. Reload the page to continue.');
    return;
  }
  if (photoShot) { photoShot = false; savePhoto(); }

  fpsCount++;
  if (now - fpsSince > 500) {
    if (settings.fps) $('fps').textContent = `${Math.round((fpsCount * 1000) / (now - fpsSince))} FPS · ${res[0]}x${res[1]}`;
    if (!$('look').hidden) $('look-res').textContent = `${res[0]} x ${res[1]}`;
    fpsCount = 0;
    fpsSince = now;
  }
}

// ---------- Go ----------

// ---------- Paint and livery ----------

/// Which cars the renderer was last told to draw as their drivers built them (see `syncOtherCars`).
let otherCarsKey = '';

/// Draw each other player's car with its own body, upgrades and livery, re-telling the renderer only when who is
/// on track (or what we know of their cars) changes. `null`: no online cars, so draw any others like ours.
function syncOtherCars(r: OnlineRoom | null) {
  if (!game) return;
  const ids = r ? r.othersIds() : [];
  const key = r ? `${r.code}|${ids.map((id) => `${id}${r.cars.has(id) ? '+' : ''}`).join(',')}` : '';
  if (key === otherCarsKey) return;
  otherCarsKey = key;
  game.clear_other_cars();
  ids.forEach((id, slot) => {
    const car = r!.cars.get(id);
    if (!car) return;
    try {
      game!.set_other_car(slot, car.vehicle, car.look.livery);
    } catch (e) {
      // A car we can't draw stays in our own shape, in its driver's paint.
      console.warn(`could not draw player ${id}'s car:`, e);
    }
  });
}

let paint: Paint = cleanPaint(loadObject<Partial<Paint>>('apex.paint', DEFAULT_PAINT));

function applyPaint() {
  if (!game) return;
  const [r, g, b] = hexToRgb(paint.paint);
  game.set_paint(r, g, b);
  try { game.set_livery(liveryJson(paint)); } catch (e) { console.warn('livery:', e); }
}

function swatchRow(host: string, value: string, label: string, pick: (hex: string) => void) {
  const buttons = SWATCHES.map((hex) => {
    const b = el('button', 'swatch');
    b.style.background = hex;
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-label', `${label} ${hex}`);
    b.setAttribute('aria-checked', String(hex === value));
    b.onclick = () => pick(hex);
    return b;
  });
  // Any colour: the browser's own picker, under a rainbow swatch.
  const any = el('label', 'swatch pick');
  any.title = 'Any colour';
  any.classList.toggle('checked', !SWATCHES.includes(value));
  const input = document.createElement('input');
  input.type = 'color';
  input.value = value;
  input.setAttribute('aria-label', `${label}: any colour`);
  input.onchange = () => pick(input.value);
  any.append(input);
  $(host).replaceChildren(...buttons, any);
}

function fillPaint() {
  const set = (p: Partial<Paint>) => {
    paint = cleanPaint({ ...paint, ...p });
    saveValue('apex.paint', paint);
    applyPaint();
    fillPaint();
  };
  swatchRow('p-paint', paint.paint, 'Paint', (hex) => set({ paint: hex }));
  swatchRow('p-stripe', paint.stripe, 'Stripe', (hex) => set({ stripe: hex }));
  swatchRow('p-roundel', paint.roundel, 'Disc', (hex) => set({ roundel: hex }));
  $('p-patterns').replaceChildren(...PATTERNS.map((pt) => {
    const b = el('button', 'chip-btn', pt.name);
    b.dataset.pattern = pt.id;
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-checked', String(pt.id === paint.pattern));
    b.onclick = () => set({ pattern: pt.id });
    return b;
  }));
  const width = $<HTMLInputElement>('p-width');
  width.value = String(paint.width);
  width.oninput = () => set({ width: Number(width.value) });
  $('p-width-v').textContent = `${Math.round(paint.width * 100)} CM`;
  $('p-width-row').hidden = paint.pattern === 'plain';
  const on = $<HTMLInputElement>('p-num-on');
  on.checked = paint.number !== null;
  on.onchange = () => set({ number: on.checked ? 7 : null });
  const num = $<HTMLInputElement>('p-num');
  num.value = String(paint.number ?? 7);
  num.oninput = () => set({ number: Number(num.value) });
  $('p-num-v').textContent = paint.number === null ? '-' : String(paint.number);
  $('p-num-row').hidden = paint.number === null;
  $('p-reset').onclick = () => set({ ...DEFAULT_PAINT });
}

// ---------- Garage tabs and the dyno ----------

let garageTab = '';
const SHEET_TITLES: Record<string, string> = { parts: 'UPGRADES', paint: 'PAINT', dyno: 'DYNO', builds: 'MY BUILDS' };
/// Open a garage side panel ('' closes it, leaving the car alone on the showroom floor).
function showGarageTab(tab: string, restoreFocus = true) {
  const wasOpen = !!garageTab;
  garageTab = tab;
  $('g-sheet').hidden = !tab;
  $('garage').classList.toggle('sheet-open', !!tab);
  if (tab) $('g-sheet-title').textContent = SHEET_TITLES[tab] ?? tab.toUpperCase();
  for (const b of all<HTMLElement>('[role="tab"][data-gtab]')) {
    const on = b.dataset.gtab === tab;
    b.setAttribute('aria-selected', String(on));
    b.tabIndex = on ? 0 : -1;
  }
  for (const p of all('[data-gpanel]')) p.hidden = p.dataset.gpanel !== tab;
  $('g-saved').textContent = '';
  // Leaving the upgrades closes any part that was open, so the camera backs out to the whole car.
  if (tab !== 'parts') garage.openItem('');
  if (tab === 'paint') fillPaint();
  if (tab === 'dyno') void refreshDyno();
  if (tab === 'builds') fillCollection();
  if (screen === 'garage') updatePreviewRect();
  if (tab && !wasOpen) {
    const activeTab = document.querySelector<HTMLElement>(`#g-tablist [role="tab"][data-gtab="${tab}"]`);
    pushDialog($('g-sheet'), activeTab ?? $('g-sheet-close'));
  } else if (!tab && wasOpen) {
    popDialog($('g-sheet'), restoreFocus);
  }
}
for (const b of all('[data-gtab]')) b.onclick = () => showGarageTab(b.dataset.gtab!);
wireTablist($('g-tablist'), (tab) => showGarageTab(tab.dataset.gtab!));
$('g-sheet-close').onclick = () => {
  showGarageTab('', true);
  if (!isTouch && document.activeElement === document.body) document.querySelector<HTMLButtonElement>('.g-tile')?.focus();
};
$('g-prev').onclick = () => garage.stepCar(-1);
$('g-next').onclick = () => garage.stepCar(1);
// DRIVE takes what is on show: the car and parts being looked at are fitted first.
$('g-drive').onclick = async () => {
  if (garage.changed()) await garage.fit();
  show('play');
};

/// The showroom's key figures, as bars against the fastest cars in the garage.
garage.onFigures = (p) => {
  const ps = Math.round(p.peak_power_kw * 1.35962);
  const rows: [string, string, number][] = [
    ['POWER', `${ps.toLocaleString('en')} PS`, ps / 1000],
    ['TORQUE', `${Math.round(p.peak_torque_nm).toLocaleString('en')} NM`, p.peak_torque_nm / 900],
    ['WEIGHT', `${Math.round(p.mass_kg).toLocaleString('en')} KG`, p.mass_kg / 2000],
    ['TOP SPEED', `${Math.round(p.top_speed_kmh)} KM/H`, p.top_speed_kmh / 360],
  ];
  $('g-stats').replaceChildren(...rows.map(([k, v, f]) => {
    const row = el('div', 'g-stat');
    const head = el('div', 'bar');
    head.append(el('span', '', k), el('b', '', v));
    const meter = el('div', 'g-meter');
    const on = Math.max(1, Math.min(12, Math.round(f * 12)));
    for (let i = 0; i < 12; i++) meter.append(el('i', i < on ? 'on' : ''));
    row.append(head, meter);
    return row;
  }));
  $('g-class').textContent = `CLASS ${p.class} · ${p.pi}`;
};
garage.onBench = () => {
  cycleSeq++;
  $('d-eff').replaceChildren();
  $<HTMLButtonElement>('d-cycle').disabled = false;
  if (garageTab === 'dyno') void refreshDyno();
};

interface Dyno {
  rpm: number[]; torque_nm: number[]; power_kw: number[]; wheel_kw: number[];
  idle_rpm: number; redline_rpm: number; peak_power_kw: number; peak_power_rpm: number; peak_torque_nm: number; peak_torque_rpm: number;
}
const dynoCache = new Map<string, Promise<Dyno>>();
function dynoOf(v: string): Promise<Dyno> {
  let d = lruGet(dynoCache, v);
  if (!d) {
    d = garageCall('dyno', v).then((t) => JSON.parse(t) as Dyno);
    lruSet(dynoCache, v, d);
    d.catch(() => dynoCache.delete(v));
  }
  return d;
}
let dynoSeq = 0;
async function refreshDyno() {
  const seq = ++dynoSeq;
  $('d-status').textContent = 'RUNNING…';
  try {
    const v = await garage.benchVehicles();
    const fit = await dynoOf(v.fitted);
    const bench = v.pending ? await dynoOf(v.pending) : null;
    if (seq !== dynoSeq) return;
    const sheets = bench ? [fit, bench] : [fit];
    const xMax = Math.max(...sheets.map((d) => d.redline_rpm)) * 1.02;
    const yMax = Math.ceil(Math.max(...sheets.flatMap((d) => [...d.power_kw, ...d.torque_nm])) / 50) * 50 + 25;
    const line = (d: Dyno, key: 'power_kw' | 'torque_nm', color: string, label: string, dash = false) => ({
      points: d.rpm.map((r, i) => ({ x: r, y: d[key][i] })), color, label, dash,
    });
    const lines = [line(fit, 'power_kw', '#8fd3ff', 'Fitted power, kW'), line(fit, 'torque_nm', '#8fd3ff', 'Fitted torque, Nm', true)];
    if (bench) lines.push(line(bench, 'power_kw', '#ff8a4c', 'Bench power, kW'), line(bench, 'torque_nm', '#ff8a4c', 'Bench torque, Nm', true));
    $('d-chart').innerHTML = chartSvg(lines, { w: 560, h: 260, xMax, yMin: 0, yMax, unit: 'Power and torque against engine speed' });
    $('d-key-new').hidden = !bench;
    const rows: [string, (d: Dyno) => string][] = [
      ['PEAK POWER', (d) => `${Math.round(d.peak_power_kw)} KW @ ${Math.round(d.peak_power_rpm / 50) * 50}`],
      ['AT THE WHEELS', (d) => `${Math.round(Math.max(...d.wheel_kw))} KW`],
      ['PEAK TORQUE', (d) => `${Math.round(d.peak_torque_nm)} NM @ ${Math.round(d.peak_torque_rpm / 50) * 50}`],
      ['REDLINE', (d) => `${Math.round(d.redline_rpm)} RPM`],
    ];
    const head = el('div', 'kv tight g-head');
    head.append(el('span'), el('span', '', 'FITTED'), el('span', '', bench ? 'BENCH' : ''));
    $('d-figures').replaceChildren(head, ...rows.map(([label, f]) => {
      const r = el('div', 'kv tight');
      r.append(el('span', '', label), el('span', '', f(fit)), el('span', '', bench ? f(bench) : ''));
      return r;
    }));
    $('d-status').textContent = `${Math.round(fit.idle_rpm)}-${Math.round(xMax / 1.02)} RPM`;
  } catch (e) {
    if (seq === dynoSeq) $('d-status').textContent = `NO ENGINE DATA: ${e instanceof Error ? e.message : e}`;
  }
}

interface CycleSheet {
  l_per_100km: number; mj_per_km: number; engine_efficiency: number; fuel_mj: number;
  losses_mj: Record<'engine' | 'aero_drag' | 'rolling' | 'brakes' | 'drivetrain' | 'tyre_slip' | 'engine_braking', number>;
}
const cycleCache = new Map<string, Promise<CycleSheet>>();
function cycleOf(v: string): Promise<CycleSheet> {
  let c = lruGet(cycleCache, v);
  if (!c) {
    c = garageCall('cycle', v).then((t) => JSON.parse(t) as CycleSheet);
    lruSet(cycleCache, v, c);
    c.catch(() => cycleCache.delete(v));
  }
  return c;
}
let cycleSeq = 0;
async function runCycle() {
  const seq = ++cycleSeq;
  const btn = $<HTMLButtonElement>('d-cycle');
  btn.disabled = true;
  $('d-eff').replaceChildren(el('span', 'label', 'DRIVING THE CYCLE…'));
  try {
    const v = await garage.benchVehicles();
    const fit = await cycleOf(v.fitted);
    const bench = v.pending ? await cycleOf(v.pending) : null;
    if (seq !== cycleSeq) return;
    const pct = (n: number, of: number) => `${Math.round((100 * n) / Math.max(of, 1e-9))}%`;
    const rows: [string, (c: CycleSheet) => string][] = [
      ['FUEL', (c) => `${c.l_per_100km.toFixed(2)} L/100 KM`],
      ['ENERGY', (c) => `${c.mj_per_km.toFixed(2)} MJ/KM`],
      ['ENGINE EFF.', (c) => `${(c.engine_efficiency * 100).toFixed(1)}%`],
      ['ENGINE HEAT', (c) => pct(c.losses_mj.engine, c.fuel_mj)],
      ['AERO DRAG', (c) => pct(c.losses_mj.aero_drag, c.fuel_mj)],
      ['ROLLING', (c) => pct(c.losses_mj.rolling, c.fuel_mj)],
      ['BRAKES + ENGINE BRAKING', (c) => pct(c.losses_mj.brakes + c.losses_mj.engine_braking, c.fuel_mj)],
      ['GEARBOX + CLUTCH', (c) => pct(c.losses_mj.drivetrain, c.fuel_mj)],
    ];
    const head = el('div', 'kv tight g-head');
    head.append(el('span'), el('span', '', 'FITTED'), el('span', '', bench ? 'BENCH' : ''));
    $('d-eff').replaceChildren(head, ...rows.map(([label, f]) => {
      const r = el('div', 'kv tight');
      r.append(el('span', '', label), el('span', '', f(fit)), el('span', '', bench ? f(bench) : ''));
      return r;
    }));
  } catch (e) {
    if (seq === cycleSeq) $('d-eff').replaceChildren(el('span', 'warn', `COULD NOT RUN IT: ${e instanceof Error ? e.message : e}`));
  } finally {
    if (seq === cycleSeq) btn.disabled = false;
  }
}
$('d-cycle').onclick = () => void runCycle();

// ---------- Collection ----------

const collection = new Collection({ get: (k) => localStorage.getItem(k), set: (k, v) => localStorage.setItem(k, v) });

$('g-save').onclick = () => {
  const cur = garage.current();
  const name = `${garage.nameOfCar(cur.car)}${paint.number !== null ? ` #${paint.number}` : ''}`;
  collection.save({ name, car: cur.car, build: cur.build, paint, buildId });
  $('g-saved').textContent = 'SAVED';
};

function fillCollection() {
  const list = collection.list();
  $('c-count').textContent = `${list.length} BUILD${list.length === 1 ? '' : 'S'}`;
  $('c-empty').hidden = list.length > 0;
  $('c-list').replaceChildren(...list.map((b) => {
    const card = el('section', 'card c-card');
    const sw = el('div', 'c-swatch');
    sw.style.background = swatchCss(cleanPaint(b.paint));
    const name = document.createElement('input');
    name.className = 'c-name h2';
    name.value = b.name;
    name.maxLength = 32;
    name.setAttribute('aria-label', 'Build name');
    name.onchange = () => { collection.save({ ...b, name: name.value }); fillCollection(); };
    const on = buildId === b.buildId && liveryJson(paint) === liveryJson(cleanPaint(b.paint)) && paint.paint === b.paint.paint;
    const wear = el('button', on ? 'btn' : 'btn primary', on ? 'FITTED' : 'USE') as HTMLButtonElement;
    wear.disabled = on;
    wear.onclick = async () => {
      paint = cleanPaint(b.paint);
      saveValue('apex.paint', paint);
      applyPaint();
      try {
        await garage.load(b.car, b.build);
        flash(`${b.name} IS ON`, 1500);
      } catch (e) {
        flash(e instanceof Error ? e.message.toUpperCase() : 'COULD NOT PUT IT ON', 3000);
      }
      fillCollection();
    };
    const del = el('button', 'btn muted', 'DELETE');
    del.onclick = () => {
      if (del.dataset.sure) { collection.remove(b.id); fillCollection(); return; }
      del.dataset.sure = '1';
      del.textContent = 'SURE?';
    };
    const share = el('button', 'btn', 'SHARE') as HTMLButtonElement;
    const box = el('div', 'c-share');
    box.hidden = true;
    share.onclick = () => void openShare(b, box, share);
    const actions = el('div', 'actions-3');
    actions.append(wear, share, del);
    card.append(sw, name, el('span', 'label', garage.nameOfCar(b.car).toUpperCase()), el('p', 'body', garage.partsLine(b.build)), actions, box);
    return card;
  }));
}

/// A saved build as it is shared: with the files of any imported parts it uses.
const sharedOf = (b: SavedBuild): SharedBuild => ({ name: b.name, car: b.car, build: b.build, paint: cleanPaint(b.paint), parts: garage.importedTexts(b.build) });

/// The share panel under a collection card: the build code to copy, and publishing to the hub.
async function openShare(b: SavedBuild, box: HTMLElement, btn: HTMLButtonElement) {
  if (!box.hidden) { box.hidden = true; btn.textContent = 'SHARE'; return; }
  box.hidden = false;
  btn.textContent = 'CLOSE';
  const code = el('textarea', 'text-input code-input') as HTMLTextAreaElement;
  code.readOnly = true;
  code.setAttribute('aria-label', 'Build code');
  const copy = el('button', 'btn small', 'COPY CODE') as HTMLButtonElement;
  const publish = el('button', 'btn small primary', 'PUBLISH TO THE HUB') as HTMLButtonElement;
  const msg = el('p', 'body');
  box.replaceChildren(code, el('div', 'grid-2'), msg);
  box.children[1].append(copy, publish);
  try {
    code.value = await encodeShare(sharedOf(b));
  } catch (e) {
    msg.textContent = e instanceof Error ? e.message : String(e);
    copy.disabled = publish.disabled = true;
    return;
  }
  code.onfocus = () => code.select();
  copy.onclick = async () => {
    code.select();
    try { await navigator.clipboard.writeText(code.value); msg.textContent = 'Copied. Anyone can paste it in their collection.'; } catch { msg.textContent = 'Select the code and copy it.'; }
  };
  publish.disabled = !account.signedIn();
  if (!account.signedIn()) msg.textContent = serverUrl() ? 'Make an account under COMMUNITY to publish to the share hub.' : 'The share hub needs the game server, which is not switched on yet. The code works without it.';
  publish.onclick = async () => {
    publish.disabled = true;
    msg.textContent = 'Checking the build on the server…';
    try {
      await publishBuild(sharedOf(b));
      msg.textContent = 'Published. Find it in COMMUNITY.';
    } catch (e) {
      msg.textContent = e instanceof Error ? e.message : String(e);
      publish.disabled = false;
    }
  };
}

/// Put a shared build (from a code or the hub) into the collection, after checking any part files it carries.
async function addShared(b: SharedBuild): Promise<string> {
  if (!garage.hasCar(b.car)) throw new Error('That build is for a car this copy of the game does not have.');
  const refused = await garage.adopt(b.parts);
  if (refused.length) throw new Error(`A part in it does not pass the checks: ${refused[0]}`);
  collection.save({ name: b.name, car: b.car, build: b.build, paint: b.paint, buildId: '' });
  return `${b.name} IS IN YOUR COLLECTION`;
}

$('c-add').onclick = async () => {
  const msg = $('c-code-msg');
  const box = $<HTMLTextAreaElement>('c-code');
  if (!box.value.trim()) { msg.textContent = 'Paste a build code first.'; return; }
  try {
    msg.textContent = await addShared(await decodeBuildCode(box.value));
    box.value = '';
    fillCollection();
  } catch (e) {
    msg.textContent = e instanceof Error ? e.message : String(e);
  }
};

// ---------- Community: account and share hub ----------

const hubQuery: HubQuery = { sort: 'top', class: '', car: '', q: '', offset: 0 };
let hubMine = false;
let hubSeq = 0;
let me: account.Me | null = null;

function hubStatus(text: string, bad = false) {
  const s = $('h-status');
  s.textContent = text;
  s.classList.toggle('issue', bad);
}

async function openHub() {
  hubStatus(serverUrl() ? '' : 'The share hub and accounts need the game server, which is not switched on for this copy of the game yet. Build codes in your collection work without it.', !serverUrl());
  for (const id of ['a-create', 'a-signin', 'a-sync', 'h-mine']) $<HTMLButtonElement>(id).disabled = !serverUrl();
  const cars = $<HTMLSelectElement>('h-car');
  if (cars.options.length <= 1) {
    cars.replaceChildren(new Option('ALL CARS', ''), ...garage.carIds().map((id) => new Option(garage.nameOfCar(id).toUpperCase(), id)));
  }
  $('h-classes').replaceChildren(...[{ id: '', from: 0 }, ...CLASSES].map((c) => {
    const chip = el('button', 'chip-btn', c.id || 'ALL CLASSES');
    chip.setAttribute('aria-pressed', String((hubQuery.class ?? '') === c.id));
    chip.onclick = () => { hubQuery.class = c.id; void openHub(); };
    return chip;
  }));
  fillAccount();
  if (account.signedIn() && !me) {
    try { me = await account.me(); } catch { /* shown signed out */ }
    fillAccount();
  }
  await fillHub(false);
}

function fillAccount() {
  const inside = account.signedIn();
  $('a-out').hidden = inside;
  $('a-in').hidden = !inside;
  $('h-who').textContent = inside && me ? me.name.toUpperCase() : '';
  if (inside && me) $<HTMLInputElement>('a-name').value = me.name;
  if (!inside) $<HTMLInputElement>('a-name-new').value ||= loadString('apex.nick', '');
  $('a-code-box').hidden = true;
  $('h-mine').hidden = !inside;
}

async function fillHub(more: boolean) {
  if (!serverUrl()) { $('h-list').replaceChildren(); $('h-empty').hidden = true; $('h-more').hidden = true; return; }
  const seq = ++hubSeq;
  if (!more) hubQuery.offset = 0;
  try {
    const q: HubQuery = { ...hubQuery, author: hubMine && me ? me.id : undefined };
    const r = await listHub(q);
    if (seq !== hubSeq) return;
    const cards = r.items.map(hubCard);
    if (more) $('h-list').append(...cards);
    else $('h-list').replaceChildren(...cards);
    hubQuery.offset = (hubQuery.offset ?? 0) + r.items.length;
    $('h-more').hidden = !r.more;
    $('h-empty').hidden = $('h-list').children.length > 0;
  } catch (e) {
    if (seq === hubSeq) hubStatus(e instanceof Error ? e.message : String(e), true);
  }
}

function badge(cls: string, pi: number): HTMLElement {
  const b = el('span', 'cls-badge', `${cls} ${pi}`);
  b.style.background = classColor(cls);
  b.title = `Class ${cls}, performance index ${pi}, measured by the server`;
  return b;
}

function hubCard(i: HubItem): HTMLElement {
  const card = el('section', 'card c-card');
  const sw = el('div', 'c-swatch');
  try { sw.style.background = swatchCss(cleanPaint(JSON.parse(i.swatch))); } catch { /* plain */ }
  const avg = stars(i);
  const meta = el('div', 'h-meta');
  const eff = i.l_per_100km != null ? ` · ${i.l_per_100km.toFixed(1)} L/100 KM` : '';
  meta.append(badge(i.class, i.pi), el('span', 'label', `${avg === null ? 'NO RATINGS' : `★ ${avg.toFixed(1)} (${i.votes})`} · ${i.downloads} USED${eff}`));
  const get = el('button', 'btn primary', 'GET') as HTMLButtonElement;
  get.onclick = async () => {
    get.disabled = true;
    try {
      const full = await getHubBuild(i.id);
      flash(await addShared(full.payload), 2000);
      get.textContent = 'IN YOUR COLLECTION';
    } catch (e) {
      hubStatus(e instanceof Error ? e.message : String(e), true);
      get.disabled = false;
    }
  };
  const own = me?.id === i.author;
  const rate = el('div', 'h-stars');
  rate.setAttribute('role', 'group');
  rate.setAttribute('aria-label', 'Rate this build');
  for (let n = 1; n <= 5; n++) {
    const star = el('button', avg !== null && n <= Math.round(avg) ? 'on' : '', '★') as HTMLButtonElement;
    star.setAttribute('aria-label', `${n} star${n > 1 ? 's' : ''}`);
    star.disabled = !account.signedIn() || own;
    star.onclick = async () => {
      try {
        const r = await rateBuild(i.id, n);
        Object.assign(i, r);
        card.replaceWith(hubCard(i));
        flash('THANKS FOR RATING', 1200);
      } catch (e) {
        hubStatus(e instanceof Error ? e.message : String(e), true);
      }
    };
    rate.append(star);
  }
  const second = own ? el('button', 'btn muted', 'TAKE DOWN') as HTMLButtonElement : el('button', 'btn muted', 'REPORT') as HTMLButtonElement;
  second.disabled = !account.signedIn();
  second.onclick = async () => {
    if (!second.dataset.sure) { second.dataset.sure = '1'; second.textContent = 'SURE?'; return; }
    try {
      if (own) { await removeBuild(i.id); card.remove(); }
      else { await reportBuild(i.id); second.textContent = 'REPORTED'; second.disabled = true; }
    } catch (e) {
      hubStatus(e instanceof Error ? e.message : String(e), true);
    }
  };
  const actions = el('div', 'grid-2');
  actions.append(get, second);
  card.append(sw, el('h2', 'h2 c-title', i.name), el('span', 'label', `${garage.nameOfCar(i.car).toUpperCase()} · BY ${i.author_name.toUpperCase()}`), meta, rate, actions);
  return card;
}

for (const b of all('[data-hsort]')) {
  b.addEventListener('click', () => {
    hubQuery.sort = b.dataset.hsort as HubQuery['sort'];
    for (const o of all('[data-hsort]')) o.setAttribute('aria-pressed', String(o === b));
    void fillHub(false);
  });
}
$<HTMLSelectElement>('h-car').onchange = () => { hubQuery.car = $<HTMLSelectElement>('h-car').value; void fillHub(false); };
let hubTyping: ReturnType<typeof setTimeout> | undefined;
$<HTMLInputElement>('h-q').oninput = () => {
  clearTimeout(hubTyping);
  hubTyping = setTimeout(() => { hubQuery.q = $<HTMLInputElement>('h-q').value; void fillHub(false); }, 300);
};
$('h-mine').onclick = () => {
  hubMine = !hubMine;
  $('h-mine').setAttribute('aria-pressed', String(hubMine));
  void fillHub(false);
};
$('h-more').onclick = () => void fillHub(true);

async function accountAction(f: () => Promise<unknown>) {
  try {
    hubStatus('');
    await f();
  } catch (e) {
    hubStatus(e instanceof Error ? e.message : String(e), true);
  }
  fillAccount();
}

$('a-create').onclick = () => void accountAction(async () => {
  me = await account.createAccount($<HTMLInputElement>('a-name-new').value);
  await account.syncNow();
  $('a-sync-state').textContent = 'SAVED TO YOUR ACCOUNT';
  hubStatus(`Signed in as ${me.name}. Your saves are kept with your account.`);
});
$('a-signin').onclick = () => void accountAction(async () => {
  me = await account.signInWithCode($<HTMLInputElement>('a-code').value);
  hubStatus('Signed in. Bringing your saves over…');
  if (await account.syncNow()) location.reload();
  else hubStatus(`Signed in as ${me.name}.`);
});
$('a-sync').onclick = () => void accountAction(async () => {
  $('a-sync-state').textContent = 'SYNCING…';
  const pulled = await account.syncNow();
  $('a-sync-state').textContent = `UP TO DATE ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
  if (pulled) location.reload();
});
$('a-show-code').onclick = () => {
  const box = $('a-code-box');
  box.hidden = !box.hidden;
  $<HTMLInputElement>('a-code-out').value = box.hidden ? '' : account.token() ?? '';
};
$('a-copy').onclick = async () => {
  const input = $<HTMLInputElement>('a-code-out');
  input.select();
  try { await navigator.clipboard.writeText(input.value); flash('SYNC CODE COPIED', 1200); } catch { /* selected for copying */ }
};
$<HTMLInputElement>('a-name').onchange = () => void accountAction(async () => {
  me = await account.rename($<HTMLInputElement>('a-name').value);
});
$('a-signout').onclick = () => {
  account.signOut();
  me = null;
  fillAccount();
  hubStatus('Signed out. Your saves stay on this device.');
  void fillHub(false);
};
$('a-delete').onclick = () => {
  const b = $<HTMLButtonElement>('a-delete');
  if (!b.dataset.sure) { b.dataset.sure = '1'; b.textContent = 'SURE?'; return; }
  delete b.dataset.sure;
  b.textContent = 'DELETE';
  void accountAction(async () => {
    await account.deleteAccount();
    me = null;
    hubStatus('Your account, its shared builds, votes and rating were deleted. Your saves stay on this device.');
  });
};

/// Keep a signed-in player's saves in step: once when the game opens (reloading if another device changed them),
/// and when they leave the page.
async function backgroundSync() {
  if (!account.signedIn()) return;
  try {
    const pulled = await account.syncNow();
    if (pulled && screen === 'title' && !sessionStorage.getItem('apex.synced')) {
      sessionStorage.setItem('apex.synced', '1');
      location.reload();
    }
  } catch { /* offline: next time */ }
}
let syncTimer: ReturnType<typeof setTimeout> | undefined;
function scheduleSync() {
  if (!account.signedIn()) return;
  clearTimeout(syncTimer);
  syncTimer = setTimeout(() => void account.syncNow().catch(() => {}), 1500);
}
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'hidden' && account.signedIn()) void account.syncNow().catch(() => {});
});

// ---------- Replays, clips and photo mode ----------

const replays = new ReplayRecorder();
/// The other cars drawn this frame, for the replay.
let framesOthers: Float32Array = EMPTY;

/// The replay viewer, or (live) watching an online race you are not in.
interface Viewer { t: number; playing: boolean; speed: number; cam: number; car: number; inT: number | null; outT: number | null; back: string; live?: boolean }
let viewer: Viewer | null = null;
const speedLines = new SpeedLines($('speed-fx') as HTMLCanvasElement);
interface Photo { yaw: number; pitch: number; dist: number; car: number; back: 'pause' | 'replay' }
let photo: Photo | null = null;
let photoShot = false;
let clip: { rec: MediaRecorder; stopAt: number } | null = null;

const fmtClock = (t: number) => `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, '0')}`;

function carLabel(car: number): string {
  if (viewer?.live && room) {
    // Live: the other players, in the order the room sends their cars.
    const ids = room.othersIds();
    const p = room.room?.players.find((q) => q.id === ids[car - 1]);
    if (p) return p.name.toUpperCase();
  }
  return car === 0 ? 'YOUR CAR' : `CAR ${car + 1}`;
}

function aimRig() {
  if (!game) return;
  if (photo) game.set_camera_rig(4, photo.car, photo.yaw, photo.pitch, photo.dist);
  else if (viewer) game.set_camera_rig(CAMERAS[viewer.cam].rig, viewer.car, viewer.t * 0.25, 0.35, 9);
  else game.set_camera_rig(0, 0, 0, 0, 0);
}

function openViewer() {
  if (replays.frames.length < 2) { flash('NOTHING RECORDED YET', 1500); return; }
  closeDrawers(false);
  viewer = { t: replays.start, playing: true, speed: 1, cam: 0, car: 0, inT: null, outT: null, back: screen };
  game?.set_tv_spots(Float32Array.from(tvSpots(centreline)));
  audioOn = false;
  audio.update(0, 0, false);
  fillViewer();
  aimRig();
  show('replay');
}

/// Watch the online race under way in this room (you are not in it): the other players' cars, live, with the
/// replay cameras.
function startWatching() {
  const r = room;
  const s = r?.room;
  if (!r || !s || !worker) return;
  applyConditions();
  try { game?.set_track(s.track || JSON.stringify(stockTracks[0])); } catch (e) { console.warn(e); }
  // The physics worker loads the track too, for its centreline (the trackside cameras stand along it).
  worker.postMessage({ type: 'start', mode: s.mode, vehicle, track: s.track });
  game?.set_player_hidden(true);
  viewer = { t: 0, playing: true, speed: 1, cam: 0, car: 1, inT: null, outT: null, back: 'online', live: true };
  fillViewer();
  aimRig();
  show('replay');
}

function closeViewer() {
  if (!viewer) return;
  if (clip) { clip.rec.stop(); clip = null; }
  const back = viewer.back;
  if (viewer.live) {
    viewer = null;
    aimRig();
    game?.set_player_hidden(false);
    game?.set_others(EMPTY);
    try { game?.set_track(trackJson || JSON.stringify(stockTracks[0])); } catch (e) { console.warn(e); }
    worker?.postMessage({ type: 'start', wetness: wetness(), mode: 'fun', vehicle, track: trackJson });
    fillLobby();
    show('online');
    return;
  }
  viewer = null;
  aimRig();
  // Back to the live race picture.
  if (state) game?.set_state(state);
  show(back === 'replay' || back === 'photo' ? 'results' : back);
}

function stepViewer(dt: number) {
  const v = viewer!;
  if (v.live) {
    const phase = room?.room?.phase;
    if (!room || (phase !== 'race' && phase !== 'countdown')) { closeViewer(); return; }
    const others = room.others(performance.now());
    game?.set_others(others);
    const n = Math.floor(others.length / 10);
    if (n && (v.car < 1 || v.car > n)) { v.car = 1; fillViewer(); aimRig(); }
    if (CAMERAS[v.cam].id === 'orbit') { v.t += dt; aimRig(); }
    return;
  }
  if (v.playing) {
    v.t += dt * v.speed;
    if (v.t >= replays.end) { v.t = replays.end; v.playing = false; }
  }
  if (clip && v.t >= clip.stopAt) { clip.rec.stop(); clip = null; v.playing = false; }
  const f = sample(replays.frames, v.t);
  if (!f || !game) return;
  game.set_state(f.state);
  game.set_others(f.others);
  game.set_ghost(EMPTY);
  if (v.car >= carsAt(replays.frames, v.t)) { v.car = 0; fillViewer(); aimRig(); }
  if (CAMERAS[v.cam].id === 'orbit') aimRig(); // the orbit turns slowly as the replay plays
  if (screen === 'replay') {
    $<HTMLInputElement>('rp-scrub').value = String(Math.round(((v.t - replays.start) / Math.max(0.001, replays.duration)) * 1000));
    $('rp-time').textContent = `${fmtClock(v.t - replays.start)} / ${fmtClock(replays.duration)}`;
    $('rp-play').textContent = v.playing ? 'PAUSE' : 'PLAY';
  }
}

function fillViewer() {
  const v = viewer;
  if (!v) return;
  $('rp-camera').textContent = `CAMERA: ${CAMERAS[v.cam].name}`;
  $('rp-car').textContent = carLabel(v.car);
  for (const b of all('[data-rp-speed]')) b.setAttribute('aria-pressed', String(Number(b.dataset.rpSpeed) === v.speed));
  $('rp-title').textContent = v.live ? `LIVE · ROOM ${room?.code ?? ''}` : 'REPLAY';
  for (const id of ['rp-timeline', 'rp-speeds', 'rp-clipping']) $(id).hidden = !!v.live;
  $('rp-hint').textContent = v.live ? 'C changes camera · [ ] changes car' : 'Space plays and pauses · ← → jump 5 s · C changes camera · [ ] changes car';
  $('rp-exit').textContent = v.live ? 'STOP WATCHING' : 'DONE';
  $('rp-in').textContent = v.inT === null ? 'MARK IN' : `IN ${fmtClock(v.inT - replays.start)}`;
  $('rp-out').textContent = v.outT === null ? 'MARK OUT' : `OUT ${fmtClock(v.outT - replays.start)}`;
  $<HTMLButtonElement>('rp-clip').disabled = !clipFormat((m) => typeof MediaRecorder !== 'undefined' && MediaRecorder.isTypeSupported(m));
  $('rp-rec').hidden = !clip;
}

function viewerCar(step: number) {
  if (!viewer) return;
  if (viewer.live) {
    // Live, only the other players' cars (yours isn't in the race).
    const n = Math.max(1, Math.floor((room?.others(performance.now()).length ?? 0) / 10));
    viewer.car = ((viewer.car - 1 + step + n) % n) + 1;
    fillViewer();
    aimRig();
    return;
  }
  const n = Math.max(1, carsAt(replays.frames, viewer.t));
  viewer.car = (viewer.car + step + n) % n;
  fillViewer();
  aimRig();
}

function viewerSeek(t: number) {
  if (!viewer) return;
  viewer.t = Math.min(replays.end, Math.max(replays.start, t));
  game?.set_camera_rig(0, 0, 0, 0, 0); // a jump is a cut
  aimRig();
}

/// Record the marked part of the replay (or the next 20 s) as a video, playing it at normal speed.
function saveClip() {
  const v = viewer;
  if (!v || clip) return;
  const fmt = clipFormat((m) => typeof MediaRecorder !== 'undefined' && MediaRecorder.isTypeSupported(m));
  if (!fmt) { flash('THIS BROWSER CAN\'T RECORD VIDEO', 2000); return; }
  const from = v.inT ?? v.t;
  const to = Math.min(replays.end, v.outT !== null && v.outT > from ? v.outT : from + 20);
  const stream = canvas.captureStream(30);
  const rec = new MediaRecorder(stream, { mimeType: fmt.mime, videoBitsPerSecond: 8_000_000 });
  const chunks: Blob[] = [];
  rec.ondataavailable = (e) => { if (e.data.size) chunks.push(e.data); };
  rec.onstop = () => {
    stream.getTracks().forEach((t) => t.stop());
    download(new Blob(chunks, { type: fmt.mime }), mediaName('clip', fmt.ext));
    flash('CLIP SAVED', 1500);
    fillViewer();
  };
  viewerSeek(from);
  v.speed = 1;
  v.playing = true;
  clip = { rec, stopAt: to };
  rec.start(250);
  fillViewer();
}

function download(blob: Blob, name: string) {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 10_000);
}

function openPhoto(back: 'pause' | 'replay') {
  if (back === 'pause' && !paused) return;
  closeDrawers(false);
  const car = viewer?.car ?? 0;
  if (viewer) viewer.playing = false;
  // Start from behind the car, a little above, like the chase view.
  const st = viewer ? sample(replays.frames, viewer.t)?.state : state;
  let yaw = Math.PI;
  if (st && car === 0) {
    const [x, y, z, w] = [st[3], st[4], st[5], st[6]];
    yaw = Math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z)) + Math.PI * 0.8;
  }
  photo = { yaw, pitch: 0.25, dist: 7, car, back };
  $('ph-car').textContent = carLabel(car);
  $('ph-bar').hidden = false;
  aimRig();
  show('photo');
}

function closePhoto() {
  if (!photo) return;
  const back = photo.back;
  photo = null;
  aimRig();
  show(back);
}

function photoCar(step: number) {
  if (!photo) return;
  const frames = viewer ? carsAt(replays.frames, viewer.t) : 1 + Math.floor(framesOthers.length / 10);
  photo.car = (photo.car + step + Math.max(1, frames)) % Math.max(1, frames);
  $('ph-car').textContent = carLabel(photo.car);
  aimRig();
}

/// Called straight after a frame is drawn, while the picture is still on the canvas.
function savePhoto() {
  canvas.toBlob((b) => {
    if (b) download(b, mediaName('photo', 'png'));
    $('ph-bar').hidden = false;
    flash('PHOTO SAVED', 1200);
  }, 'image/png');
}

for (const b of all('[data-rp-speed]')) {
  b.addEventListener('click', () => { if (viewer) { viewer.speed = Number(b.dataset.rpSpeed); fillViewer(); } });
}
$('rp-play').onclick = () => {
  if (!viewer) return;
  if (!viewer.playing && viewer.t >= replays.end) viewerSeek(replays.start);
  viewer.playing = !viewer.playing;
};
$<HTMLInputElement>('rp-scrub').oninput = () => {
  viewerSeek(replays.start + (Number($<HTMLInputElement>('rp-scrub').value) / 1000) * replays.duration);
};
$('rp-camera').onclick = () => { if (viewer) { viewer.cam = (viewer.cam + 1) % CAMERAS.length; fillViewer(); aimRig(); } };
$('rp-prev').onclick = () => viewerCar(-1);
$('rp-next').onclick = () => viewerCar(1);
$('rp-in').onclick = () => { if (viewer) { viewer.inT = viewer.t; if (viewer.outT !== null && viewer.outT <= viewer.t) viewer.outT = null; fillViewer(); } };
$('rp-out').onclick = () => { if (viewer) { viewer.outT = viewer.t; fillViewer(); } };
$('rp-clip').onclick = saveClip;
$('rp-photo').onclick = () => openPhoto('replay');
$('rp-exit').onclick = closeViewer;
$('ph-prev').onclick = () => photoCar(-1);
$('ph-next').onclick = () => photoCar(1);
$('ph-done').onclick = closePhoto;
$('ph-save').onclick = () => { $('ph-bar').hidden = true; photoShot = true; };

// Photo mode: drag to circle the car, wheel or pinch to zoom.
{
  const surface = $('photo');
  const points = new Map<number, { x: number; y: number }>();
  let pinch = 0;
  surface.addEventListener('pointerdown', (e) => {
    if ((e.target as HTMLElement).closest('.ph-bar')) return;
    surface.setPointerCapture(e.pointerId);
    points.set(e.pointerId, { x: e.clientX, y: e.clientY });
    surface.classList.add('dragging');
  });
  surface.addEventListener('pointermove', (e) => {
    const p = points.get(e.pointerId);
    if (!p || !photo) return;
    if (points.size === 2) {
      const [a, b] = [...points.values()];
      const d = Math.hypot(a.x - b.x, a.y - b.y);
      if (pinch) photo.dist = Math.min(40, Math.max(2.5, photo.dist * (pinch / Math.max(1, d))));
      pinch = d;
    } else {
      photo.yaw -= (e.clientX - p.x) * 0.008;
      photo.pitch = Math.min(1.4, Math.max(-0.02, photo.pitch + (e.clientY - p.y) * 0.006));
    }
    p.x = e.clientX;
    p.y = e.clientY;
    aimRig();
  });
  const up = (e: PointerEvent) => { points.delete(e.pointerId); pinch = 0; if (!points.size) surface.classList.remove('dragging'); };
  surface.addEventListener('pointerup', up);
  surface.addEventListener('pointercancel', up);
  surface.addEventListener('wheel', (e) => {
    if (!photo) return;
    e.preventDefault();
    photo.dist = Math.min(40, Math.max(2.5, photo.dist * Math.exp(e.deltaY * 0.001)));
    aimRig();
  }, { passive: false });
}

// ---------- Lap traces ----------

const traces = new LapTraces();

/// Draw the last lap against the best into the telemetry drawer (`tele`) or the results (`r-tele`).
function drawTraces(prefix: 'tele' | 'r-tele') {
  const last = traces.last;
  const best = traces.best;
  if (prefix === 'r-tele') $('r-tele').hidden = !last;
  else $('tele-laps-empty').hidden = !!last;
  for (const id of ['speed', 'delta', 'pedals']) $(`${prefix}-${id}`).replaceChildren();
  $(`${prefix === 'tele' ? 'tele-laps' : 'r-tele'}-key`).textContent = '';
  if (!last) return;
  const other: Trace | null = best && best !== last ? best : null;
  const xMax = Math.max(last.samples.at(-1)!.d, other?.samples.at(-1)!.d ?? 0);
  const pts = (t: Trace, f: (s: Trace['samples'][number]) => number) => t.samples.map((s) => ({ x: s.d, y: f(s) }));
  const top = Math.max(...last.samples.map((s) => s.v), ...(other?.samples.map((s) => s.v) ?? [0]));
  const speed = [{ points: pts(last, (s) => s.v), color: '#ff8a4c', label: `Lap ${last.lap}, km/h` }];
  if (other) speed.unshift({ points: pts(other, (s) => s.v), color: '#8fd3ff', label: `Best lap ${other.lap}, km/h` });
  const w = 520;
  $(`${prefix}-speed`).innerHTML = chartSvg(speed, { w, h: 110, xMax, yMin: 0, yMax: Math.ceil(top / 20) * 20 + 10, unit: 'Speed against distance' });
  if (other) {
    const d = deltaTrace(last, other);
    const span = Math.max(0.5, ...d.map((p) => Math.abs(p.dt)));
    $(`${prefix}-delta`).innerHTML = chartSvg([{ points: d.map((p) => ({ x: p.d, y: p.dt })), color: '#f2c230', label: 'Time against best, s (up is slower)' }],
      { w, h: 60, xMax, yMin: -span, yMax: span, unit: 'Time gained or lost against the best lap' });
  }
  $(`${prefix}-pedals`).innerHTML = chartSvg([
    { points: pts(last, (s) => s.thr), color: '#2f9e44', label: 'Throttle' },
    { points: pts(last, (s) => -s.brk), color: '#d92924', label: 'Brake' },
  ], { w, h: 60, xMax, yMin: -1.05, yMax: 1.05, unit: 'Throttle up, brake down' });
  $(`${prefix === 'tele' ? 'tele-laps' : 'r-tele'}-key`).innerHTML = other
    ? `<span class="key k-last">LAP ${last.lap} ${fmtTime(last.time)}</span> <span class="key k-best">BEST ${fmtTime(other.time)}</span>`
    : `<span class="key k-last">LAP ${last.lap} ${fmtTime(last.time)}</span>`;
}


// For automated browser tests only: ?test exposes a way to end the race early.
if (new URLSearchParams(location.search).has('test')) {
  (window as unknown as { apexTest: object }).apexTest = {
    finishRace, traces, drawTraces, bench, finishDaily, judgeDaily, daily: () => dailyRun,
    remoteCars: () => (room ? [...room.cars].map(([id, c]) => ({ id, vehicle: c.vehicle.length, look: c.look })) : []),
    online: () => room && { me: room.me, tick: room.raceTick(), ping: room.ping, ids: room.othersIds(), others: [...room.others(performance.now())] },
    otherCarsKey: () => otherCarsKey,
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
    style: (json: string) => game?.set_style(json),
  };
}

setMode(mode);
showKeymap('keyboard');
syncSettings();
void boot().then(() => backgroundSync());
