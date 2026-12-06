// Proof the physics is real: a test bench result next to the real car's published figure for the same test, from
// the reference_performance list in the car's file (the same figures docs/validation.md checks the robot against).

export interface RealFigure { metric: string; v: number; src: string; conditions?: string }

/// Which published metric each test bench result compares with.
const METRIC_OF: Record<string, string> = { '0-100': 'zero_to_100_kmh_s', quarter: 'quarter_mile_s' };

/// The published figures in a vehicle file's text (none if it has none or doesn't parse).
export function figuresOf(vehicleText: string): RealFigure[] {
  try {
    const list = (JSON.parse(vehicleText) as { reference_performance?: unknown }).reference_performance;
    if (!Array.isArray(list)) return [];
    return list.filter((r): r is RealFigure => !!r && typeof r.metric === 'string' && typeof r.v === 'number' && r.v > 0);
  } catch {
    return [];
  }
}

/// The real figure a bench result compares with, if the car's file has one.
export function realFor(benchId: string, figures: RealFigure[]): RealFigure | null {
  const metric = METRIC_OF[benchId];
  return (metric && figures.find((f) => f.metric === metric)) || null;
}

/// How a time compares with the real car's (lower is better): within 2% counts as a match.
export function verdict(you: number, real: number): { text: string; close: boolean } {
  const pct = ((you - real) / real) * 100;
  const n = Math.round(Math.abs(pct));
  if (Math.abs(pct) < 2) return { text: `WITHIN ${Math.max(1, n)}% OF THE REAL CAR`, close: true };
  return { text: `${n}% ${pct > 0 ? 'SLOWER' : 'QUICKER'} THAN THE REAL CAR`, close: false };
}

/// The first drive's goal line for a car: its published 0-100 time, if it has one.
export function goalLine(figures: RealFigure[], carName: string): string {
  const r = figures.find((f) => f.metric === 'zero_to_100_kmh_s');
  return r ? `THE REAL ${carName} DOES 0-100 IN ${r.v} S` : 'SEE HOW QUICK IT REALLY IS';
}

/// A car's short name for one line: the real car it is specced on ("Cayman GT4"), else its name up to a comma or bracket.
export function shortName(name: string): string {
  const m = name.match(/\(([^)]*?) specs\)/);
  if (m) return m[1];
  return name.split(',')[0].replace(/\s*\([^)]*\)/g, '').trim();
}
