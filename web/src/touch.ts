// On-screen driving controls for phones and tablets.
//
// Left thumb steers, right thumb drives. Steering is analogue: put a thumb down anywhere on the left side and slide
// it sideways, and the car turns in proportion, like a wheel (SLIDE). Phones can also steer by tilting (TILT), and
// the old pair of arrow buttons is still there for people who prefer it (BUTTONS). The pedals are two tall pads that
// a thumb can roll between without lifting, so going from brake to throttle out of a corner is one movement.

export type TouchSteer = 'slide' | 'tilt' | 'buttons';

export interface TouchOut {
  /// -1 full right .. 1 full left (the game's steering sign).
  steer: number;
  throttle: number;
  brake: number;
  shiftUp: boolean;
  shiftDown: boolean;
}

/// How far a thumb slides for full lock, in CSS pixels (smaller on small screens).
function slideRange(): number {
  return Math.max(56, Math.min(110, Math.min(innerWidth, innerHeight) * 0.2));
}
/// Slides shorter than this are a resting thumb, not a turn.
const DEAD_PX = 4;
/// Degrees of tilt for full lock.
const TILT_RANGE = 28;
/// Throttle comes in over this long, so a tap off a corner doesn't light up the rear tyres; brakes come in faster.
const THROTTLE_RAMP_S = 0.14;
const BRAKE_RAMP_S = 0.06;

/// Shape a raw -1..1 input so small slides are fine adjustments and the far end is full lock.
export function shapeSteer(raw: number): number {
  const a = Math.min(1, Math.abs(raw));
  return Math.sign(raw) * (0.45 * a + 0.55 * a * a);
}

/// Steering from a thumb's slide in pixels from where it landed (positive = right).
export function slideSteer(dx: number, range: number): number {
  const m = Math.max(0, Math.abs(dx) - DEAD_PX) / Math.max(1, range - DEAD_PX);
  return -shapeSteer(Math.sign(dx) * Math.min(1, m));
}

export class TouchControls {
  mode: TouchSteer = 'slide';
  private steerZone: HTMLElement;
  private pedals: HTMLElement;
  private ring: HTMLElement;
  private knob: HTMLElement;
  /// The thumb steering on the slide pad, and where it landed.
  private steerId: number | null = null;
  private anchor = 0;
  private slide = 0;
  /// Arrow buttons (BUTTONS mode) held down, by pointer.
  private arrows = new Map<number, 'left' | 'right'>();
  /// Arrow buttons (BUTTONS mode) held down via keyboard Enter/Space.
  private keyArrows = new Set<'left' | 'right'>();
  /// Which pedal each pedal thumb is on.
  private feet = new Map<number, 'gas' | 'brake' | null>();
  /// Pedals held down via keyboard Enter/Space.
  private keyFeet = new Set<'gas' | 'brake'>();
  private tilt = 0;
  private tiltZero: number | null = null;
  private tiltListening = false;
  private gas = 0;
  private brk = 0;
  private arrowSteer = 0;
  private up = false;
  private down = false;
  /// Last pedal touched, for a small buzz when a thumb lands on a different pedal.
  private lastPedal: 'gas' | 'brake' | null = null;
  /// Cached bounding rects measured on pointerdown and resize so pointermove causes zero reflows.
  private pedalRects: { kind: 'gas' | 'brake'; rect: DOMRect }[] = [];
  private steerRect: DOMRect | null = null;

