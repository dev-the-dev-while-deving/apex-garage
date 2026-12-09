// The garage: pick a part for each slot (built-in or imported), see the robot driver's figures for the fitted car
// next to the new build, and fit the parts. All checking and fitting is done by the same Rust validator and
// physics as everything else, through the physics worker.

import { classOf } from './classes.ts';

/// A part file (see docs/spec-format.md). Only the fields the garage reads.
export interface PartFile {
  id: string;
  name: string;
  description?: string;
  component: { type: string; axle?: string };
}

/// A stock car (see docs/spec-format.md). Only the fields the garage reads.
interface CarFile {
  id: string;
  name: string;
  description?: string;
}

/// One value a part changes (crates/web-sim/src/garage.rs `part_changes`).
interface Change {
  field: string;
  before: unknown;
  after: unknown;
}

const UNITS: [string, string][] = [
  ['_n_per_m', ' (N/m)'], ['_ns_per_m', ' (N·s/m)'], ['_kgm2', ' (kg·m²)'], ['_mj_per_kg', ' (MJ/kg)'], ['_kg', ' (kg)'],
  ['_m2', ' (m²)'], ['_mm', ' (mm)'], ['_nm', ' (Nm)'], ['_deg', ' (°)'], ['_pct', ' (%)'], ['_rpm', ' (rpm)'],
  ['_in', ' (in)'], ['_m', ' (m)'], ['_s', ' (s)'], ['_n', ' (N)'],
];

/// "spring_rate_n_per_m" → "Spring rate (N/m)".
function fieldLabel(f: string): string {
  let unit = '';
  for (const [suffix, u] of UNITS) {
    if (f.endsWith(suffix)) { f = f.slice(0, -suffix.length); unit = u; break; }
  }
  const words = f.replace(/_/g, ' ');
  return words.charAt(0).toUpperCase() + words.slice(1) + unit;
}

function fmt(v: unknown): string {
  if (typeof v === 'number') return Math.abs(v) >= 100 ? Math.round(v).toLocaleString('en') : String(+v.toFixed(3));
  if (Array.isArray(v)) return v.length > 2 ? `${fmt(v[0])} … ${fmt(v[v.length - 1])} (${v.length})` : v.map(fmt).join(', ');
  if (v == null) return '-';
  return String(v).replace(/_/g, ' ');
}

function pct(a: unknown, b: unknown): string {
  if (typeof a !== 'number' || typeof b !== 'number' || a === 0) return '';
  const d = ((b - a) / Math.abs(a)) * 100;
  return Math.abs(d) < 0.5 ? '' : ` (${d > 0 ? '+' : ''}${d.toFixed(0)}%)`;
}

/// One part in the garage, built in or imported, with its file text. A per-car upgrade is kept as an entry too,
/// with its file in `upgrade`, so builds, saved builds and shared builds carry it by id like any part.
interface Entry {
  part: PartFile;
  text: string;
  imported: boolean;
  upgrade?: UpgradeFile;
}

/// A per-car upgrade file (docs/spec-format.md, upgrades/). Only the fields the garage reads.
interface UpgradeFile {
  id: string;
  name: string;
  description?: string;
  category: string;
  group: string;
  fits: string[];
}

/// Upgrades sit in a build under `up.<group>`, one per group.
const UP = 'up.';
const CATEGORY_LABELS: [string, string][] = [
  ['tyres', 'TYRES'], ['engine', 'ENGINE'], ['aero', 'AERO'], ['body', 'BODY'], ['wheels', 'WHEELS'],
  ['suspension', 'SUSPENSION'], ['brakes', 'BRAKES'], ['exhaust', 'EXHAUST'],
];
const GROUP_LABELS: Record<string, string> = {
  splitter: 'FRONT SPLITTER', wing: 'REAR WING', roof: 'ROOF SPOILER', diffuser: 'DIFFUSER', skirts: 'SIDE SKIRTS',
  bonnet: 'BONNET', arches: 'ARCHES', weight: 'WEIGHT', tyres: 'TYRES', engine: 'ENGINE', brakes: 'BRAKES', wheels: 'WHEELS', suspension: 'RIDE HEIGHT', exhaust: 'EXHAUST',
};

/// The garage's figures for one build (crates/web-sim/src/garage.rs `performance`).
export interface Perf {
  pi: number;
  /// Estimated flying lap of the class circuit: the clearest single measure of what an upgrade does.
  lap_s: number;
  class: string;
  mass_kg: number;
  front_weight_pct: number;
  peak_power_kw: number;
  peak_power_rpm: number;
  peak_torque_nm: number;
  kw_per_tonne: number;
  zero_to_100_kmh_s: number | null;
  quarter_mile_s: number | null;
  top_speed_kmh: number;
  braking_100_0_m: number;
  max_lateral_g: number;
  roll_deg_per_g: number | null;
  max_squat_deg: number;
  max_dive_deg: number;
}

