// The world map (M): the whole continent of this world's seed in the game's pixel look, zoomable from the streets
// round the car out to all 1000 km. The land, sea, rivers, highways and roads are drawn into a small pixel image
// that is scaled up with crisp pixels; names, the car and the wonders are drawn over it at full resolution.
// Pure helpers are exported for the tests.

/// Zoom steps: the width of the map shown, m.
export const SPANS = [5000, 15000, 50000, 150000, 400000, 1000000] as const;
/// Pixels across the map's pixel image.
export const MAP_PX = 200;

/// One mark from `Game.world_map_marks`.
export interface Mark { kind: number; ax: number; ay: number; bx: number; by: number; size: number; name: string }

export function readMarks(v: ArrayLike<number>, names: readonly string[]): Mark[] {
  const out: Mark[] = [];
  for (let k = 0; k + 5 < v.length; k += 6) {
    out.push({ kind: v[k], ax: v[k + 1], ay: v[k + 2], bx: v[k + 3], by: v[k + 4], size: v[k + 5], name: names[k / 6] ?? '' });
  }
  return out;
}

/// The next zoom step in (`dir` -1) or out (+1) from `span`.
export function zoomStep(span: number, dir: number): number {
  const i = SPANS.findIndex((s) => s >= span - 1);
  const at = i < 0 ? SPANS.length - 1 : i;
  return SPANS[Math.max(0, Math.min(SPANS.length - 1, at + dir))];
}

/// A distance for the map's scale line: "800 M", "15 KM".
export function spanText(m: number): string {
  return m < 1000 ? `${Math.round(m)} M` : `${Math.round(m / 1000)} KM`;
}

/// Where world point `(x, y)` falls in a map `size` px across showing `span` m round `(cx, cy)`, north up.
export function toMap(cx: number, cy: number, span: number, size: number, x: number, y: number): [number, number] {
  return [size / 2 + ((x - cx) / span) * size, size / 2 - ((y - cy) / span) * size];
}

/// Set the pixels of a line from `(x0, y0)` to `(x1, y1)` (pixel coordinates) in an RGBA image, one pixel wide
/// (Bresenham), with `thick` 2 doubling it, so lines stay crisp in the pixel look.
export function plotLine(img: Uint8ClampedArray, w: number, h: number, x0: number, y0: number, x1: number, y1: number,
  col: readonly [number, number, number], thick = 1) {
  let [ax, ay, bx, by] = [Math.round(x0), Math.round(y0), Math.round(x1), Math.round(y1)];
  // Far off the image: skip (a line 1000 km long at street zoom would take forever).
  if ((ax < 0 && bx < 0) || (ay < 0 && by < 0) || (ax >= w && bx >= w) || (ay >= h && by >= h)) return;
  if (Math.abs(bx - ax) + Math.abs(by - ay) > 8 * (w + h)) return;
  const dx = Math.abs(bx - ax), dy = -Math.abs(by - ay);
  const sx = ax < bx ? 1 : -1, sy = ay < by ? 1 : -1;
  let err = dx + dy;
  for (;;) {
    for (let t = 0; t < thick; t++) for (let u = 0; u < thick; u++) setPx(img, w, h, ax + t, ay + u, col);
    if (ax === bx && ay === by) break;
    const e2 = 2 * err;
    if (e2 >= dy) { err += dy; ax += sx; }
    if (e2 <= dx) { err += dx; ay += sy; }
  }
}

export function setPx(img: Uint8ClampedArray, w: number, h: number, x: number, y: number, col: readonly [number, number, number]) {
  if (x < 0 || y < 0 || x >= w || y >= h) return;
  const k = (y * w + x) * 4;
  img[k] = col[0]; img[k + 1] = col[1]; img[k + 2] = col[2]; img[k + 3] = 255;
}

const RIVER: readonly [number, number, number] = [44, 78, 128];
const HIGHWAY: readonly [number, number, number] = [240, 214, 160];
const ROAD: readonly [number, number, number] = [176, 158, 120];
const DRIVEN: readonly [number, number, number] = [255, 236, 190];
const CITY: readonly [number, number, number] = [255, 210, 140];
const TOWN: readonly [number, number, number] = [214, 190, 150];
const VILLAGE: readonly [number, number, number] = [150, 136, 112];

/// What the map needs from the game.
export interface MapSource {
  pixels(x: number, y: number, span: number, n: number): Uint8Array;
  marks(x: number, y: number, span: number): Mark[];
  /// The drivable roads near `(x, y)` as runs of points (the driven one first flagged `main`), or none when the
  /// map is zoomed out too far for them.
  roads(x: number, y: number, r: number): { main: boolean; pts: readonly [number, number][] }[];
}

/// A name written on the map, at a fraction of its width and height.
export interface Label { x: number; y: number; text: string; big: boolean }
/// A place that can be picked on the map: where it is (world m), its name and what it is.
export interface Place { x: number; y: number; name: string; kind: string }

