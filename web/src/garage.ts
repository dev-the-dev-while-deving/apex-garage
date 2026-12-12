// The dawn garage: the F1 car's setup sheet (upgrades/f1/*.json, written by tools/upgrades.py) as six groups of
// choices, the engineer's rule of one change a night, and the before/after figures. Pure functions, so the page
// and the tests agree. The changes themselves go through the same upgrade files the car designer will write, and
// the physics builds the car from them (build_vehicle in crates/web-sim/src/garage.rs).

export interface SetupOption { readonly id: string; readonly name: string; readonly description: string; readonly group: string }

export interface SetupGroup { readonly group: string; readonly label: string; readonly options: SetupOption[] }

/// What a car's own setting is called in each group, and the group's heading, in the garage's order.
const GROUPS: readonly [string, string, string][] = [
  ['wing', 'WINGS', 'Medium downforce'],
  ['gearing', 'GEARING', 'Medium gearing'],
  ['brake-bias', 'BRAKE BIAS', 'Balanced'],
  ['springs', 'SPRINGS AND BARS', 'Medium'],
  ['diff', 'DIFFERENTIAL', 'Medium locking'],
  ['tyres', 'TYRES', 'Medium compound'],
];

/// The car's own setting in a group, as an option with an empty id.
export function ownSetting(group: string): SetupOption {
  const g = GROUPS.find((x) => x[0] === group);
  return { id: '', name: g ? g[2] : 'Standard', description: "The car's own setting.", group };
}

/// The setup sheet from the upgrade files that fit the car: each group with the car's own setting first.
export function setupSheet(upgrades: readonly Record<string, unknown>[]): SetupGroup[] {
  return GROUPS.map(([group, label]) => ({
    group,
    label,
    options: [
      ownSetting(group),
      ...upgrades
        .filter((u) => u.group === group && typeof u.id === 'string')
        .map((u) => ({ id: u.id as string, name: String(u.name ?? u.id), description: String(u.description ?? ''), group })),
    ],
  })).filter((g) => g.options.length > 1);
}

/// A setup: the chosen option's id in each group (missing or empty is the car's own).
export type Setup = Record<string, string>;

/// Pick `id` in `group`, keeping to one change from `driven` (the setup the last night was driven on): any other
/// group that differs goes back to what was driven.
export function pick(driven: Setup, group: string, id: string): Setup {
  const out: Setup = { ...driven };
  out[group] = id;
  for (const k of Object.keys(out)) if (!out[k]) delete out[k];
  return out;
}

/// The groups where `setup` differs from `driven`.
export function changes(driven: Setup, setup: Setup): string[] {
  const keys = new Set([...Object.keys(driven), ...Object.keys(setup)]);
  return [...keys].filter((k) => (driven[k] ?? '') !== (setup[k] ?? ''));
}

/// The upgrade files a setup fits, in the sheet's order.
export function partsFor(setup: Setup, upgrades: readonly Record<string, unknown>[]): Record<string, unknown>[] {
  const ids = new Set(Object.values(setup).filter(Boolean));
  return upgrades.filter((u) => ids.has(u.id as string));
}

/// A stored setup, if it is one.
export function readSetup(v: unknown): Setup {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return {};
  const out: Setup = {};
  for (const [k, id] of Object.entries(v as Record<string, unknown>)) {
    if (GROUPS.some((g) => g[0] === k) && typeof id === 'string' && id) out[k] = id;
  }
  return out;
}

/// One line of the before/after table.
export interface Figure { readonly label: string; readonly before: string; readonly after: string; readonly better: boolean | null }

const FIGURES: readonly [string, string, number, string, boolean][] = [
  // key, label, decimals, unit, higher is better
  ['top_speed_kmh', 'TOP SPEED', 0, ' km/h', true],
  ['zero_to_100_kmh_s', '0-100 KM/H', 2, ' s', false],
  ['braking_100_0_m', '100-0 KM/H', 1, ' m', false],
  ['max_lateral_g', 'CORNERING', 2, ' g', true],
  ['downforce_250_kg', 'DOWNFORCE AT 250', 0, ' kg', true],
];

/// Downforce at `kmh` from a vehicle file's aero (½ ρ v² × the lift areas, negative being downforce), kg.
export function downforceKg(vehicleJson: string, kmh = 250): number {
  try {
    const v = JSON.parse(vehicleJson) as { components?: Record<string, { v?: number } | string>[] };
    const aero = v.components?.find((c) => c.type === 'aero');
    if (!aero) return 0;
    const area = (k: string) => { const x = aero[k]; return typeof x === 'object' && typeof x.v === 'number' ? x.v : 0; };
    const ms = kmh / 3.6;
    return (-0.5 * 1.225 * ms * ms * (area('lift_area_front_m2') + area('lift_area_rear_m2'))) / 9.81;
  } catch {
    return 0;
  }
}

/// The before/after figures from two performance sheets (performance_json).
export function figures(before: Record<string, number>, after: Record<string, number>): Figure[] {
  return FIGURES.filter(([k]) => typeof before[k] === 'number' && typeof after[k] === 'number').map(([k, label, dp, unit, up]) => {
    const a = before[k];
    const b = after[k];
    const same = Math.abs(a - b) < 0.5 * 10 ** -dp;
    return { label, before: a.toFixed(dp) + unit, after: b.toFixed(dp) + unit, better: same ? null : (b > a) === up };
  });
}