interface CheckReport {
  ok: boolean;
  id?: string;
  name?: string;
  slot?: string;
  errors: { path: string; message: string }[];
  warnings: { path: string; message: string }[];
  published: number;
  measured: number;
  estimated: number;
}

/// The upload checker's test drive (`test_drive` in crates/web-sim/src/garage.rs).
interface DriveReport {
  ok: boolean;
  errors: string[];
  warnings: string[];
  figures: { key: string; before: number | null; after: number | null }[];
}

/// The test drive's figures as the report shows them: label and format.
const DRIVE_FIGURES: Record<string, [string, (v: number) => string]> = {
  zero_to_100_kmh_s: ['0-100 KM/H', (v) => `${v.toFixed(1)} s`],
  top_speed_kmh: ['TOP SPEED', (v) => `${v.toFixed(0)} km/h`],
  braking_100_0_m: ['100-0 KM/H', (v) => `${v.toFixed(1)} m`],
  max_lateral_g: ['CORNERING', (v) => `${v.toFixed(2)} g`],
};

/// Slot name for a part: its type, plus the axle for per-axle parts (matches `Component::slot` in Rust).
export const slotOf = (p: PartFile) => (p.component.axle ? `${p.component.type}.${p.component.axle}` : p.component.type);

const SLOT_LABELS: Record<string, string> = {
  engine: 'ENGINE', exhaust: 'EXHAUST', transmission: 'GEARBOX', differential: 'DIFFERENTIAL',
  'tyre.front': 'FRONT TYRES', 'tyre.rear': 'REAR TYRES', 'suspension.front': 'FRONT SUSPENSION',
  'suspension.rear': 'REAR SUSPENSION', 'brakes.front': 'FRONT BRAKES', 'brakes.rear': 'REAR BRAKES',
  steering: 'STEERING', aero: 'AERO', body: 'BODY',
};
const SLOT_ORDER = Object.keys(SLOT_LABELS);
/// The part of the car the showroom camera moves in on for each part swap (see `focus_showroom`).
const SLOT_FOCUS: Record<string, string> = {
  engine: 'engine', exhaust: 'exhaust', 'tyre.front': 'tyres', 'tyre.rear': 'tyres', 'suspension.front': 'suspension',
  'suspension.rear': 'suspension', 'brakes.front': 'brakes', 'brakes.rear': 'brakes', aero: 'wing',
};
/// One entry of the upgrade menu.
interface MenuItem {
  /// The build key it sets (`up.<group>` for the car's own upgrades, else the part slot).
  key: string;
  label: string;
  verb: 'UPGRADE' | 'SWAP';
  /// The part the showroom camera moves in on when it is open.
  focus: string;
  choices: [string, string][];
}

/// Which way is better for a figure: -1 lower is better, 1 higher is better, 0 neither.
const METRICS: { key: keyof Perf | 'best'; label: string; digits: number; better: number; unit?: string }[] = [
  { key: 'pi', label: 'CLASS', digits: 0, better: 1 },
  { key: 'lap_s', label: 'TEST LAP (S)', digits: 2, better: -1 },
  { key: 'mass_kg', label: 'MASS (KG)', digits: 0, better: -1 },
  { key: 'front_weight_pct', label: 'ON FRONT AXLE (%)', digits: 1, better: 0 },
  { key: 'peak_power_kw', label: 'PEAK POWER (KW)', digits: 0, better: 1 },
  { key: 'peak_torque_nm', label: 'PEAK TORQUE (NM)', digits: 0, better: 1 },
  { key: 'kw_per_tonne', label: 'KW PER TONNE', digits: 0, better: 1 },
  { key: 'zero_to_100_kmh_s', label: '0-100 KM/H (S)', digits: 2, better: -1 },
  { key: 'quarter_mile_s', label: 'QUARTER MILE (S)', digits: 2, better: -1 },
  { key: 'top_speed_kmh', label: 'TOP SPEED (KM/H)', digits: 0, better: 1 },
  { key: 'braking_100_0_m', label: '100-0 BRAKING (M)', digits: 1, better: -1 },
  { key: 'max_lateral_g', label: 'MAX CORNERING (G)', digits: 2, better: 1 },
  { key: 'roll_deg_per_g', label: 'BODY ROLL (°/G)', digits: 2, better: 0 },
  { key: 'max_squat_deg', label: 'SQUAT, LAUNCH (°)', digits: 2, better: 0 },
  { key: 'max_dive_deg', label: 'DIVE, BRAKING (°)', digits: 2, better: 0 },
  { key: 'best', label: 'YOUR BEST LAP', digits: 2, better: -1 },
];

