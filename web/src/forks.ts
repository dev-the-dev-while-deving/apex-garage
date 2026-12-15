// Forks on the endless road and the night map. Every other region, a sign gantry over the road offers two ways
// on (crates/spec/src/endless.rs `Endless::fork_for`): keep left for one region, keep right for the other. The
// side of the road the car is on as it passes under the gantry decides. The night map keeps the route driven.
// Pure functions, so the page and the tests agree.

export interface Fork { readonly x: number; readonly cell: number; readonly left: number; readonly right: number }

/// A fork from `Game.endless_fork`'s numbers, if there is one.
export function readFork(v: ArrayLike<number>): Fork | null {
  return v.length >= 4 ? { x: v[0], cell: v[1], left: v[2], right: v[3] } : null;
}

/// How far ahead of the gantry the sign is announced, m.
export const ANNOUNCE_M = 700;

/// The car's offset from the middle of the road, m (positive left of the direction of travel), from the road
/// point nearest the car and one a little further on.
export function lateral(car: [number, number], here: ArrayLike<number>, ahead: ArrayLike<number>): number {
  if (here.length < 2 || ahead.length < 2) return 0;
  const dx = ahead[0] - here[0];
  const dy = ahead[1] - here[1];
  const len = Math.hypot(dx, dy) || 1;
  return (dx * (car[1] - here[1]) - dy * (car[0] - here[0])) / len;
}

/// Which way the car takes the fork: the right-hand region if it is right of the middle line.
export function takesRight(offset: number): boolean {
  return offset < 0;
}

/// What the HUD says on the way to a fork `metres` ahead.
export function forkSign(metres: number, left: string, right: string): string {
  const m = metres > 100 ? `${Math.round(metres / 100) * 100} M` : 'NOW';
  return `FORK ${m} · ◀ KEEP LEFT: ${left.toUpperCase()} · KEEP RIGHT: ${right.toUpperCase()} ▶`;
}

/// One point of the night map: where the car was, and the region there.
export interface MapPoint { readonly x: number; readonly y: number; readonly biome: number }

/// A fork taken, for the map: where, and the region chosen.
export interface Taken { readonly x: number; readonly y: number; readonly biome: number; readonly right: boolean }

/// Add a point to the route if the car has moved `every` m since the last one.
export function record(route: MapPoint[], p: MapPoint, every = 80): boolean {
  const last = route[route.length - 1];
  if (last && Math.hypot(p.x - last.x, p.y - last.y) < every) return false;
  route.push(p);
  return true;
}

/// Fit the route into a `w` by `h` box with `pad` around it, keeping its shape: a function from world to box.
export function fitter(route: readonly { x: number; y: number }[], w: number, h: number, pad = 12): (x: number, y: number) => [number, number] {
  if (!route.length) return () => [w / 2, h / 2];
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const p of route) {
    x0 = Math.min(x0, p.x); x1 = Math.max(x1, p.x);
    y0 = Math.min(y0, p.y); y1 = Math.max(y1, p.y);
  }
  const k = Math.min((w - 2 * pad) / Math.max(x1 - x0, 1), (h - 2 * pad) / Math.max(y1 - y0, 1));
  const ox = (w - k * (x1 - x0)) / 2;
  const oy = (h - k * (y1 - y0)) / 2;
  // North (+y) is up on the map.
  return (x, y) => [ox + k * (x - x0), h - (oy + k * (y - y0))];
}

/// The CSS colour of a region on the map and the HUD (the same hues as its sign panel, crates/render/src/places.rs).
export const REGION_COLOURS = ['#8cf273', '#40cc66', '#ffc766', '#80ccff', '#4dff99', '#ebf2ff', '#ff7340', '#ff59e6', '#ffb35c', '#f4f4fa', '#ff4a1c', '#a8d4ff'];
