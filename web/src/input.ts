// Controllers: response curves for gamepads, steering wheels and pedals (with a calibration that finds which axis
// is which), rumble on gamepads, and force feedback on Logitech wheels over WebHID.
//
// Browsers expose wheels as ordinary gamepads with no force feedback, so the steering pull reaches a wheel only
// through WebHID, which Chrome and Edge offer on a secure page. Logitech's driving wheels (Driving Force GT, G25,
// G27, G29 in PS mode) accept the classic force command: a constant force whose level the game updates many times
// a second. Other wheels still drive, without the pull.

export interface Curves {
  /// Gamepad stick: dead zone (share of travel), shape (1 linear, up to 3 gentle in the middle).
  deadzone: number;
  linearity: number;
  /// Pedal and trigger shape (1 linear; above 1 gentler at the start of the travel).
  throttleGamma: number;
  brakeGamma: number;
  /// Rumble and force-feedback strength, 0 to 1.
  feedback: number;
}

export const DEFAULT_CURVES: Curves = { deadzone: 0.08, linearity: 1.4, throttleGamma: 1, brakeGamma: 1.4, feedback: 0.7 };

/// One axis of a wheel or pedal set: which, and its raw value at rest and fully used.
export interface AxisMap {
  axis: number;
  rest: number;
  full: number;
}

export interface WheelMap {
  /// The device's id as the browser reports it (to match it when it is plugged in again).
  id: string;
  steer: AxisMap;
  /// Degrees from lock to lock the wheel turns, and that the car's steering should use (less: quicker steering).
  rangeDeg: number;
  carLockDeg: number;
  throttle: AxisMap;
  brake: AxisMap;
  clutch: AxisMap | null;
}

/// Shape a 0..1 input.
export function curve(x: number, gamma: number): number {
  const v = Math.min(1, Math.max(0, x));
  return Math.pow(v, Math.max(0.2, gamma));
}

/// A stick's -1..1 after its dead zone and shape.
export function stick(x: number, c: Curves): number {
  const a = Math.abs(x);
  if (a <= c.deadzone) return 0;
  const t = Math.min(1, (a - c.deadzone) / (1 - c.deadzone));
  return Math.sign(x) * Math.pow(t, Math.max(1, c.linearity));
}

/// A mapped axis's 0..1 (pedals) from its raw value.
export function axisAmount(raw: number, m: AxisMap): number {
  const span = m.full - m.rest;
  if (Math.abs(span) < 1e-3) return 0;
  return Math.min(1, Math.max(0, (raw - m.rest) / span));
}

/// A wheel's steer for the car, -1 (full right) to 1 (full left): the wheel's angle over half the car's lock.
export function wheelSteer(raw: number, w: WheelMap): number {
  // `full` is where the wheel read at full left lock during calibration.
  const span = w.steer.full - w.steer.rest;
  if (Math.abs(span) < 1e-3) return 0;
  const turned = ((raw - w.steer.rest) / span) * (w.rangeDeg / 2);
  return Math.min(1, Math.max(-1, turned / (w.carLockDeg / 2))) + 0;
}

export function looksLikeWheel(id: string): boolean {
  return /wheel|racing|g2[579]|g9[12]|g920|g923|driving force|t[35]00|t150|tmx|t248|fanatec|csl|moza|simucube|logitech.*c2[46]/i.test(id);
}

/**
 * Finds a wheel's axes: the player holds each control still, then moves it fully, and the axis that moved most
 * is taken. Steps: centre the wheel, turn it fully left, press the throttle, press the brake, press the clutch
 * (or skip).
 */
export class Calibration {
  static readonly STEPS = [
    'LET GO OF EVERYTHING, WHEEL CENTRED',
    'TURN THE WHEEL FULLY LEFT AND HOLD',
    'PRESS THE THROTTLE FULLY AND HOLD',
    'PRESS THE BRAKE FULLY AND HOLD',
    'PRESS THE CLUTCH FULLY AND HOLD (OR SKIP)',
  ];
  step = 0;
  private rest: number[] = [];
  private found: (AxisMap | null)[] = [];
  private used = new Set<number>();

  readonly id: string;

  constructor(id: string) {
    this.id = id;
  }

  get prompt(): string {
    return Calibration.STEPS[this.step] ?? 'DONE';
  }

  get done(): boolean {
    return this.step >= Calibration.STEPS.length;
  }

  /// Record this step from the pad's axes now. Answers an error to show, or null.
  next(axes: readonly number[], skip = false): string | null {
    if (this.step === 0) {
      this.rest = [...axes];
      this.step++;
      return null;
    }
    if (skip) {
      if (this.step !== 4) return 'ONLY THE CLUTCH CAN BE SKIPPED';
      this.found.push(null);
      this.step++;
      return null;
    }
    let best = -1;
    let moved = 0;
    axes.forEach((v, i) => {
      if (this.used.has(i)) return;
      const d = Math.abs(v - (this.rest[i] ?? 0));
      if (d > moved) { moved = d; best = i; }
    });
    if (best < 0 || moved < 0.25) return 'NOTHING MOVED ENOUGH: HOLD IT FULLY AND TRY AGAIN';
    this.used.add(best);
    this.found.push({ axis: best, rest: this.rest[best], full: axes[best] });
    this.step++;
    return null;
  }

  result(rangeDeg = 900, carLockDeg = 540): WheelMap | null {
    if (!this.done) return null;
    const [steer, throttle, brake, clutch] = this.found;
    if (!steer || !throttle || !brake) return null;
    return { id: this.id, steer, rangeDeg, carLockDeg, throttle, brake, clutch: clutch ?? null };
  }
}