/// A short stable id for a build, from its finished vehicle file, so each build keeps its own ghost.
function hashId(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return `b${(h >>> 0).toString(36)}`;
}

function load<T>(key: string, fallback: T): T {
  try {
    const v = localStorage.getItem(key);
    return v ? (JSON.parse(v) as T) : fallback;
  } catch {
    return fallback;
  }
}

function keep(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* private mode or full: lasts for this visit */
  }
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text = ''): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

type Call = (op: string, a?: string, b?: string) => Promise<string>;
type Build = Record<string, string>;

/// What the rest of the page needs to know about the fitted car.
export interface Fitted {
  vehicle: string; // the finished vehicle file
  buildId: string;
  summary: string; // one line for the title screen
  name: string;
  /// Uses the player's own (imported) parts: the car races unrated online and stays off leaderboards.
  custom: boolean;
}

export class Garage {
  private entries = new Map<string, Entry>();
  private cars: { car: CarFile; text: string }[] = [];
  private car: string = load('apex.car', '');
  private pendingCar = '';
  private fitted: Build = load('apex.build', {});
  private pending: Build = {};
  private perf = new Map<string, Promise<Perf>>();
  private vehicles = new Map<string, Promise<string>>();
  private shown = 0;
  mode = 'fun';

  /// Shows a car file on the garage turntable.
  onPreviewCar: (car: string, name: string) => void = () => {};
  /// The part the upgrade menu has open ('' for none), for the showroom camera to move in on.
  onFocus: (part: string) => void = () => {};
  /// The build on the bench changed (for the dyno).
  onBench: () => void = () => {};
  /// The figures of the build on show (the car and parts being looked at), once the physics has measured them.
  onFigures: (p: Perf) => void = () => {};

  constructor(private call: Call, private onFit: (f: Fitted) => void) {}

  /// Load the catalogue and any imported parts, then report the fitted build.
  async init() {
    this.cars = (JSON.parse(await this.call('cars')) as CarFile[]).map((car) => ({ car, text: JSON.stringify(car) }));
    if (!this.cars.some((c) => c.car.id === this.car)) this.car = this.cars[0]?.car.id ?? '';
    this.pendingCar = this.car;
    const builtIn = JSON.parse(await this.call('catalogue')) as PartFile[];
    for (const p of builtIn) this.entries.set(p.id, { part: p, text: JSON.stringify(p), imported: false });
    for (const { car } of this.cars) {
      for (const u of JSON.parse(await this.call('upgrades', car.id)) as UpgradeFile[]) {
        const part = { id: u.id, name: u.name, description: u.description, component: { type: `upgrade:${u.group}` } };
        this.entries.set(u.id, { part, text: JSON.stringify(u), imported: false, upgrade: u });
      }
    }
    const imported = load<Record<string, string>>('apex.parts', {});
    for (const text of Object.values(imported)) {
      try {
        const p = JSON.parse(text) as PartFile;
        this.entries.set(p.id, { part: p, text, imported: true });
      } catch {
        /* a damaged saved part is skipped */
      }
    }
    // Forget fitted parts that are no longer available.
    for (const [slot, id] of Object.entries(this.fitted)) if (!this.entries.has(id)) delete this.fitted[slot];
    this.pending = { ...this.fitted };
    await this.report();
  }

  /// Builds are keyed by car and parts. The standard car keeps the plain key so its saved ghosts still match.
  private key = (b: Build, car = this.carOf(b)) => JSON.stringify(Object.entries(b).sort()) + (car === this.cars[0]?.car.id ? '' : `@${car}`);

  /// Which car a build is on: the pending build is on the pending car.
  private carOf(b: Build): string {
    return b === this.pending ? this.pendingCar : this.car;
  }

  private carText(id: string): string {
    return this.cars.find((c) => c.car.id === id)?.text ?? '';
  }

  private carName(id: string): string {
    return this.cars.find((c) => c.car.id === id)?.car.name ?? 'Car';
  }

  private static readonly CACHE_CAP = 24;

  private lruGet<V>(map: Map<string, V>, k: string): V | undefined {
    const v = map.get(k);
    if (v !== undefined) {
      map.delete(k);
      map.set(k, v);
    }
    return v;
  }

