// Endless mode's roadside life: what you can do at the places along the road. Nothing here is timed or scored.
// - Chai stalls, dhabas, viewpoints and villages: stop beside one and the camera pans slowly round the view, and
//   your postcard album gets a stamp for it.
// - Filling stations: the car burns real fuel (from the physics), and stopping at a station fills the tank. Run
//   dry and the car limps on at part throttle to the next one, so it is never game over.
// - Checkpoint gates: counted as you pass, with no clock.
// Pure logic, so the page and the tests agree: the page feeds it the road state and shows what it returns.

/// Kinds of place, numbered as `apex_spec::Feature` (and `Game.endless_places`).
export const Kind = { Village: 1, Viewpoint: 2, Stall: 3, Fuel: 4, Checkpoint: 5, Crossing: 6 } as const;

export interface Place { s: number; kind: number; side: number; len: number; biome: number }

/// Biome names by index (as `apex_spec::Biome::ALL`).
export const BIOMES = ['Meadow', 'Forest', 'Desert', 'Alpine', 'Ghat', 'Pass', 'Canyon', 'City', 'Sand sea', 'Salt flats', 'Lava fields', 'Tundra', 'Wetlands', 'Wine hills'];

/// Tank size and what a run starts with, L. A quarter tank, so the first filling stations matter.
export const TANK_L = 45;
export const START_L = 10;
/// Below this the fuel light comes on, L.
export const LOW_L = 4;
/// The throttle left when the tank is dry: enough to limp to the next station.
export const LIMP_THROTTLE = 0.3;
/// Pumping speed at a station, L/s (quicker than real, so a stop is a pause rather than a wait).
const PUMP_LPS = 9;
/// Slow enough to count as stopped, m/s, and for how long, s.
const STOPPED = 0.8;
const SETTLE_S = 0.8;
/// How far from a place's middle you can stop and still be at it, m.
const AT_PLACE = 45;
/// How far ahead a place is announced, m.
const AHEAD = 350;

/// Parse `Game.endless_places` output (5 numbers a place).
export function parsePlaces(raw: ArrayLike<number>): Place[] {
  const out: Place[] = [];
  for (let i = 0; i + 4 < raw.length; i += 5) {
    out.push({ s: raw[i], kind: raw[i + 1], side: raw[i + 2], len: raw[i + 3], biome: raw[i + 4] });
  }
  return out;
}

/// A stall is a chai stall on the ghats and passes, a dhaba elsewhere (as the renderer builds it).
export function stallName(biome: number): string {
  return biome === 4 || biome === 5 ? 'Chai stall' : 'Dhaba';
}

/// What a place is called on the HUD and on its postcard.
export function placeName(p: Place): string {
  const where = BIOMES[p.biome] ?? '';
  switch (p.kind) {
    case Kind.Village: return `${where} village`;
    case Kind.Viewpoint: return `${where} viewpoint`;
    case Kind.Stall: return `${stallName(p.biome)} · ${where}`;
    case Kind.Fuel: return 'Filling station';
    case Kind.Checkpoint: return 'Checkpoint';
    default: return 'Level crossing';
  }
}

/// The postcard a stop earns: one per kind of place per region (plus one for each region reached).
export function stampFor(p: Place): string | null {
  const where = BIOMES[p.biome] ?? '';
  switch (p.kind) {
    case Kind.Village: return `village:${where}`;
    case Kind.Viewpoint: return `view:${where}`;
    case Kind.Stall: return `${stallName(p.biome) === 'Dhaba' ? 'dhaba' : 'chai'}:${where}`;
    case Kind.Fuel: return 'fuel';
    default: return null;
  }
}

/// A postcard key as a line of text for the album.
export function stampLabel(key: string): string {
  const [kind, where] = key.split(':');
  const names: Record<string, string> = {
    region: 'Reached', village: 'Village', view: 'Viewpoint', chai: 'Chai stall', dhaba: 'Dhaba', fuel: 'Filled up',
  };
  return where ? `${names[kind] ?? kind} · ${where}` : (names[kind] ?? kind);
}

/// Album pages: every region, then what can be stopped at in each (some regions have no viewpoints or villages).
export function albumKeys(): string[] {
  const keys = BIOMES.map((b) => `region:${b}`);
  // The city has no villages, viewpoints or stalls.
  for (const b of BIOMES.filter((b) => b !== 'City')) keys.push(`village:${b}`, `view:${b}`, `${b === 'Ghat' || b === 'Pass' ? 'chai' : 'dhaba'}:${b}`);
  return keys;
}

export interface Tick {
  /// Distance along the road, m (negative while reversing past the start).
  s: number;
  /// Speed, m/s.
  speed: number;
  /// Fuel burnt since the run started, L (from the physics).
  burnt: number;
  /// Time since the last tick, s.
  dt: number;
  /// Biome index the car is in (-1 unknown).
  biome: number;
}

export interface Said {
  /// A HUD line to flash, if any.
  flash?: string;
  /// A postcard newly stamped, if any (its key).
  stamp?: string;
}