/// The place nearest world point `(x, y)` within `reach` m, if any.
export function pickPlace(places: readonly Place[], x: number, y: number, reach: number): Place | null {
  let best: Place | null = null;
  let bd = reach;
  for (const p of places) {
    const d = Math.hypot(p.x - x, p.y - y);
    if (d <= bd) { bd = d; best = p; }
  }
  return best;
}

/// The world point under map pixel `(px, py)` of a map `size` px across showing `view`: the inverse of [`toMap`].
export function fromMap(view: View, size: number, px: number, py: number): [number, number] {
  return [view.cx + ((px - size / 2) / size) * view.span, view.cy - ((py - size / 2) / size) * view.span];
}

/// The map's view: where it is centred and how wide it is.
export interface View { cx: number; cy: number; span: number }

/// The map's image for `view`: land, sea, rivers, highways, roads and places as pixels, and the labels to write.
export function paintMap(src: MapSource, view: View): { rgba: Uint8ClampedArray; labels: Label[]; places: Place[] } {
  const n = MAP_PX;
  const { cx, cy, span } = view;
  const rgb = src.pixels(cx, cy, span, n);
  const rgba = new Uint8ClampedArray(n * n * 4);
  for (let k = 0; k < n * n; k++) {
    rgba[k * 4] = rgb[k * 3]; rgba[k * 4 + 1] = rgb[k * 3 + 1]; rgba[k * 4 + 2] = rgb[k * 3 + 2]; rgba[k * 4 + 3] = 255;
  }
  const at = (x: number, y: number) => toMap(cx, cy, span, n, x, y);
  const marks = src.marks(cx, cy, span);
  // The continent's rivers run cell to cell (2 km), too coarse to draw over the streets: only zoomed out.
  for (const m of marks) {
    if (m.kind !== 1 || span <= 15000) continue;
    const [ax, ay] = at(m.ax, m.ay);
    const [bx, by] = at(m.bx, m.by);
    plotLine(rgba, n, n, ax, ay, bx, by, RIVER, m.size > 2000 && span <= 150000 ? 2 : 1);
  }
  const roadsShown = span <= 15000;
  for (const m of marks) {
    if (m.kind !== 0 || roadsShown) continue;
    const [ax, ay] = at(m.ax, m.ay);
    const [bx, by] = at(m.bx, m.by);
    plotLine(rgba, n, n, ax, ay, bx, by, HIGHWAY);
  }
  if (roadsShown) {
    for (const run of src.roads(cx, cy, span * 0.75)) {
      for (let i = 1; i < run.pts.length; i++) {
        const [ax, ay] = at(run.pts[i - 1][0], run.pts[i - 1][1]);
        const [bx, by] = at(run.pts[i][0], run.pts[i][1]);
        plotLine(rgba, n, n, ax, ay, bx, by, run.main ? DRIVEN : ROAD, span <= 5000 ? 2 : 1);
      }
    }
  }
  const labels: Label[] = [];
  const places: Place[] = [];
  for (const m of marks) {
    if (m.kind !== 2 && m.kind !== 3) continue;
    const [x, y] = at(m.ax, m.ay);
    if (x < -4 || y < -4 || x > n + 4 || y > n + 4) continue;
    const city = m.kind === 2;
    const r = city ? (m.size >= 3 ? 2 : 1) : m.size >= 3 ? 1 : 0;
    const col = city ? CITY : m.size >= 3 ? TOWN : VILLAGE;
    for (let u = -r; u <= r; u++) for (let v = -r; v <= r; v++) setPx(rgba, n, n, Math.round(x) + u, Math.round(y) + v, col);
    // Names: cities always, towns once zoomed in, villages and hamlets only close up.
    const named = city || (m.size >= 3 && span <= 50000) || span <= 15000;
    if (named && m.name) labels.push({ x: x / n, y: y / n, text: m.name.toUpperCase(), big: city });
    if (m.name) places.push({ x: m.ax, y: m.ay, name: m.name.toUpperCase(), kind: city ? 'CITY' : m.size >= 3 ? 'TOWN' : m.size >= 2 ? 'VILLAGE' : 'HAMLET' });
  }
  return { rgba, labels, places };
}

/// Keep labels from writing over each other: bigger ones first, then any that would overlap one already kept are
/// dropped. Positions are fractions of the map, sizes in px of a map `size` across.
export function placeLabels<T extends { x: number; y: number; text: string; big: boolean }>(labels: T[], size: number): T[] {
  const kept: { l: T; x0: number; x1: number; y0: number; y1: number }[] = [];
  const order = [...labels].sort((a, b) => Number(b.big) - Number(a.big));
  for (const l of order) {
    const w = l.text.length * (l.big ? 8 : 6.5) + 6;
    const h = l.big ? 14 : 11;
    const x = l.x * size, y = l.y * size - 8;
    const box = { l, x0: x - w / 2, x1: x + w / 2, y0: y - h, y1: y };
    if (kept.some((k) => box.x0 < k.x1 && box.x1 > k.x0 && box.y0 < k.y1 && box.y1 > k.y0)) continue;
    kept.push(box);
  }
  return kept.map((k) => k.l);
}