  private lruSet<V>(map: Map<string, V>, k: string, v: V) {
    if (map.has(k)) map.delete(k);
    map.set(k, v);
    while (map.size > Garage.CACHE_CAP) {
      const oldest = map.keys().next().value;
      if (oldest === undefined) break;
      map.delete(oldest);
    }
  }

  private vehicleFor(b: Build): Promise<string> {
    const k = this.key(b);
    let v = this.lruGet(this.vehicles, k);
    if (!v) {
      // Part swaps first, then the car's own upgrades, which change the car as it then is.
      const ids = [...Object.entries(b).filter(([s]) => !s.startsWith(UP)), ...Object.entries(b).filter(([s]) => s.startsWith(UP))];
      const parts = ids.map(([, id]) => this.entries.get(id)!.text);
      v = this.call('build', this.carText(this.carOf(b)), `[${parts.join(',')}]`);
      this.lruSet(this.vehicles, k, v);
      v.catch(() => this.vehicles.delete(k));
    }
    return v;
  }

  private perfFor(b: Build): Promise<Perf> {
    const k = this.key(b);
    let p = this.lruGet(this.perf, k);
    if (!p) {
      p = this.vehicleFor(b).then((v) => this.call('performance', v)).then((t) => JSON.parse(t) as Perf);
      this.lruSet(this.perf, k, p);
      p.catch(() => this.perf.delete(k));
    }
    return p;
  }

  private async idFor(b: Build): Promise<string> {
    if (Object.keys(b).length) return hashId(await this.vehicleFor(b));
    const car = this.carOf(b);
    return car === this.cars[0]?.car.id ? 'stock' : `stock-${car}`;
  }

  private nameOf(b: Build): string {
    const names = [...SLOT_ORDER.filter((s) => b[s]), ...Object.keys(b).filter((s) => s.startsWith(UP))]
      .map((s) => this.entries.get(b[s])!.part.name);
    return names.length ? names.join(' · ') : 'Stock';
  }

  private async report() {
    const vehicle = await this.vehicleFor(this.fitted);
    const p = await this.perfFor(this.fitted);
    const ps = Math.round(p.peak_power_kw * 1.35962);
    this.onFit({
      vehicle,
      buildId: await this.idFor(this.fitted),
      name: this.carName(this.car).toUpperCase() + (Object.keys(this.fitted).length ? ' · MODIFIED' : ''),
      custom: this.usesImported(this.fitted),
      summary: `${ps} PS · ${Math.round(p.peak_torque_nm)} Nm · ${Math.round(p.mass_kg).toLocaleString('en')} kg · ${this.nameOf(this.fitted)}`,
    });
  }

  /// Draw the garage screen.
  open() {
    this.pending = { ...this.fitted };
    this.pendingCar = this.car;
    this.render();
  }

  private slots(): string[] {
    const set = new Set(['engine', 'exhaust']);
    for (const e of this.entries.values()) if (!e.upgrade) set.add(slotOf(e.part));
    return [...set].sort((a, b) => SLOT_ORDER.indexOf(a) - SLOT_ORDER.indexOf(b));
  }

  /// Upgrades only fit their own car: drop the ones that don't fit the car on the bench.
  private keepFitting(b: Build, car: string) {
    for (const [s, id] of Object.entries(b)) {
      const u = this.entries.get(id)?.upgrade;
      if (u && u.fits.length && !u.fits.includes(car)) delete b[s];
    }
  }

  /// Show the build on the bench on the turntable, upgrades and all (the stock car if it can't be built).
  private preview() {
    if (!this.pendingCar) return;
    const name = this.carName(this.pendingCar);
    const ticket = ++this.previewed;
    this.vehicleFor(this.pending)
      .catch(() => this.carText(this.pendingCar))
      .then((v) => { if (ticket === this.previewed) this.onPreviewCar(v, name); });
  }
  private previewed = 0;

  /// Everything that can be changed on the car on the bench, as menu entries: its own upgrades (one per group,
  /// in category order), then the general part swaps.
  private menuItems(): MenuItem[] {
    const items: MenuItem[] = [];
    const mine = [...this.entries.values()].filter((e) => e.upgrade && (!e.upgrade.fits.length || e.upgrade.fits.includes(this.pendingCar)));
    for (const [cat] of CATEGORY_LABELS) {
      const inCat = mine.filter((e) => e.upgrade!.category === cat);
      for (const g of new Set(inCat.map((e) => e.upgrade!.group))) {
        const choices = inCat.filter((e) => e.upgrade!.group === g).map((e): [string, string] => [e.part.id, e.part.name.toUpperCase()]);
        items.push({ key: UP + g, label: GROUP_LABELS[g] ?? g.toUpperCase(), verb: 'UPGRADE', focus: g, choices: [['', 'STOCK'], ...choices] });
      }
    }
    for (const slot of this.slots()) {
      const choices: [string, string][] = [['', 'STOCK']];
      for (const e of this.entries.values()) {
        if (!e.upgrade && slotOf(e.part) === slot) choices.push([e.part.id, (e.imported ? '★ ' : '') + e.part.name.toUpperCase()]);
      }
      items.push({ key: slot, label: SLOT_LABELS[slot] ?? slot.toUpperCase(), verb: 'SWAP', focus: SLOT_FOCUS[slot] ?? '', choices });
    }
    return items;
  }

