// The minimap: a small round pixel map in the corner that turns with the car (heading up). Dark lands in the night
// palette, the roads near the car as thin lines (the one being driven brighter), the car as a white arrow and the
// goal as an orange pip, inside the map when near and on its rim when further. Drawn into a tiny canvas that CSS
// scales up with crisp pixels, so it matches the game's pixel look. Pure helpers are exported for the tests.

/// Size of the minimap's canvas, px (scaled up by CSS).
export const MINI_PX = 64;
/// Metres per minimap pixel.
export const MINI_M = 11;
/// How far below the middle the car sits, px, so more of the road ahead shows.
const CAR_DROP = 9;

/// Dark night colours for each land (`Biome::ALL` order): meadow, forest, desert, alpine, ghat, pass, canyon,
/// city, dunes, salt flat, volcanic, tundra, marsh, vineyard.
export const MINI_LAND: readonly (readonly [number, number, number])[] = [
  [30, 40, 26], [14, 32, 22], [64, 52, 34], [34, 42, 46], [16, 38, 26], [52, 54, 62], [70, 36, 26],
  [26, 26, 40], [86, 70, 44], [92, 94, 104], [44, 22, 20], [58, 64, 76], [22, 40, 38], [44, 40, 28],
];
const ROAD: readonly [number, number, number] = [240, 214, 160];
const LEG: readonly [number, number, number] = [150, 134, 104];
const RIM: readonly [number, number, number] = [74, 82, 104];
const CAR: readonly [number, number, number] = [232, 234, 240];
const GOAL: readonly [number, number, number] = [255, 138, 76];

/// A road run from `Game.endless_roads_near`: whether it is the road being driven, and its points.
export interface Run { readonly main: boolean; readonly pts: readonly [number, number][] }

export function readRuns(v: ArrayLike<number>): Run[] {
  const out: Run[] = [];
  let cur: [number, number][] | null = null;
  for (let k = 0; k + 1 < v.length; k += 2) {
    if (v[k] < 0 && v[k + 1] === 0 && (v[k] === -1 || v[k] === -2)) {
      cur = [];
      out.push({ main: v[k] === -1, pts: cur });
    } else if (cur) {
      cur.push([v[k], v[k + 1]]);
    }
  }
  return out;
}

/// Where a point `(dx, dy)` m from the car lands on the minimap (heading `h` radians, 0 along +x,
/// counter-clockwise), in pixels from the top left.
export function toMini(h: number, dx: number, dy: number): [number, number] {
  const fwd = dx * Math.cos(h) + dy * Math.sin(h);
  const right = dx * Math.sin(h) - dy * Math.cos(h);
  return [MINI_PX / 2 + right / MINI_M, MINI_PX / 2 + CAR_DROP - fwd / MINI_M];
}

/// The world offset (m from the car) under minimap pixel `(px, py)`: the inverse of [`toMini`].
export function fromMini(h: number, px: number, py: number): [number, number] {
  const right = (px - MINI_PX / 2) * MINI_M;
  const fwd = (MINI_PX / 2 + CAR_DROP - py) * MINI_M;
  return [fwd * Math.cos(h) + right * Math.sin(h), fwd * Math.sin(h) - right * Math.cos(h)];
}

const R = MINI_PX / 2;
function inDisc(x: number, y: number, r = R - 1.5): boolean {
  return Math.hypot(x + 0.5 - R, y + 0.5 - R) < r;
}

/// The lands round the car, sampled on a grid in world space (refreshed as the car moves) so the map can turn
/// every frame without asking the world again.
export interface LandGrid { x: number; y: number; cell: number; n: number; land: ArrayLike<number> }

/// Draw the minimap. `goal` is the goal's offset from the car in m, or null.
export function drawMini(ctx: CanvasRenderingContext2D, img: ImageData, h: number, car: [number, number], grid: LandGrid | null,
  runs: readonly Run[], goal: [number, number] | null) {
  const d = img.data;
  const put = (x: number, y: number, c: readonly number[], a = 255) => {
    x = Math.round(x); y = Math.round(y);
    if (x < 0 || y < 0 || x >= MINI_PX || y >= MINI_PX) return;
    const i = (y * MINI_PX + x) * 4;
    d[i] = c[0]; d[i + 1] = c[1]; d[i + 2] = c[2]; d[i + 3] = a;
  };
  d.fill(0);
  for (let py = 0; py < MINI_PX; py++) {
    for (let px = 0; px < MINI_PX; px++) {
      if (!inDisc(px, py, R - 0.5)) continue;
      let c: readonly number[] = [14, 17, 22];
      if (grid) {
        const [dx, dy] = fromMini(h, px + 0.5, py + 0.5);
        const half = (grid.n * grid.cell) / 2;
        const i = Math.floor((car[0] + dx - grid.x + half) / grid.cell);
        const j = Math.floor((car[1] + dy - grid.y + half) / grid.cell);
        if (i >= 0 && j >= 0 && i < grid.n && j < grid.n) c = MINI_LAND[grid.land[j * grid.n + i]] ?? c;
      }
      // An ordered dither between the land and a shade darker, as in the game's look.
      const dark = ((px & 1) ^ (py & 1)) === 1 ? 0.86 : 1;
      put(px, py, [c[0] * dark, c[1] * dark, c[2] * dark], 225);
    }
  }
  // Legs of junctions first, the road being driven over them.
  for (const pass of [false, true]) {
    for (const run of runs) {
      if (run.main !== pass) continue;
      let prev: [number, number] | null = null;
      for (const p of run.pts) {
        const q = toMini(h, p[0] - car[0], p[1] - car[1]);
        if (prev) {
          const n = Math.ceil(Math.max(Math.abs(q[0] - prev[0]), Math.abs(q[1] - prev[1]))) || 1;
          for (let k = 0; k <= n; k++) {
            const x = prev[0] + ((q[0] - prev[0]) * k) / n, y = prev[1] + ((q[1] - prev[1]) * k) / n;
            if (inDisc(x, y)) put(x, y, run.main ? ROAD : LEG);
          }
        }
        prev = q;
      }
    }
  }
  for (let a = 0; a < 360; a += 2) {
    const t = (a * Math.PI) / 180;
    put(R - 0.5 + Math.cos(t) * (R - 1), R - 0.5 + Math.sin(t) * (R - 1), RIM, 200);
  }
  if (goal) {
    let [gx, gy] = toMini(h, goal[0], goal[1]);
    if (!inDisc(gx, gy, R - 4)) {
      const a = Math.atan2(gy - R, gx - R);
      [gx, gy] = [R + Math.cos(a) * (R - 4), R + Math.sin(a) * (R - 4)];
    }
    for (const [ox, oy] of [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]]) put(gx + ox, gy + oy, GOAL);
  }
  const cx = R - 0.5, cy = R + CAR_DROP;
  for (const [ox, oy] of [[0, -3], [-1, -2], [0, -2], [1, -2], [-1, -1], [0, -1], [1, -1], [-2, 0], [-1, 0], [0, 0], [1, 0], [2, 0], [-2, 1], [2, 1]]) {
    put(cx + ox, cy + oy, CAR);
  }
  ctx.putImageData(img, 0, 0);
}

/// What the goal line says for a goal `name` `metres` away.
export function goalLine(name: string, metres: number): string {
  const d = metres >= 1000 ? `${(metres / 1000).toFixed(1)} KM` : `${Math.round(metres / 50) * 50} M`;
  return `> ${name} · ${d}`;
}