export class Roadside {
  /// Fuel in the tank, L.
  fuel = START_L;
  /// Checkpoints passed this run.
  checkpoints = 0;
  /// The place the car is stopped at with the camera panning round, or null.
  panning: Place | null = null;
  /// Seconds the camera has been panning (the page turns the view with it).
  panT = 0;
  private places: Place[] = [];
  private burntSeen = 0;
  private lastS = 0;
  private stillFor = 0;
  private told = new Set<number>();
  private passed = new Set<number>();
  private lowTold = false;
  private dryTold = false;
  private filling = false;

  readonly stamps: Set<string>;

  constructor(stamps: Set<string> = new Set()) { this.stamps = stamps; }

  /// The places known ahead (and just behind): call with fresh `Game.endless_places` output now and then.
  setPlaces(places: Place[]) { this.places = places; }

  /// Whether the tank is dry (the page caps the throttle at `LIMP_THROTTLE`).
  get dry(): boolean { return this.fuel <= 0; }

  /// The nearest place of a kind ahead of `s`, m away, or null.
  ahead(s: number, kind: number): number | null {
    let best: number | null = null;
    for (const p of this.places) if (p.kind === kind && p.s > s && (best === null || p.s - s < best)) best = p.s - s;
    return best;
  }

  update(t: Tick): Said {
    const said: Said = {};
    const say = (text: string) => { if (!said.flash) said.flash = text; };
    // Fuel: the physics says how much has been burnt; the tank loses that much.
    const burn = Math.max(0, t.burnt - this.burntSeen);
    this.burntSeen = Math.max(this.burntSeen, t.burnt);
    this.fuel = Math.max(0, this.fuel - burn);
    // Regions: a postcard for every one reached.
    if (t.biome >= 0 && BIOMES[t.biome]) this.stamp(`region:${BIOMES[t.biome]}`, said);
    // Checkpoints, counted as the car goes through the gate.
    for (const p of this.places) {
      if (p.kind === Kind.Checkpoint && this.lastS < p.s && t.s >= p.s && !this.passed.has(p.s)) {
        this.passed.add(p.s);
        this.checkpoints++;
        say(`CHECKPOINT ${this.checkpoints} · NO CLOCK, NO RUSH`);
      }
    }
    this.lastS = t.s;
    const stopped = Math.abs(t.speed) < STOPPED;
    this.stillFor = stopped ? this.stillFor + t.dt : 0;
    const here = this.places.find((p) => Math.abs(t.s - p.s) <= AT_PLACE + p.len / 2 && p.kind !== Kind.Checkpoint && p.kind !== Kind.Crossing);
    // Filling up: stopped at a station, the pump runs until the tank is full.
    if (here?.kind === Kind.Fuel && this.stillFor > SETTLE_S && this.fuel < TANK_L - 0.05) {
      if (!this.filling) say('FILLING UP…');
      this.filling = true;
      this.fuel = Math.min(TANK_L, this.fuel + PUMP_LPS * t.dt);
      if (this.fuel >= TANK_L - 0.05) {
        this.fuel = TANK_L;
        say(`TANK FULL · ${TANK_L} L`);
        this.lowTold = this.dryTold = false;
        this.stamp('fuel', said);
      }
    } else {
      this.filling = false;
    }
    // Stopping at a stall, a viewpoint or in a village: the camera pans round and the album gets a stamp.
    if (this.panning && !stopped) this.panning = null;
    if (!this.panning && here && here.kind !== Kind.Fuel && this.stillFor > SETTLE_S) {
      this.panning = here;
      this.panT = 0;
      const key = stampFor(here);
      const fresh = key !== null && !this.stamps.has(key);
      if (key) this.stamp(key, said);
      say(`${placeName(here).toUpperCase()}${fresh ? ' · POSTCARD STAMPED' : ''} · DRIVE ON WHEN READY`);
    }
    if (this.panning) this.panT += t.dt;
    // Notices ahead, once each.
    for (const p of this.places) {
      const d = p.s - t.s;
      if (d <= 0 || d > AHEAD || this.told.has(p.s)) continue;
      const line = p.kind === Kind.Stall ? `${stallName(p.biome).toUpperCase()} AHEAD · STOP FOR A CUP`
        : p.kind === Kind.Viewpoint ? 'VIEWPOINT AHEAD · PULL IN FOR THE VIEW'
          : p.kind === Kind.Fuel && this.fuel < TANK_L * 0.6 ? `FUEL ${Math.round(d / 50) * 50} M · STOP TO FILL UP`
            : p.kind === Kind.Village ? `${(BIOMES[p.biome] ?? '').toUpperCase()} VILLAGE AHEAD · SLOW DOWN`
              : p.kind === Kind.Crossing ? 'LEVEL CROSSING AHEAD' : '';
      this.told.add(p.s);
      if (line) say(line);
    }
    if (!this.lowTold && this.fuel > 0 && this.fuel < LOW_L) { this.lowTold = true; say('FUEL LOW · LOOK OUT FOR A FILLING STATION'); }
    if (!this.dryTold && this.fuel <= 0) { this.dryTold = true; say('OUT OF FUEL · LIMPING TO THE NEXT STATION'); }
    return said;
  }

  private stamp(key: string, said: Said) {
    if (this.stamps.has(key)) return;
    this.stamps.add(key);
    if (!said.stamp) said.stamp = key;
  }
}