  /// The menu: one row per thing to change, showing what is on the car now. Picking one opens it.
  private renderMenu(host: HTMLElement, items: MenuItem[]) {
    let verb = '';
    for (const it of items) {
      if (it.verb !== verb) {
        verb = it.verb;
        host.append(el('h2', 'label g-upgrades-head', verb === 'UPGRADE' ? 'MADE FOR THIS CAR' : 'SWAP PARTS'));
      }
      const chosen = this.pending[it.key] ?? '';
      const now = it.choices.find(([id]) => id === chosen)?.[1] ?? 'STOCK';
      const row = el('button', 'btn g-menu-row');
      row.dataset.key = it.key;
      const left = el('span', 'stack-4');
      left.append(el('span', '', `${it.verb} ${it.label}`), el('span', 'label' + (chosen ? ' accent' : ''), now));
      row.append(left, el('span', 'g-menu-go', '›'));
      row.onclick = () => this.openItem(it.key);
      host.append(row);
    }
  }

  /// One entry opened: its choices, what the chosen one changes, and a way back to the menu.
  private renderDetail(host: HTMLElement, it: MenuItem) {
    const back = el('button', 'btn small g-back', '‹ ALL UPGRADES');
    back.onclick = () => this.openItem('');
    host.append(back);
    const card = el('div', 'card stack-8 g-upgrade');
    card.append(el('h2', 'h1 g-detail-title', `${it.verb} ${it.label}`));
    const opts = el('div', 'stack-8 g-choices');
    opts.setAttribute('role', 'radiogroup');
    opts.setAttribute('aria-label', it.label);
    const chosen = this.pending[it.key] ?? '';
    for (const [id, text] of it.choices) {
      const b = el('button', 'btn g-choice');
      b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', String(chosen === id));
      const fittedNow = this.pendingCar === this.car && (this.fitted[it.key] ?? '') === id;
      b.append(el('span', '', text), el('span', 'label', chosen === id ? 'ON THE CAR' : fittedNow ? 'FITTED' : ''));
      b.onclick = () => {
        if (id) this.pending[it.key] = id;
        else delete this.pending[it.key];
        this.render();
        document.querySelector<HTMLElement>('#g-slots .g-choice[aria-checked="true"]')?.focus();
      };
      opts.append(b);
    }
    card.append(opts);
    const e = chosen ? this.entries.get(chosen) : null;
    card.append(el('p', 'body', e ? (e.part.description ?? '') : 'As the car left the factory.'));
    if (e) {
      const list = el('div', 'stack-4');
      card.append(list);
      void this.changes(e.text, list);
    }
    if (e?.imported) {
      const rm = el('button', 'btn small', 'REMOVE THIS IMPORTED PART');
      rm.onclick = () => this.remove(e.part.id);
      card.append(rm);
    }
    host.append(card);
  }

  /// Open one menu entry ('' goes back to the menu); the showroom camera moves in on its part.
  openItem(key: string) {
    if (!key && !this.opened) return this.onFocus('');
    const from = this.opened;
    this.opened = key;
    this.render();
    document.querySelector<HTMLElement>(key ? '#g-slots .g-back' : `#g-slots [data-key="${from}"]`)?.focus();
  }
  private opened = '';

  private render() {
    this.keepFitting(this.pending, this.pendingCar);
    this.preview();
    this.onBench();
    const host = document.getElementById('g-slots')!;
    host.replaceChildren();
    if (this.cars.length > 1) {
      // The showroom's ◀ ▶ pick the car; this list stays for small screens and screen readers.
      const card = el('div', 'card stack-8 g-car-pick');
      card.append(el('h2', 'label', 'CAR'));
      const opts = el('div', 'slot-opts');
      opts.setAttribute('role', 'radiogroup');
      opts.setAttribute('aria-label', 'Car');
      for (const { car } of this.cars) {
        const b = el('button', 'chip-btn', car.name.toUpperCase());
        b.setAttribute('role', 'radio');
        b.setAttribute('aria-checked', String(this.pendingCar === car.id));
        b.onclick = () => {
          this.pendingCar = car.id;
          this.render();
        };
        opts.append(b);
      }
      card.append(opts, el('p', 'body', this.cars.find((c) => c.car.id === this.pendingCar)?.car.description ?? ''));
      host.append(card);
    }
    const items = this.menuItems();
    const open = items.find((it) => it.key === this.opened);
    if (!open) this.opened = '';
    if (open) this.renderDetail(host, open);
    else this.renderMenu(host, items);
    this.onFocus(open?.focus ?? '');
    void this.compare();
  }