/// What the car is doing, for rumble and force feedback (from the physics state).
export interface Feel {
  /// The wheel's self-aligning pull, about -1..1, positive turning it left.
  pull: number;
  /// Front suspension speed, m/s (road texture, kerbs).
  road: number;
  /// Bumps, g.
  bump: number;
  speed: number;
  /// Grip used per tyre (1 at the limit).
  grip: number[];
  abs: boolean;
}

/// Gamepad rumble: the heavy motor for kerbs, bumps and sliding, the light one for road texture and ABS.
export function rumble(f: Feel, strength: number): { strong: number; weak: number } {
  const slide = Math.max(0, Math.max(...f.grip) - 0.95) * 2;
  const strong = Math.min(1, slide * 0.6 + Math.abs(f.bump) * 0.5 + f.road * 0.6);
  const weak = Math.min(1, (f.abs ? 0.5 : 0) + f.road * 0.8 + Math.min(1, f.speed / 70) * 0.05);
  return { strong: strong * strength, weak: weak * strength };
}

/// Play rumble on a gamepad that has it (silently does nothing otherwise).
export function playRumble(p: Gamepad, r: { strong: number; weak: number }) {
  const act = (p as Gamepad & { vibrationActuator?: { playEffect?: (t: string, o: object) => Promise<unknown> } }).vibrationActuator;
  if (!act?.playEffect || (r.strong < 0.02 && r.weak < 0.02)) return;
  act.playEffect('dual-rumble', { duration: 120, strongMagnitude: r.strong, weakMagnitude: r.weak }).catch(() => {});
}

// ---------- Logitech wheels over WebHID ----------

const LOGITECH = 0x046d;
/// Driving Force GT, G25, G27, G29 (PS mode), Driving Force / Pro.
const LOGITECH_WHEELS = [0xc29a, 0xc299, 0xc29b, 0xc24f, 0xc294, 0xc298];

interface HidDevice {
  opened: boolean;
  productName: string;
  productId: number;
  open(): Promise<void>;
  close(): Promise<void>;
  sendReport(id: number, data: Uint8Array): Promise<void>;
}

export function hidAvailable(): boolean {
  return 'hid' in navigator && window.isSecureContext;
}

/**
 * Force feedback on a Logitech wheel: a constant force set from the car's steering pull, plus a little centring
 * at rest and texture from the road. `set` can be called every frame; it sends at most 60 updates a second, and
 * only when the force changed.
 */
export class LogitechFfb {
  private dev: HidDevice | null = null;
  private last = -1;
  private at = 0;
  private busy = false;

  get connected(): boolean {
    return !!this.dev?.opened;
  }

  get name(): string {
    return this.dev?.productName ?? '';
  }

  /// Ask the player to pick their wheel (needs a click). Answers an error to show, or null.
  async connect(): Promise<string | null> {
    if (!hidAvailable()) return 'This browser cannot talk to wheels directly (try Chrome or Edge).';
    const hid = (navigator as Navigator & { hid: { requestDevice(o: object): Promise<HidDevice[]> } }).hid;
    try {
      const [d] = await hid.requestDevice({ filters: LOGITECH_WHEELS.map((productId) => ({ vendorId: LOGITECH, productId })) });
      if (!d) return 'No wheel picked.';
      if (!d.opened) await d.open();
      this.dev = d;
      // Switch off the wheel's built-in autocentre spring: the game's force replaces it.
      await d.sendReport(0, Uint8Array.from([0xf5, 0, 0, 0, 0, 0, 0]));
      return null;
    } catch (e) {
      return `Couldn't open the wheel: ${e instanceof Error ? e.message : e}`;
    }
  }

  /// `force` from -1 (pull right) to 1 (pull left).
  set(force: number, now: number) {
    const d = this.dev;
    if (!d?.opened || this.busy || now - this.at < 16) return;
    // Level 0..255, 128 none. Logitech's level runs the other way round from ours.
    const level = Math.round(128 - Math.max(-1, Math.min(1, force)) * 127);
    if (level === this.last) return;
    this.last = level;
    this.at = now;
    this.busy = true;
    // Slot 1: download and play a constant force at `level`.
    d.sendReport(0, Uint8Array.from([0x11, 0x08, level, 0x80, 0, 0, 0]))
      .catch(() => { this.dev = null; })
      .finally(() => { this.busy = false; });
  }

  /// Stop the force (pause, menus, leaving).
  stop() {
    const d = this.dev;
    this.last = -1;
    if (d?.opened) d.sendReport(0, Uint8Array.from([0x13, 0, 0, 0, 0, 0, 0])).catch(() => {});
  }

  async disconnect() {
    this.stop();
    try { await this.dev?.close(); } catch { /* already gone */ }
    this.dev = null;
  }
}

/// The steering force to send a wheel: the car's pull, a centring spring at low speed (where the tyres give
/// little), road texture, all scaled by the player's strength.
export function wheelForce(f: Feel, steerNow: number, strength: number, t: number): number {
  const slow = Math.max(0, 1 - f.speed / 8);
  const spring = -steerNow * 0.35 * slow;
  const texture = Math.sin(t * 0.09) * Math.min(0.15, f.road * 0.4) + f.bump * 0.15;
  return Math.max(-1, Math.min(1, (f.pull * 0.8 + spring + texture) * strength));
}