  constructor(root: HTMLElement) {
    this.steerZone = root.querySelector<HTMLElement>('.t-steer')!;
    this.pedals = root.querySelector<HTMLElement>('.t-pedals')!;
    this.ring = root.querySelector<HTMLElement>('.t-ring')!;
    this.knob = root.querySelector<HTMLElement>('.t-knob')!;
    const z = this.steerZone;
    z.addEventListener('pointerdown', (e) => this.steerDown(e));
    z.addEventListener('pointermove', (e) => this.steerMove(e));
    for (const t of ['pointerup', 'pointercancel', 'lostpointercapture'] as const) z.addEventListener(t, (e) => this.steerUp(e));
    z.addEventListener('keydown', (e) => this.arrowKeyDown(e));
    z.addEventListener('keyup', (e) => this.arrowKeyUp(e));
    for (const b of qa<HTMLElement>(z, '[data-arrow]')) {
      b.addEventListener('blur', () => {
        const side = b.dataset.arrow as 'left' | 'right' | undefined;
        if (side && this.keyArrows.delete(side)) this.markArrows();
      });
    }
    const p = this.pedals;
    p.addEventListener('pointerdown', (e) => this.pedalAt(e, true));
    p.addEventListener('pointermove', (e) => this.pedalAt(e, false));
    for (const t of ['pointerup', 'pointercancel', 'lostpointercapture'] as const) p.addEventListener(t, (e) => this.pedalUp(e));
    p.addEventListener('keydown', (e) => this.pedalKeyDown(e));
    p.addEventListener('keyup', (e) => this.pedalKeyUp(e));
    for (const el of qa<HTMLElement>(p, '[data-pedal]')) {
      el.addEventListener('blur', () => {
        const kind = el.dataset.pedal as 'gas' | 'brake' | undefined;
        if (kind && this.keyFeet.delete(kind)) this.markPedals();
      });
    }
    for (const b of qa<HTMLElement>(root, '[data-shift]')) {
      const triggerShift = () => {
        if (b.dataset.shift === 'up') this.up = true;
        else this.down = true;
        buzz(8);
      };
      b.addEventListener('pointerdown', (e) => {
        e.preventDefault();
        triggerShift();
      });
      b.addEventListener('keydown', (e) => {
        if (!isActivateKey(e)) return;
        e.preventDefault();
        e.stopPropagation();
        if (!e.repeat) triggerShift();
      });
      b.addEventListener('keyup', (e) => {
        if (!isActivateKey(e)) return;
        e.preventDefault();
        e.stopPropagation();
      });
      b.addEventListener('click', (e) => {
        // Pointer taps already shift on pointerdown (click.detail >= 1); allow programmatic/AT clicks (detail === 0).
        if (e.detail === 0) triggerShift();
      });
    }
    for (const el of [z, p, ...qa<HTMLElement>(root, '[data-shift]')]) el.addEventListener('contextmenu', (e) => e.preventDefault());
    const onResize = () => {
      this.measurePedals();
      this.steerRect = this.steerZone.getBoundingClientRect?.() ?? null;
    };
    if (typeof window !== 'undefined') {
      window.addEventListener('resize', onResize);
      window.addEventListener('orientationchange', onResize);
    }
  }

  private measurePedals() {
    this.pedalRects = qa<HTMLElement>(this.pedals, '[data-pedal]').map((el) => ({
      kind: el.dataset.pedal as 'gas' | 'brake',
      rect: el.getBoundingClientRect(),
    }));
  }

  setMode(mode: TouchSteer) {
    this.mode = mode;
    this.steerZone.dataset.mode = mode;
    const hint = this.steerZone.querySelector('.t-hint');
    if (hint) hint.textContent = mode === 'tilt' ? 'TILT TO STEER · TAP HERE TO CENTRE' : 'SLIDE TO STEER';
    this.release();
    if (mode === 'tilt') this.listenTilt();
  }

  /// Show or hide the gear buttons (Fun mode shifts for you).
  showShift(on: boolean) {
    for (const b of qa<HTMLElement>(this.pedals.parentElement!, '[data-shift]')) b.hidden = !on;
  }

  /// Let go of everything (pause, blur, leaving the drive).
  release() {
    this.steerId = null;
    this.slide = 0;
    this.arrows.clear();
    this.keyArrows.clear();
    this.feet.clear();
    this.keyFeet.clear();
    this.gas = this.brk = this.arrowSteer = 0;
    this.tiltZero = null;
    this.ring.hidden = true;
    this.steerZone.classList.remove('steering');
    this.markPedals();
    this.markArrows();
  }

  /// Tilt needs permission on iOS, and only from a tap: ask from the button that turned it on.
  async askTilt(): Promise<boolean> {
    const D = (globalThis as { DeviceOrientationEvent?: { requestPermission?: () => Promise<string> } }).DeviceOrientationEvent;
    if (!D) return false;
    if (typeof D.requestPermission === 'function') {
      try {
        return (await D.requestPermission()) === 'granted';
      } catch {
        return false;
      }
    }
    return true;
  }