  /// List what a part changes on the car being built, value by value.
  private async changes(part: string, host: HTMLElement) {
    try {
      const rows = JSON.parse(await this.call('changes', this.carText(this.pendingCar), part)) as Change[];
      for (const r of rows) {
        const row = el('div', 'kv tight');
        row.append(el('span', '', fieldLabel(r.field)), el('span', 'strong', `${fmt(r.before)} → ${fmt(r.after)}${pct(r.before, r.after)}`));
        host.append(row);
      }
    } catch {
      /* the comparison table still shows the build's figures */
    }
  }

  private async compare() {
    const ticket = ++this.shown;
    const status = document.getElementById('g-status')!;
    const fitBtn = document.getElementById('g-fit') as HTMLButtonElement;
    const same = this.key(this.pending) === this.key(this.fitted);
    fitBtn.textContent = this.pendingCar === this.car ? 'FIT PARTS' : 'TAKE THIS CAR';
    fitBtn.disabled = true;
    status.textContent = 'TESTING…';
    try {
      const [a, b, ida, idb] = await Promise.all([
        this.perfFor(this.fitted), this.perfFor(this.pending), this.idFor(this.fitted), this.idFor(this.pending),
      ]);
      if (ticket !== this.shown) return;
      this.table(a, b, ida, idb);
      this.onFigures(b);
      status.textContent = same ? 'NO CHANGES' : '';
      fitBtn.disabled = same;
    } catch (err) {
      if (ticket !== this.shown) return;
      status.textContent = 'THIS BUILD DOES NOT PASS';
      const host = document.getElementById('g-compare')!;
      host.replaceChildren(el('p', 'issue err', String(err instanceof Error ? err.message : err)));
    }
  }

  private bestLap(buildId: string): number | null {
    return load<{ time?: number } | null>(`apex.ghost.${buildId}.${this.mode}`, null)?.time ?? null;
  }

  private table(a: Perf, b: Perf, ida: string, idb: string) {
    const host = document.getElementById('g-compare')!;
    host.replaceChildren();
    for (const m of METRICS) {
      const va = m.key === 'best' ? this.bestLap(ida) : (a[m.key] as number | null);
      const vb = m.key === 'best' ? this.bestLap(idb) : (b[m.key] as number | null);
      const row = el('div', 'g-row');
      const f = (v: number | null) => (v == null ? '-' : m.key === 'pi' ? `${classOf(v)} ${v}` : v.toFixed(m.digits));
      row.append(el('span', '', m.key === 'best' ? `${m.label} (${this.mode.toUpperCase()})` : m.label), el('span', '', f(va)), el('span', '', f(vb)));
      const d = va != null && vb != null ? vb - va : null;
      const cell = el('span', '', d == null || Math.abs(d) < Math.pow(10, -m.digits) / 2 ? '' : `${d > 0 ? '+' : ''}${d.toFixed(m.digits)}`);
      if (d && m.better) cell.className = Math.sign(d) === m.better ? 'better' : 'worse';
      row.append(cell);
      host.append(row);
    }
  }

  /// Fit the new build.
  async fit() {
    this.fitted = { ...this.pending };
    this.car = this.pendingCar;
    keep('apex.build', this.fitted);
    keep('apex.car', this.car);
    await this.report();
    this.render();
  }

  stock() {
    this.pending = {};
    this.render();
  }

  /// The fitted build: its car and parts (for saving to the collection).
  current(): { car: string; build: Build } {
    return { car: this.car, build: { ...this.fitted } };
  }

  /// Put a saved build on: its car, and those of its parts that are still available.
  async load(car: string, build: Build) {
    if (!this.cars.some((c) => c.car.id === car)) throw new Error('That car is no longer in the garage.');
    const missing = Object.values(build).filter((id) => !this.entries.has(id));
    this.car = this.pendingCar = car;
    this.fitted = Object.fromEntries(Object.entries(build).filter(([, id]) => this.entries.has(id)));
    this.pending = { ...this.fitted };
    keep('apex.build', this.fitted);
    keep('apex.car', this.car);
    await this.report();
    if (missing.length) throw new Error(`${missing.length} part${missing.length > 1 ? 's are' : ' is'} no longer available and was left off.`);
  }

