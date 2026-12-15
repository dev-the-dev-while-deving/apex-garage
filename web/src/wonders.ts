// Hidden wonders and the explorer map. Most regions of an endless world hide one wonder off the road
// (crates/spec/src/endless.rs `Endless::discovery`), with a tall beacon to steer for. The HUD points at the nearest
// one not yet found; driving within FOUND_M of it finds it. Found wonders are kept per world in this browser, and
// the kinds ever found make a collection. Pure functions, so the page and the tests agree.

/// One wonder: its region (its id within a world), where it stands and what it is.
export interface WonderAt { readonly i: number; readonly j: number; readonly x: number; readonly y: number; readonly kind: number }

/// How many kinds of wonder there are (`Wonder::ALL`).
export const KINDS = 13;
/// How near a wonder the car must come to find it, m.
export const FOUND_M = 350;
/// How far away the HUD starts pointing at a wonder, m.
export const HINT_M = 3000;

/// Wonders from `Game.endless_wonders`' numbers.
export function readWonders(v: ArrayLike<number>): WonderAt[] {
  const out: WonderAt[] = [];
  for (let k = 0; k + 4 < v.length; k += 5) out.push({ i: v[k], j: v[k + 1], x: v[k + 2], y: v[k + 3], kind: v[k + 4] });
  return out;
}

/// A wonder's key in the found list: the world's code and its region.
export function wonderKey(world: string, w: { i: number; j: number }): string {
  return `${world}:${w.i},${w.j}`;
}

/// An arrow for something at `(dx, dy)` from a car heading `heading` (radians, 0 along +x, counter-clockwise).
export function arrowTo(heading: number, dx: number, dy: number): string {
  const rel = Math.atan2(dy, dx) - heading;
  const k = Math.round(((rel % (2 * Math.PI)) + 2 * Math.PI) % (2 * Math.PI) / (Math.PI / 4)) % 8;
  return ['↑', '↖', '←', '↙', '↓', '↘', '→', '↗'][k];
}

/// What the HUD says about a wonder `metres` away.
export function hint(metres: number, arrow: string): string {
  const d = metres >= 1000 ? `${(metres / 1000).toFixed(1)} KM` : `${Math.round(metres / 50) * 50} M`;
  return `? SOMETHING ${d} ${arrow}`;
}

/// The wonders found: places (by key) and the kinds ever found.
export interface Found { places: string[]; kinds: number[] }

export function parseFound(raw: string | null): Found {
  try {
    const v = JSON.parse(raw ?? '');
    if (v && Array.isArray(v.places) && Array.isArray(v.kinds)) {
      return { places: v.places.filter((p: unknown) => typeof p === 'string'), kinds: v.kinds.filter((k: unknown) => typeof k === 'number') };
    }
  } catch { /* a fresh list */ }
  return { places: [], kinds: [] };
}

/// Mark wonder `w` of world `world` found: true if it was new. A kind found for the first time joins the collection.
export function markFound(f: Found, world: string, w: WonderAt): { fresh: boolean; newKind: boolean } {
  const key = wonderKey(world, w);
  if (f.places.includes(key)) return { fresh: false, newKind: false };
  f.places.push(key);
  if (f.places.length > 2000) f.places.splice(0, f.places.length - 2000);
  const newKind = !f.kinds.includes(w.kind);
  if (newKind) f.kinds.push(w.kind);
  return { fresh: true, newKind };
}

/// The nearest wonder of `list` not yet found, and how far it is, if any is within `HINT_M`.
export function nearestUnfound(list: readonly WonderAt[], f: Found, world: string, x: number, y: number): { w: WonderAt; d: number } | null {
  let best: { w: WonderAt; d: number } | null = null;
  for (const w of list) {
    if (f.places.includes(wonderKey(world, w))) continue;
    const d = Math.hypot(w.x - x, w.y - y);
    if (d <= HINT_M && (!best || d < best.d)) best = { w, d };
  }
  return best;
}

/// The connected areas of one kind of land on an `n` by `n` map grid (`Game.endless_land_map`): each one's kind,
/// size in cells and middle (in cells, `i` across and `j` up), for labels.
export function landAreas(land: ArrayLike<number>, n: number): { biome: number; cells: number; i: number; j: number }[] {
  const seen = new Uint8Array(n * n);
  const out: { biome: number; cells: number; i: number; j: number }[] = [];
  for (let start = 0; start < n * n; start++) {
    if (seen[start]) continue;
    const biome = land[start];
    const stack = [start];
    seen[start] = 1;
    let [cells, si, sj] = [0, 0, 0];
    while (stack.length) {
      const c = stack.pop()!;
      const [i, j] = [c % n, Math.floor(c / n)];
      cells++; si += i; sj += j;
      for (const [di, dj] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
        const [a, b] = [i + di, j + dj];
        if (a < 0 || b < 0 || a >= n || b >= n) continue;
        const k = b * n + a;
        if (!seen[k] && land[k] === biome) { seen[k] = 1; stack.push(k); }
      }
    }
    out.push({ biome, cells, i: si / cells, j: sj / cells });
  }
  return out;
}