  /// The controls for this frame.
  read(dt: number): TouchOut {
    const want = (on: boolean) => (on ? 1 : 0);
    const onGas = this.keyFeet.has('gas') || [...this.feet.values()].includes('gas');
    const onBrake = this.keyFeet.has('brake') || [...this.feet.values()].includes('brake');
    this.gas = onGas ? Math.min(1, this.gas + dt / THROTTLE_RAMP_S) : 0;
    this.brk = onBrake ? Math.min(1, this.brk + dt / BRAKE_RAMP_S) : 0;
    let steer = 0;
    if (this.mode === 'slide') {
      steer = this.steerId === null ? 0 : slideSteer(this.slide, slideRange());
    } else if (this.mode === 'tilt') {
      steer = shapeSteer(Math.max(-1, Math.min(1, this.tilt / TILT_RANGE)));
    } else {
      // Buttons ease in like the keyboard does, and let go faster.
      const held = [...this.arrows.values(), ...this.keyArrows];
      const target = want(held.includes('left')) - want(held.includes('right'));
      const rate = target === 0 || Math.sign(target) !== Math.sign(this.arrowSteer) ? 5 : 2.6;
      this.arrowSteer += Math.max(-rate * dt, Math.min(rate * dt, target - this.arrowSteer));
      steer = this.arrowSteer;
    }
    const out = { steer, throttle: this.gas, brake: this.brk, shiftUp: this.up, shiftDown: this.down };
    this.up = this.down = false;
    return out;
  }

  private steerDown(e: PointerEvent) {
    e.preventDefault();
    if (this.mode === 'buttons') {
      const side = (e.target as HTMLElement).closest<HTMLElement>('[data-arrow]')?.dataset.arrow as 'left' | 'right' | undefined;
      if (!side) return;
      this.arrows.set(e.pointerId, side);
      try { this.steerZone.setPointerCapture?.(e.pointerId); } catch { /* synthetic pointer */ }
      this.markArrows();
      return;
    }
    if (this.mode === 'tilt') {
      // A tap on the left side while tilting sets "straight ahead" to how the phone is held now.
      this.tiltZero = null;
      buzz(6);
      return;
    }
    if (this.steerId !== null) return;
    this.steerId = e.pointerId;
    try { this.steerZone.setPointerCapture?.(e.pointerId); } catch { /* synthetic pointer */ }
    this.anchor = e.clientX;
    this.slide = 0;
    const r = this.steerZone.getBoundingClientRect();
    this.steerRect = r;
    this.ring.hidden = false;
    // The ring is as wide as full lock either way, so the knob reaches its edge at full lock.
    const size = `${Math.round(slideRange() * 2 + 56)}px`;
    this.ring.style.width = this.ring.style.height = size;
    this.ring.style.margin = `calc(${size} / -2) 0 0 calc(${size} / -2)`;
    this.steerZone.classList.add('steering');
    this.ring.style.left = `${e.clientX - r.left}px`;
    this.ring.style.top = `${e.clientY - r.top}px`;
    this.knob.style.transform = 'translate(-50%, -50%)';
  }

  private steerMove(e: PointerEvent) {
    if (e.pointerId !== this.steerId) return;
    const range = slideRange();
    // Sliding past full lock drags the centre along, so coming back always starts turning the other way at once.
    let dx = e.clientX - this.anchor;
    if (Math.abs(dx) > range) {
      this.anchor += dx - Math.sign(dx) * range;
      const r = this.steerRect ?? this.steerZone.getBoundingClientRect();
      this.ring.style.left = `${this.anchor - r.left}px`;
      dx = e.clientX - this.anchor;
    }
    this.slide = dx;
    this.knob.style.transform = `translate(calc(-50% + ${dx}px), -50%)`;
  }

  private steerUp(e: PointerEvent) {
    if (this.arrows.delete(e.pointerId)) {
      this.markArrows();
    }
    if (e.pointerId !== this.steerId) return;
    this.steerId = null;
    this.slide = 0;
    this.ring.hidden = true;
    this.steerZone.classList.remove('steering');
  }

  private arrowKeyDown(e: KeyboardEvent) {
    if (this.mode !== 'buttons' || !isActivateKey(e)) return;
    const side = (e.target as HTMLElement | null)?.closest?.<HTMLElement>('[data-arrow]')?.dataset.arrow as 'left' | 'right' | undefined;
    if (!side) return;
    e.preventDefault();
    e.stopPropagation();
    if (!this.keyArrows.has(side)) {
      this.keyArrows.add(side);
      this.markArrows();
    }
  }

  private arrowKeyUp(e: KeyboardEvent) {
    if (!isActivateKey(e)) return;
    const side = (e.target as HTMLElement | null)?.closest?.<HTMLElement>('[data-arrow]')?.dataset.arrow as 'left' | 'right' | undefined;
    if (!side || (this.mode !== 'buttons' && !this.keyArrows.has(side))) return;
    e.preventDefault();
    e.stopPropagation();
    if (this.keyArrows.delete(side)) this.markArrows();
  }