  /// Vehicle files for the dyno: the fitted build, and the build on the bench (if different).
  async benchVehicles(): Promise<{ fitted: string; pending: string | null }> {
    const fitted = await this.vehicleFor(this.fitted);
    const same = this.key(this.pending) === this.key(this.fitted);
    return { fitted, pending: same ? null : await this.vehicleFor(this.pending) };
  }

  /// The files of the imported parts a build uses, by id (built-in parts travel by id alone).
  importedTexts(build: Build): Record<string, string> {
    const out: Record<string, string> = {};
    for (const id of Object.values(build)) {
      const e = this.entries.get(id);
      if (e?.imported) out[id] = e.text;
    }
    return out;
  }

  /// The fitted build's class and performance index (measured by the physics worker).
  async fittedClass(): Promise<{ pi: number; cls: string } | null> {
    try {
      const p = await this.perfFor(this.fitted);
      return { pi: p.pi, cls: p.class };
    } catch {
      return null;
    }
  }

  /// The stock cars' ids, in the garage's order.
  /// Show the next (+1) or previous (-1) car in the showroom.
  stepCar(dir: number) {
    if (!this.cars.length) return;
    const i = Math.max(0, this.cars.findIndex((c) => c.car.id === this.pendingCar));
    this.pendingCar = this.cars[(i + dir + this.cars.length) % this.cars.length].car.id;
    this.render();
  }

  /// The car on show: its place in the line-up and its description.
  onShow(): { index: number; count: number; description: string } {
    const i = Math.max(0, this.cars.findIndex((c) => c.car.id === this.pendingCar));
    return { index: i, count: this.cars.length, description: this.cars[i]?.car.description ?? '' };
  }

  /// Whether the car or parts on show differ from what is fitted.
  changed(): boolean {
    return this.pendingCar !== this.car || this.key(this.pending) !== this.key(this.fitted);
  }

  carIds(): string[] {
    return this.cars.map((c) => c.car.id);
  }

  /// Whether a stock car is in the garage.
  hasCar(id: string): boolean {
    return this.cars.some((c) => c.car.id === id);
  }

  /// Take in part files that came with a shared build: each is checked by the validator, and those that pass are
  /// kept like imported parts. A part whose id is already known is not replaced. Answers the reasons any were
  /// refused.
  async adopt(parts: Record<string, string>): Promise<string[]> {
    const refused: string[] = [];
    for (const [id, text] of Object.entries(parts)) {
      if (this.entries.has(id)) continue;
      const r = JSON.parse(await this.call('check', text)) as CheckReport;
      if (!r.ok || r.id !== id || !r.slot) {
        refused.push(`${r.name ?? id}: ${r.errors[0]?.message ?? 'its id does not match the build'}`);
        continue;
      }
      this.entries.set(id, { part: JSON.parse(text) as PartFile, text, imported: true });
      const saved = load<Record<string, string>>('apex.parts', {});
      saved[id] = text;
      keep('apex.parts', saved);
    }
    if (Object.keys(parts).length) this.render();
    return refused;
  }

  /// The fitted car's file text and whether it is stock (no parts fitted), for comparing with its published figures.
  fittedCar(): { text: string; name: string; stock: boolean } | null {
    const c = this.cars.find((x) => x.car.id === this.car);
    return c ? { text: c.text, name: c.car.name, stock: Object.keys(this.fitted).length === 0 } : null;
  }

  /// A stock car's name, for lists.
  nameOfCar(id: string): string {
    return this.carName(id);
  }

  /// A build's one-line summary of its parts.
  partsLine(build: Build): string {
    return this.nameOf(Object.fromEntries(Object.entries(build).filter(([, id]) => this.entries.has(id))));
  }

  private remove(id: string) {
    this.entries.delete(id);
    const saved = load<Record<string, string>>('apex.parts', {});
    delete saved[id];
    keep('apex.parts', saved);
    for (const b of [this.pending, this.fitted]) for (const [s, v] of Object.entries(b)) if (v === id) delete b[s];
    keep('apex.build', this.fitted);
    void this.report();
    this.render();
  }

  /// The car on the garage floor, for the AI prompt: its id, name and file.
  promptCar(): { id: string; name: string; text: string } {
    const id = this.pendingCar || this.car;
    return { id, name: this.carName(id), text: this.carText(id) };
  }

