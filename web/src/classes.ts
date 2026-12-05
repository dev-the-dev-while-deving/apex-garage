// Performance classes: every car gets an index from 100 to 999 from its estimated lap of a reference circuit
// (crates/web-sim/src/garage.rs `class_of`), and the index gives its class. Online rooms and the share hub use them
// so cars race and are compared against their equals.

/// Classes, slowest first, with the lowest index each starts at (matches `CLASSES` in garage.rs).
export const CLASSES: { id: string; from: number }[] = [
  { id: 'D', from: 100 },
  { id: 'C', from: 400 },
  { id: 'B', from: 500 },
  { id: 'A', from: 600 },
  { id: 'S1', from: 700 },
  { id: 'S2', from: 800 },
  { id: 'X', from: 900 },
];

export function classOf(pi: number): string {
  let c = CLASSES[0].id;
  for (const k of CLASSES) if (pi >= k.from) c = k.id;
  return c;
}

/// The highest index a class allows (999 for the top class).
export function classCap(id: string): number {
  const i = CLASSES.findIndex((k) => k.id === id);
  if (i < 0) return 999;
  return i + 1 < CLASSES.length ? CLASSES[i + 1].from - 1 : 999;
}

/// A CSS colour for a class badge.
export function classColor(id: string): string {
  return ({ D: '#7d8590', C: '#2f9e44', B: '#1f8fe6', A: '#9b5de5', S1: '#f26b1d', S2: '#d92924', X: '#f2c230' } as Record<string, string>)[id] ?? '#7d8590';
}