  private markArrows() {
    const held = new Set([...this.arrows.values(), ...this.keyArrows]);
    for (const b of qa<HTMLElement>(this.steerZone, '[data-arrow]')) b.classList.toggle('held', held.has(b.dataset.arrow as 'left' | 'right'));
  }

  /// Which pedal is under a thumb: the one it is over, or, between them, the nearer one.
  private pedalAt(e: PointerEvent, first: boolean) {
    if (first) {
      e.preventDefault();
      try { this.pedals.setPointerCapture?.(e.pointerId); } catch { /* synthetic pointer */ }
      this.measurePedals();
    } else if (!this.feet.has(e.pointerId)) {
      return;
    } else if (this.pedalRects.length === 0) {
      this.measurePedals();
    }
    let pick: 'gas' | 'brake' | null = null;
    let best = Infinity;
    for (const { kind, rect: r } of this.pedalRects) {
      const dx = Math.max(r.left - e.clientX, 0, e.clientX - r.right);
      const dy = Math.max(r.top - e.clientY, 0, e.clientY - r.bottom);
      const d = Math.hypot(dx, dy);
      if (d < best) {
        best = d;
        pick = kind;
      }
    }
    // A thumb that wanders well off the pads is resting, not pressing.
    if (best > 48) pick = null;
    if (this.feet.get(e.pointerId) === pick && !first) return;
    this.feet.set(e.pointerId, pick);
    if (pick && pick !== this.lastPedal) buzz(6);
    this.lastPedal = pick ?? this.lastPedal;
    this.markPedals();
  }

  private pedalUp(e: PointerEvent) {
    if (!this.feet.delete(e.pointerId)) return;
    this.markPedals();
  }

  private pedalKeyDown(e: KeyboardEvent) {
    if (!isActivateKey(e)) return;
    const kind = (e.target as HTMLElement | null)?.closest?.<HTMLElement>('[data-pedal]')?.dataset.pedal as 'gas' | 'brake' | undefined;
    if (!kind) return;
    e.preventDefault();
    e.stopPropagation();
    if (!this.keyFeet.has(kind)) {
      this.keyFeet.add(kind);
      if (kind !== this.lastPedal) buzz(6);
      this.lastPedal = kind;
      this.markPedals();
    }
  }

  private pedalKeyUp(e: KeyboardEvent) {
    if (!isActivateKey(e)) return;
    const kind = (e.target as HTMLElement | null)?.closest?.<HTMLElement>('[data-pedal]')?.dataset.pedal as 'gas' | 'brake' | undefined;
    if (!kind) return;
    e.preventDefault();
    e.stopPropagation();
    if (this.keyFeet.delete(kind)) this.markPedals();
  }

  private markPedals() {
    const on = new Set([...this.feet.values(), ...this.keyFeet]);
    for (const el of qa<HTMLElement>(this.pedals, '[data-pedal]')) el.classList.toggle('held', on.has(el.dataset.pedal as 'gas' | 'brake'));
  }

  private listenTilt() {
    if (this.tiltListening) return;
    this.tiltListening = true;
    addEventListener('deviceorientation', (ev) => {
      const e = ev as DeviceOrientationEvent;
      if (this.mode !== 'tilt' || e.beta === null || e.gamma === null) return;
      // Held landscape, turning the phone like a wheel is beta; held upright it is gamma.
      const angle = screen.orientation?.angle ?? (window as { orientation?: number }).orientation ?? 0;
      let a: number = angle === 90 ? e.beta : angle === -90 || angle === 270 ? -e.beta : e.gamma;
      if (this.tiltZero === null) this.tiltZero = a;
      a -= this.tiltZero;
      // Tilting the top of the screen right turns right (negative steer).
      this.tilt = -a;
    });
  }
}

/// Whether a keyboard event activates a focused button (Enter or Space).
function isActivateKey(e: KeyboardEvent): boolean {
  return e.key === 'Enter' || e.key === ' ' || e.code === 'Space' || e.code === 'Enter';
}

/// Every element under `root` matching `sel`, as an array.
function qa<T extends Element = Element>(root: ParentNode, sel: string): T[] {
  return Array.from(root.querySelectorAll<T>(sel) as unknown as ArrayLike<T>);
}

/// A tiny vibration where the device has one (Android); silent elsewhere.
export function buzz(ms: number) {
  try { navigator.vibrate?.(ms); } catch { /* not allowed here */ }
}