  /// Import part files (see `check`).
  async import(files: FileList | File[]) {
    const items = [];
    for (const file of Array.from(files)) items.push({ name: file.name, text: await file.text() });
    await this.check(items);
  }

  /// Check parts in three stages and keep the ones that pass in this browser, put on the car (not yet fitted) so
  /// their effect shows straight away: 1 the format (the file reads as a part), 2 the physical limits (the
  /// validator's ranges and provenance), 3 a test drive (the robot driver drives the car with the part, and the
  /// physics must still hold: see `test_drive` in crates/web-sim/src/garage.rs). Answers how many were added.
  async check(items: { name: string; text: string }[]): Promise<number> {
    const box = document.getElementById('g-report')!;
    box.hidden = false;
    box.replaceChildren(el('h2', 'label', 'PART CHECK'));
    let added = 0;
    for (const { name, text } of items) {
      const r = JSON.parse(await this.call('check', text)) as CheckReport;
      const head = el('div', 'kv tight');
      const verdict = el('span', 'label', 'CHECKING…');
      head.append(el('span', 'strong', r.name ?? name), verdict);
      box.append(head);
      const stage = (n: number, label: string, ok: boolean | null, note = '') => {
        const row = el('div', 'kv tight');
        row.append(el('span', 'body', `${n} ${label}`), el('span', ok === null ? 'label' : ok ? 'good' : 'issue err', ok === null ? '—' : ok ? '✓ ' + note : '✗'));
        box.append(row);
      };
      const reject = (why = 'REJECTED') => { verdict.className = 'issue err'; verdict.textContent = why; };
      const readable = r.id !== undefined;
      stage(1, 'FORMAT', readable);
      if (!readable) {
        stage(2, 'PHYSICAL LIMITS', null);
        stage(3, 'TEST DRIVE', null);
      } else {
        stage(2, 'PHYSICAL LIMITS', r.ok, r.ok ? `${r.published} published · ${r.measured} measured · ${r.estimated} estimated` : '');
      }
      for (const e of r.errors) box.append(el('p', 'issue err', `${e.path ? e.path + ': ' : ''}${e.message}`));
      for (const w of r.warnings) box.append(el('p', 'issue warn', `${w.path}: ${w.message}`));
      if (!r.ok || !r.id || !r.slot) {
        if (readable) stage(3, 'TEST DRIVE', null);
        reject();
        continue;
      }
      const builtIn = this.entries.get(r.id);
      if (builtIn && !builtIn.imported) {
        stage(3, 'TEST DRIVE', null);
        box.append(el('p', 'issue err', `A built-in part already uses the id "${r.id}". Give yours a different id.`));
        reject();
        continue;
      }
      const car = this.pendingCar || this.car;
      const d = JSON.parse(await this.call('drive', this.carText(car), text)) as DriveReport;
      stage(3, 'TEST DRIVE', d.ok, d.ok ? `on the ${this.carName(car)}` : '');
      for (const f of d.figures) {
        const fmt = DRIVE_FIGURES[f.key];
        if (!fmt) continue;
        const row = el('div', 'kv tight');
        const show = (v: number | null) => (v === null ? '—' : fmt[1](v));
        row.append(el('span', 'body', fmt[0]), el('span', 'body', `${show(f.before)} → ${show(f.after)}`));
        box.append(row);
      }
      for (const e of d.errors) box.append(el('p', 'issue err', e));
      for (const w of d.warnings) box.append(el('p', 'issue warn', w));
      if (!d.ok) { reject(); continue; }
      verdict.className = 'good';
      verdict.textContent = 'ACCEPTED';
      box.append(el('p', 'body', `Fits the ${(SLOT_LABELS[r.slot] ?? r.slot).toLowerCase()} slot. It is on the car now: press FIT PARTS to keep it. ` +
        'Your parts (★) work in every offline mode and in unrated online rooms; they never count for ratings or leaderboards.'));
      this.entries.set(r.id, { part: JSON.parse(text) as PartFile, text, imported: true });
      const saved = load<Record<string, string>>('apex.parts', {});
      saved[r.id] = text;
      keep('apex.parts', saved);
      // Forget cached figures that used an older file with this id.
      for (const k of [...this.vehicles.keys()]) if (k.includes(`"${r.id}"`)) { this.vehicles.delete(k); this.perf.delete(k); }
      this.pending[r.slot] = r.id;
      added++;
    }
    this.render();
    return added;
  }

  /// Whether a build uses any of the player's own (imported) parts: such a car races unrated online.
  usesImported(build: Build): boolean {
    return Object.keys(this.importedTexts(build)).length > 0;
  }
}
