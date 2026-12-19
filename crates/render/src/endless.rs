//! Drawing Endless mode: the generated land in square tiles around the car, and the road in chunks, built as the
//! car drives and recycled once they fall out of view.
//!
//! Performance: each tile is one mesh (its trees baked in), so the whole view is about a hundred and fifty draw
//! calls. Land reaches about 1.3 km ahead and 450 m behind. Tiles near the car use a 4 m grid, further ones 8, 16
//! and 32 m, with skirts hanging down from their edges so the seams between detail levels never show sky. Gaps
//! are built before finer detail, nearest the way the car is heading first, off the page's thread.

use std::collections::{HashMap, HashSet};

use apex_spec::endless::{Biome, Endless, RoadKind, RoadPoint, EDGE, KERB_WIDTH, ROAD_WIDTH, STEP};
use glam::{Mat4, Quat, Vec3};

use crate::mesh::MeshData;
use crate::props::Prop;
use crate::scene::{DrawItem, MeshId};
use crate::street::StreetLamp;

/// A postcard place in view: its solid and glowing meshes, and its lamps.
type Card = (MeshId, Option<MeshId>, Vec<StreetLamp>);
use crate::Renderer;

/// Side of a land tile, m.
pub const TILE: f64 = 128.0;
/// How far round the car land is drawn to the sides and behind, m.
pub const VIEW: f64 = 700.0;
/// Land is drawn mostly ahead, where the car is going: round a point [`LEAD`] m up the road, out to [`LEAD_R`] m
/// (so about 1.3 km ahead and 600 m to each side), and round the car itself out to [`BEHIND`] m.
pub const LEAD: f64 = 500.0;
pub const LEAD_R: f64 = 800.0;
pub const BEHIND: f64 = 450.0;
/// How far ahead of the car the road is generated for the land and drawn, m.
pub const AHEAD: f64 = LEAD + LEAD_R + TILE;
/// How far past the last chunk in view the road is generated, so the places along it are known, m.
const PLACES_AHEAD: f64 = 1100.0;
/// Road samples per road chunk.
const CHUNK: usize = apex_spec::city::CHUNK;

/// Marks a vertex as water for the scene shader (the red channel, offset by the depth there; see
/// `water_surface` in scene.wgsl). Far below any colour.
pub const WATER_CODE: f32 = -10.0;
const LINE: [f32; 3] = [0.92, 0.92, 0.9];
const KERB_RED: [f32; 3] = [0.82, 0.18, 0.15];

/// Grid spacing for a tile `d` metres from the car that was built at `had`: as [`cell_for`], but a tile only
/// changes detail once it is well past a boundary, so one sitting on it never flips back and forth.
fn cell_keep(d: f64, had: Option<f64>) -> f64 {
    let cell = cell_for(d);
    match had {
        Some(c) if c > 0.0 && c != cell && (cell_for(d - 25.0) == c || cell_for(d + 25.0) == c) => {
            c
        }
        _ => cell,
    }
}

/// Where land is wanted: round the car (sides and behind) and round a point up the road (ahead).
#[derive(Clone, Copy, Default)]
struct Reach {
    car: [f64; 2],
    lead: [f64; 2],
}

impl Reach {
    /// How far a tile is outside the land wanted, m (0 or less: inside).
    fn outside(&self, ix: i32, iy: i32) -> f64 {
        let (x, y) = ((ix as f64 + 0.5) * TILE, (iy as f64 + 0.5) * TILE);
        let car = (x - self.car[0]).hypot(y - self.car[1]) - BEHIND;
        let lead = (x - self.lead[0]).hypot(y - self.lead[1]) - LEAD_R;
        car.min(lead)
    }

    /// The tiles that may be in reach.
    fn tiles(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        let lo = [
            self.car[0].min(self.lead[0]) - LEAD_R.max(BEHIND),
            self.car[1].min(self.lead[1]) - LEAD_R.max(BEHIND),
        ];
        let hi = [
            self.car[0].max(self.lead[0]) + LEAD_R.max(BEHIND),
            self.car[1].max(self.lead[1]) + LEAD_R.max(BEHIND),
        ];
        let (x0, x1) = ((lo[0] / TILE).floor() as i32, (hi[0] / TILE).floor() as i32);
        let (y0, y1) = ((lo[1] / TILE).floor() as i32, (hi[1] / TILE).floor() as i32);
        (y0..=y1)
            .flat_map(move |iy| (x0..=x1).map(move |ix| (ix, iy)))
            .filter(|&(ix, iy)| self.outside(ix, iy) <= 0.0)
    }
}

/// The chunks of `line` with a sample within `reach` of `(x, y)`.
fn chunks_near(line: &apex_spec::endless::Line, x: f64, y: f64, reach: f64) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let r2 = reach * reach;
    for p in line.points().iter().step_by(8) {
        if (p.pos[0] - x).powi(2) + (p.pos[1] - y).powi(2) < r2 {
            let k = (p.s / STEP).round() as u64 / CHUNK as u64;
            if out.last() != Some(&k) {
                out.push(k);
            }
        }
    }
    out.dedup();
    out
}

/// The road chunks drawn for a car `s` metres along the road: from a view behind to well ahead.
fn chunk_range(s: f64) -> (u64, u64) {
    let lo = ((s - VIEW).max(0.0) / STEP) as u64 / CHUNK as u64;
    let hi = ((s + LEAD + LEAD_R) / STEP) as u64 / CHUNK as u64;
    (lo, hi)
}

/// Grid spacing for a tile whose centre is `d` metres from the car.
fn cell_for(d: f64) -> f64 {
    // Each step to finer detail happens far enough out that the change is a pixel or two at the game's
    // resolution, where it would show as land popping nearer in.
    if d < 260.0 {
        4.0
    } else if d < 500.0 {
        8.0
    } else if d < 820.0 {
        16.0
    } else {
        // The far land, near the fog: its shape against the sky is what shows.
        32.0
    }
}

/// Land colour for a biome, by height, steepness and a little noise.
fn land_colour(b: Biome, z: f64, steep: f64, n: f64, stripe: bool) -> [f32; 3] {
    let shade = |c: [f32; 3], k: f64| c.map(|v| (v as f64 * k) as f32);
    match b {
        Biome::Meadow => {
            let c = if stripe {
                [0.36, 0.60, 0.28]
            } else {
                [0.33, 0.56, 0.25]
            };
            shade(c, 0.95 + 0.08 * n)
        }
        Biome::Forest => {
            let c = if steep > 0.45 {
                [0.36, 0.33, 0.25]
            } else {
                [0.20, 0.42, 0.20]
            };
            shade(c, 0.92 + 0.1 * n)
        }
        Biome::Desert => {
            let c = if steep > 0.4 {
                [0.72, 0.42, 0.26]
            } else {
                [0.88, 0.74, 0.48]
            };
            shade(c, 0.94 + 0.08 * n)
        }
        Biome::Alpine => {
            let c = if z + 8.0 * n > 42.0 && steep < 0.9 {
                [0.94, 0.95, 0.98]
            } else if steep > 0.5 {
                [0.50, 0.50, 0.53]
            } else {
                [0.34, 0.48, 0.30]
            };
            shade(c, 0.95 + 0.06 * n)
        }
        Biome::Ghat => {
            // Rice terraces: flooded paddies (sky-grey water) and green rice on the level steps, dark grass
            // banks between them, red laterite where the hillside is cut steep.
            // Terrace treads lie at whole steps of 4 m; anything between is a bank.
            let between = (z / 4.0).rem_euclid(1.0);
            let c = if steep > 0.6 {
                [0.62, 0.30, 0.18]
            } else if steep > 0.22 || (0.2..0.9).contains(&between) {
                [0.20, 0.32, 0.12]
            } else if n > 0.62 {
                [0.42, 0.52, 0.50]
            } else if stripe {
                [0.40, 0.60, 0.20]
            } else {
                [0.34, 0.54, 0.16]
            };
            shade(c, 0.93 + 0.09 * n)
        }
        Biome::Pass => {
            let c = if z + 8.0 * n > 62.0 && steep < 1.0 {
                [0.94, 0.95, 0.98]
            } else if steep > 0.5 {
                [0.46, 0.44, 0.45]
            } else {
                [0.40, 0.46, 0.32]
            };
            shade(c, 0.95 + 0.06 * n)
        }
        Biome::City => {
            // Dark paving slabs between the blocks.
            let c = if stripe {
                [0.13, 0.13, 0.15]
            } else {
                [0.11, 0.11, 0.13]
            };
            shade(c, 0.94 + 0.06 * n)
        }
        Biome::Dunes => {
            // Pale crests and windward backs, the slip faces in shadowed ochre.
            let sand = if z > 12.0 {
                [0.90, 0.70, 0.45]
            } else {
                [0.80, 0.58, 0.35]
            };
            let c = if steep > 0.45 {
                [0.62, 0.40, 0.23]
            } else if stripe {
                sand.map(|v| v * 1.04)
            } else {
                sand
            };
            shade(c, 0.93 + 0.1 * n)
        }
        Biome::SaltFlat => {
            // Cracked white salt crust in hexagon-ish plates.
            let c = if n > 0.55 {
                [0.70, 0.72, 0.76]
            } else {
                [0.95, 0.95, 0.97]
            };
            shade(c, 0.96 + 0.04 * n)
        }
        Biome::Volcanic => {
            // Black basalt low down, grey ash higher up, a rust-red rim near the top; rust cinder patches.
            let c = if steep > 0.6 {
                [0.10, 0.08, 0.08]
            } else if z > 300.0 {
                [0.42, 0.22, 0.14]
            } else if z > 120.0 || n > 0.7 {
                [0.34, 0.30, 0.28]
            } else if n > 0.55 {
                [0.22, 0.12, 0.10]
            } else {
                [0.12, 0.11, 0.10]
            };
            shade(c, 0.92 + 0.1 * n)
        }
        Biome::Tundra => {
            let c = if steep > 0.35 || n > 0.75 {
                [0.42, 0.44, 0.48]
            } else {
                [0.88, 0.91, 0.96]
            };
            shade(c, 0.95 + 0.06 * n)
        }
        Biome::Marsh => {
            // Olive reed beds and dark peat.
            let c = if n > 0.6 {
                [0.20, 0.24, 0.14]
            } else if stripe {
                [0.42, 0.46, 0.22]
            } else {
                [0.36, 0.42, 0.20]
            };
            shade(c, 0.93 + 0.1 * n)
        }
        Biome::Vineyard => {
            // Vine rows (dark leaves on pale earth) on the slopes, grass on the steep banks.
            let c = if steep > 0.45 {
                [0.34, 0.50, 0.24]
            } else if stripe {
                [0.24, 0.36, 0.17]
            } else {
                [0.38, 0.34, 0.23]
            };
            shade(c, 0.95 + 0.06 * n)
        }
        Biome::Canyon => {
            // Strata on the walls: bands 7 m thick, each its own rock, streaked dark with desert varnish. Sand on
            // the floor, broken talus below the walls, pale caprock on the mesa tops.
            const STRATA: [[f32; 3]; 6] = [
                [0.56, 0.22, 0.12],
                [0.70, 0.33, 0.18],
                [0.62, 0.27, 0.15],
                [0.80, 0.50, 0.33],
                [0.66, 0.30, 0.16],
                [0.86, 0.66, 0.46],
            ];
            let c = if steep > 0.3 {
                let band = STRATA[((z + 1.5 * n) / 7.0).floor().rem_euclid(6.0) as usize];
                let varnish = if n > 0.7 { 0.78 } else { 1.0 };
                band.map(|v| v * varnish)
            } else if steep > 0.2 {
                [0.58, 0.32, 0.19]
            } else if z > 60.0 {
                [0.84, 0.70, 0.52]
            } else {
                [0.72, 0.49, 0.30]
            };
            shade(c, 0.95 + 0.07 * n)
        }
    }
}

/// Tonight's look for a biome ([`Endless::variant`]): a colour multiplier on its land and plants. Variant 0
/// is the classic look; 1 and 2 are, for example, autumn or heather meadows, red-rock or white gypsum desert.
pub fn tint(b: Biome, v: u8) -> [f32; 3] {
    match (b, v) {
        (_, 0) | (Biome::City, _) => [1.0, 1.0, 1.0],
        (Biome::Meadow, 1) => [1.75, 1.0, 0.55],
        (Biome::Meadow, _) => [1.35, 0.72, 1.45],
        (Biome::Forest, 1) => [2.4, 0.95, 0.5],
        (Biome::Forest, _) => [1.5, 1.25, 1.1],
        (Biome::Desert, 1) => [0.9, 0.62, 0.55],
        (Biome::Desert, _) => [1.05, 1.2, 1.55],
        (Biome::Alpine, 1) => [1.25, 1.22, 1.3],
        (Biome::Alpine, _) => [1.55, 1.05, 0.6],
        (Biome::Ghat, 1) => [1.9, 1.0, 0.75],
        (Biome::Ghat, _) => [0.95, 1.15, 1.05],
        (Biome::Pass, 1) => [1.3, 1.3, 1.4],
        (Biome::Pass, _) => [0.75, 0.75, 0.85],
        (Biome::Canyon, 1) => [0.8, 0.8, 1.25],
        (Biome::Canyon, _) => [1.05, 0.95, 0.9],
        (Biome::Dunes, 1) => [1.05, 1.3, 1.6],
        (Biome::Dunes, _) => [1.08, 0.96, 0.82],
        (Biome::SaltFlat, 1) => [1.0, 0.82, 0.86],
        (Biome::SaltFlat, _) => [0.78, 0.86, 0.95],
        (Biome::Volcanic, 1) => [2.0, 2.1, 2.2],
        (Biome::Volcanic, _) => [1.6, 1.0, 0.8],
        (Biome::Tundra, 1) => [0.6, 0.66, 0.5],
        (Biome::Tundra, _) => [0.85, 0.95, 1.05],
        (Biome::Marsh, 1) => [1.5, 1.1, 0.7],
        (Biome::Marsh, _) => [0.8, 1.1, 1.0],
        (Biome::Vineyard, 1) => [1.8, 1.0, 0.55],
        (Biome::Vineyard, _) => [1.05, 0.95, 0.85],
    }
}

/// Colour of glowing lava.
const LAVA: [f32; 3] = [1.0, 0.36, 0.07];

/// One land tile: the ground on a grid of `cell` metres, with skirts, and (when detailed enough) its trees.
pub fn land_tile(e: &Endless, ix: i32, iy: i32, cell: f64) -> MeshData {
    land_tile_parts(e, ix, iy, cell).0
}

/// A land tile's solid mesh and its glowing parts (lava flows in the lava fields), drawn unlit.
pub fn land_tile_parts(e: &Endless, ix: i32, iy: i32, cell: f64) -> (MeshData, MeshData) {
    let mut m = MeshData::default();
    let mut glow = MeshData::default();
    let n = (TILE / cell) as usize;
    let (x0, y0) = (ix as f64 * TILE, iy as f64 * TILE);
    // Keep the land under the road. A grid triangle that reaches over the asphalt has all its corners within
    // EDGE + 1.5 cells of the centreline, so those corners are held at or below the road's height, a little
    // lower on coarse grids. Otherwise a coarse triangle from a bank could cover the road.
    let reach = EDGE + 1.5 * cell;
    // Heights on the grid with a ring of one extra cell all round, so normals at the tile's edge match its
    // neighbour's and the land shades smoothly across tiles.
    let w = n + 3;
    let (z, raw): (Vec<f64>, Vec<f64>) = (0..w)
        .flat_map(|j| (0..w).map(move |i| (i, j)))
        .map(|(i, j)| {
            let (x, y) = (x0 + (i as f64 - 1.0) * cell, y0 + (j as f64 - 1.0) * cell);
            let h = e.height(x, y);
            match e.road_near_low(x, y, reach) {
                Some((d, road)) => {
                    let sink = (0.15 + 0.1 * (cell - 4.0))
                        * (1.0 - ((d - EDGE) / (1.5 * cell)).clamp(0.0, 1.0));
                    (h.min(road) - sink.max(0.05), h)
                }
                None => (h, h),
            }
        })
        .unzip();
    let zg = |i: usize, j: usize| z[(j + 1) * w + i + 1];
    let at = |i: usize, j: usize| {
        Vec3::new(
            (x0 + i as f64 * cell) as f32,
            (y0 + j as f64 * cell) as f32,
            zg(i, j) as f32,
        )
    };
    // Per grid point: the smooth normal (from the slope across its neighbours) and the land's colour there, so
    // the ground is shaded and coloured smoothly instead of in flat cells.
    let mut normal = Vec::with_capacity((n + 1) * (n + 1));
    let mut colour = Vec::with_capacity((n + 1) * (n + 1));
    for j in 0..=n {
        for i in 0..=n {
            let (zi, zj) = (z[(j + 1) * w + i + 1], i + 1);
            let slope = |g: &[f64]| {
                (
                    (g[(j + 1) * w + zj + 1] - g[(j + 1) * w + zj - 1]) / (2.0 * cell),
                    (g[(j + 2) * w + zj] - g[j * w + zj]) / (2.0 * cell),
                )
            };
            let (dx, dy) = slope(&z);
            normal.push(
                Vec3::new(-dx as f32, -dy as f32, 1.0)
                    .normalize()
                    .to_array(),
            );
            // How steep the land itself is (not the cut the road sinks into it), for rock or grass.
            let (rx, ry) = slope(&raw);
            let steep = rx.hypot(ry) * 0.9;
            let (px, py) = (x0 + i as f64 * cell, y0 + j as f64 * cell);
            let noise = apex_spec::endless::noise2(e.seed() ^ 0x5EED, px / 11.0, py / 11.0);
            let stripe = ((px / 8.0 + 0.5).floor() as i64).rem_euclid(2) == 0;
            let mut col = [0.0f32; 3];
            for (b, wgt) in e.biomes(px, py) {
                let k = land_colour(b, zi, steep, noise, stripe);
                let t = tint(b, e.variant(b));
                for a in 0..3 {
                    col[a] += (k[a] * t[a]).min(1.0) * wgt as f32;
                }
            }
            colour.push(col);
        }
    }
    let grid = |i: usize, j: usize| j * (n + 1) + i;
    for j in 0..n {
        for i in 0..n {
            let c = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            let (cx, cy) = (x0 + (i as f64 + 0.5) * cell, y0 + (j as f64 + 0.5) * cell);
            let (lo, hi) = c.iter().fold((f64::MAX, f64::MIN), |(a, b), v| {
                (a.min(v.z as f64), b.max(v.z as f64))
            });
            let steep = (hi - lo) / cell;
            let ids = [
                grid(i, j),
                grid(i + 1, j),
                grid(i + 1, j + 1),
                grid(i, j + 1),
            ];
            let mut cols = ids.map(|g| colour[g]);
            let lava: f64 = e
                .biomes(cx, cy)
                .into_iter()
                .filter(|(b, _)| *b == Biome::Volcanic)
                .map(|(_, w)| w)
                .sum();
            // Lava flows: thin winding ribbons where a noise field crosses zero, kept off the road.
            if lava > 0.6 && steep < 0.6 {
                let f = apex_spec::endless::noise2(e.seed() ^ 0x1A7A, cx / 120.0, cy / 120.0)
                    + 0.25 * apex_spec::endless::noise2(e.seed() ^ 0x1A7B, cx / 30.0, cy / 30.0);
                let width = if e.variant(Biome::Volcanic) == 1 {
                    0.04
                } else {
                    0.08
                };
                if f.abs() < width * (cell / 4.0).sqrt()
                    && e.distance_to_road(cx, cy, EDGE + 5.0).is_none()
                {
                    let heat = (1.0 - f.abs() / width) as f32;
                    let lift = Vec3::Z * 0.06;
                    glow.quad(c.map(|v| v + lift), LAVA.map(|v| v * (0.55 + 0.6 * heat)));
                    cols = [[0.05, 0.03, 0.03]; 4];
                }
            }
            m.quad_smooth(c, ids.map(|g| normal[g]), cols);
            // Rivers and lakes: a sheet at the water's surface over every cell that dips below it, shaded as
            // water per pixel (see `water_surface` in scene.wgsl). The surface is taken at each corner, so
            // neighbouring cells share it and a river that falls with the land runs on as one sheet instead of
            // stepping down cell by cell (the steps showed the bank through them); a dry corner takes the
            // cell's highest water, which the bank there hides. Each corner carries a code instead of a colour:
            // red is WATER_CODE plus the depth there (negative where the bank stands above the water, so the
            // shoreline falls inside the cell), green and blue the current, m/s.
            let levels = c.map(|v| e.water_raw(v.x as f64, v.y as f64).map(|w| w.0));
            let top = levels
                .iter()
                .flatten()
                .copied()
                .chain(e.water_raw(cx, cy).map(|w| w.0))
                .reduce(f64::max);
            if let Some(top) = top {
                // Never over a road (placement rule: water never lies on a road). Anywhere over the cell, the
                // corners, edge middles and middle, a road within reach must stand clear above the water, as a
                // bridge does; and the water is never drawn across the road's own strip.
                let road_clear = || {
                    let probe = |a: f32, b: f32| c[0] + (c[1] - c[0]) * a + (c[3] - c[0]) * b;
                    [0.0f32, 0.5, 1.0].iter().all(|&a| {
                        [0.0f32, 0.5, 1.0].iter().all(|&b| {
                            let q = probe(a, b);
                            // Probes are half a cell apart: reach far enough that no road slips between.
                            e.road_near(q.x as f64, q.y as f64, EDGE + 0.75 * cell)
                                .is_none_or(|(_, rz)| rz > top + 0.3)
                        })
                    })
                };
                if lo < top && e.distance_to_road(cx, cy, EDGE + 1.0).is_none() && road_clear() {
                    // A dry corner never holds the sheet above its own ground (it showed as water standing on a
                    // slope): it dips just under the bank there, so the shoreline falls inside the cell.
                    let z = [0, 1, 2, 3].map(|k| match levels[k] {
                        Some(l) => l as f32,
                        None => (top as f32).min(c[k].z - 0.3),
                    });
                    let flat = [0, 1, 2, 3].map(|k| Vec3::new(c[k].x, c[k].y, z[k]));
                    let [fx, fy] = e.water_flow(cx, cy).map(|v| v as f32);
                    let code = [0, 1, 2, 3]
                        .map(|k| [WATER_CODE + (z[k] - c[k].z).clamp(-4.0, 4.0), fx, fy]);
                    glow.quad_colored(flat, code);
                }
            }
        }
    }
    // Skirts: hang each edge down a few metres, so a coarser neighbour never leaves a gap.
    let drop = Vec3::Z * (1.0 + cell as f32 * 0.4);
    let skirt = [0.2f32, 0.25, 0.18];
    for k in 0..n {
        for (a, b) in [
            (at(k, 0), at(k + 1, 0)),
            (at(k + 1, n), at(k, n)),
            (at(n, k), at(n, k + 1)),
            (at(0, k + 1), at(0, k)),
        ] {
            m.quad([a - drop, b - drop, b, a], skirt);
        }
    }
    if cell <= 8.0 {
        trees(e, ix, iy, &mut m);
    }
    (m, glow)
}

/// Ground cover along a road chunk: tufts of grass (dry, lush, frosted or reeds by land), the odd flower, and
/// rows of vines in the wine hills. Only near the road, where it is seen up close; the far land stays plain.
/// Tufts are small closed spikes, so they light the same from every side. The land is looked up at a few
/// distances out once every 8 m and shared by everything between, since each lookup searches the road.
fn cover(e: &Endless, k: u64, pts: &[RoadPoint], tunnels: &[(f64, f64)], m: &mut MeshData) {
    let mut rng = crate::landmarks::hash(e.seed() ^ 0x6A55, k) | 1;
    let mut next = || {
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        (rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f32 / (1u64 << 53) as f32
    };
    const GROUP: usize = 4;
    for group in pts.chunks(GROUP) {
        let p = &group[group.len() / 2];
        if p.bridge > 0.01
            || tunnels
                .iter()
                .any(|&(a, b)| p.s > a - 15.0 && p.s < b + 15.0)
        {
            continue;
        }
        // The land dealt by how much of each is here, so the verge's grass changes over the same half kilometre
        // as the ground does.
        let pick = (crate::landmarks::hash(e.seed() ^ 0xB1E0, (p.s / STEP) as u64) >> 11) as f64
            / (1u64 << 53) as f64;
        let biome = e.biome_pick(p.pos[0], p.pos[1], pick);
        // Tufts per side per 2 m, how tall, and the colours at the root and the tip.
        let (count, tall, root, tip): (f32, f32, [f32; 3], [f32; 3]) = match biome {
            Biome::Meadow => (5.0, 0.6, [0.10, 0.20, 0.06], [0.42, 0.56, 0.20]),
            Biome::Forest => (3.5, 0.5, [0.06, 0.14, 0.06], [0.22, 0.40, 0.16]),
            Biome::Ghat => (5.0, 0.7, [0.06, 0.18, 0.06], [0.26, 0.52, 0.18]),
            Biome::Alpine => (3.5, 0.4, [0.08, 0.16, 0.10], [0.30, 0.46, 0.26]),
            Biome::Pass => (2.0, 0.4, [0.16, 0.14, 0.08], [0.46, 0.42, 0.24]),
            Biome::Marsh => (5.0, 1.3, [0.14, 0.16, 0.06], [0.52, 0.50, 0.24]),
            Biome::Vineyard => (2.5, 0.5, [0.14, 0.16, 0.06], [0.48, 0.48, 0.22]),
            Biome::Tundra => (2.0, 0.35, [0.18, 0.20, 0.18], [0.62, 0.64, 0.58]),
            Biome::Desert | Biome::Canyon => (1.2, 0.5, [0.30, 0.22, 0.12], [0.70, 0.58, 0.34]),
            Biome::Dunes | Biome::Volcanic => (0.5, 0.4, [0.20, 0.16, 0.10], [0.52, 0.44, 0.28]),
            Biome::City | Biome::SaltFlat => continue,
        };
        let dir = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
        let left = Vec3::new(-dir.y, dir.x, 0.0);
        let base = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, 0.0);
        let span = group.len() as f32 * STEP as f32;
        for side in [-1.0f32, 1.0] {
            let ground = OUT.map(|o| {
                let at = base + left * side * (EDGE as f32 + o);
                let (x, y) = (at.x as f64, at.y as f64);
                let clear =
                    e.water(x, y).is_none() && e.distance_to_road(x, y, EDGE + 0.8).is_none();
                (e.height(x, y) as f32, clear)
            });
            // Height and clearance `off` metres beyond the edge, between the samples.
            let land = |off: f32| -> Option<f32> {
                let seg = OUT.iter().rposition(|&o| o <= off).unwrap_or(0).min(2);
                let f = ((off - OUT[seg]) / (OUT[seg + 1] - OUT[seg])).clamp(0.0, 1.0);
                let (g0, g1) = (ground[seg], ground[seg + 1]);
                (if f < 0.5 { g0.1 } else { g1.1 }).then_some(g0.0 + (g1.0 - g0.0) * f)
            };
            // Vine rows: a leafy hedge on posts, parallel to the road, every 2.5 m.
            if biome == Biome::Vineyard {
                for row in 0..8 {
                    let off = 7.0 + row as f32 * 2.5;
                    let Some(z) = land(off) else { continue };
                    let at = base + left * side * (EDGE as f32 + off);
                    let shade = 0.8 + next() * 0.4;
                    // Rule: nothing on a road (a hairpin's other leg, a junction's other leg).
                    let reach = EDGE + 0.6;
                    if [-0.5f32, 0.0, 0.5].iter().any(|&f| {
                        let q = at + dir * (span * f);
                        e.distance_to_road(q.x as f64, q.y as f64, reach).is_some()
                    }) {
                        continue;
                    }
                    m.push_box(
                        Vec3::new(span - 0.6, 0.7, 1.1),
                        Quat::from_rotation_z(dir.y.atan2(dir.x)),
                        Vec3::new(at.x, at.y, z + 0.85),
                        [0.10 * shade, 0.24 * shade, 0.09 * shade],
                    );
                    let post = at - dir * (span * 0.5 - 0.3);
                    m.push_box(
                        Vec3::new(0.12, 0.12, 1.5),
                        Quat::IDENTITY,
                        Vec3::new(post.x, post.y, z + 0.7),
                        [0.30, 0.24, 0.18],
                    );
                }
            }
            let n = (count * group.len() as f32 + next()) as i32;
            for _ in 0..n {
                let off = OUT[0] + next().powi(2) * (OUT[3] - OUT[0]);
                let Some(z) = land(off) else { continue };
                let at = base + left * side * (EDGE as f32 + off) + dir * ((next() - 0.5) * span);
                let h = tall * (0.6 + next() * 0.8);
                // The shared lookups above are coarse: check this tuft itself keeps off every road.
                if e.distance_to_road(at.x as f64, at.y as f64, EDGE + 0.2 + h as f64 * 0.4)
                    .is_some()
                {
                    continue;
                }
                let flower = biome == Biome::Meadow && next() < 0.06;
                let tip = if flower {
                    [[0.95, 0.92, 0.80], [0.95, 0.80, 0.25], [0.70, 0.50, 0.85]]
                        [(next() * 3.0) as usize % 3]
                } else {
                    tip.map(|c| c * (0.8 + next() * 0.4))
                };
                // Two or three blades leaning out from one root.
                for b in 0..(2 + (next() * 2.0) as i32) {
                    let a = next() * std::f32::consts::TAU + b as f32;
                    let lean = Vec3::new(a.cos(), a.sin(), 0.0) * h * 0.35;
                    spike(
                        m,
                        Vec3::new(at.x, at.y, z - 0.08),
                        lean + Vec3::Z * h,
                        0.05 + h * 0.05,
                        root,
                        tip,
                    );
                }
            }
        }
    }
}

/// Distances beyond the road's edge, m, where ground cover samples the land.
const OUT: [f32; 4] = [1.2, 5.0, 11.0, 23.0];

/// A thin three-sided spike from `root` to `root + up`, its base `r` across: one grass blade or reed.
fn spike(m: &mut MeshData, root: Vec3, up: Vec3, r: f32, c0: [f32; 3], c1: [f32; 3]) {
    let tip = root + up;
    let b = [0.0f32, 2.094, 4.189].map(|a| root + Vec3::new(a.cos() * r, a.sin() * r, 0.0));
    for j in 0..3 {
        m.tri_colored([b[j], b[(j + 1) % 3], tip], [c0, c0, c1]);
    }
}

/// Trees (rocks in the desert) for a tile, baked into its mesh. Placed from the seed, clear of the road.
/// Trees (or rocks, spires, reeds) a land puts on a tile.
fn tree_count(biome: Biome) -> usize {
    match biome {
        Biome::Meadow => 12,
        Biome::Forest => 36,
        Biome::Desert => 5,
        Biome::Alpine => 12,
        Biome::Ghat => 36,
        Biome::Pass => 6,
        Biome::Canyon => 4,
        Biome::City => 0,
        Biome::Dunes => 2,
        Biome::SaltFlat => 0,
        Biome::Volcanic => 10,
        Biome::Tundra => 7,
        Biome::Marsh => 14,
        Biome::Vineyard => 4,
    }
}

fn trees(e: &Endless, ix: i32, iy: i32, m: &mut MeshData) {
    let (x0, y0) = (ix as f64 * TILE, iy as f64 * TILE);
    let mut rng =
        (e.seed() ^ (ix as u64).wrapping_mul(0x9E37_79B9) ^ (iy as u64).wrapping_mul(0x85EB_CA6B))
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            | 1;
    let mut next = || {
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        (rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    };
    // As many tries as the densest land here asks for; each try takes the land at its own spot (dealt by how much
    // of each land is there), and keeps the tree as often as that land has trees. So a forest thins out tree by
    // tree into the meadow beside it instead of stopping at a tile's edge.
    let tries = e
        .biomes(x0 + TILE / 2.0, y0 + TILE / 2.0)
        .iter()
        .map(|b| tree_count(b.0))
        .max()
        .unwrap_or(0);
    let cone = MeshData::cone(6);
    let cube = MeshData::unit_box();
    // A prop standing at `p`, turned and scaled.
    let stand = |p: Vec3, yaw: f32, scale: f32| {
        Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_z(yaw), p)
    };
    let put = |m: &mut MeshData, mesh: &MeshData, t: Mat4, col: [f32; 3], tn: [f32; 3]| {
        let col = [0, 1, 2].map(|a| (col[a] * tn[a]).min(1.0));
        let start = m.vertices.len();
        m.append(mesh, t);
        for v in &mut m.vertices[start..] {
            v.color = [
                v.color[0] * col[0],
                v.color[1] * col[1],
                v.color[2] * col[2],
            ];
        }
    };
    for _ in 0..tries {
        let (x, y) = (x0 + next() * TILE, y0 + next() * TILE);
        let (r1, r2) = (next() as f32, next() as f32);
        let (pick, keep) = (next(), next());
        let biome = e.biome_pick(x, y, pick);
        if keep * tries as f64 >= tree_count(biome) as f64 {
            continue;
        }
        let tn = tint(biome, e.variant(biome));
        let put =
            |m: &mut MeshData, mesh: &MeshData, t: Mat4, col: [f32; 3]| put(m, mesh, t, col, tn);
        if e.distance_to_road(x, y, EDGE + 9.0).is_some() {
            continue;
        }
        let h = e.height(x, y);
        let p = Vec3::new(x as f32, y as f32, h as f32);
        match biome {
            Biome::Ghat => {
                // A tropical tree or a big broadleaf.
                let height = 7.0 + r1 * 7.0;
                let (prop, tall) = if r2 < 0.6 {
                    (Prop::Tropical, 11.8)
                } else {
                    (Prop::BroadleafLarge, 8.4)
                };
                let shade = 0.8 + r2 * 0.3;
                put(
                    m,
                    prop.mesh(),
                    stand(p, r1 * 9.0, height / tall),
                    [shade; 3],
                );
            }
            Biome::Desert | Biome::Canyon | Biome::Pass
                if biome != Biome::Pass || h > 60.0 || r1 < 0.5 =>
            {
                // A weathered rock, a cactus in the desert, now and then a sandstone stack in the canyons.
                let (prop, s) = match biome {
                    Biome::Desert if r1 < 0.35 => (Prop::Cactus, 0.8 + r2 * 0.6),
                    Biome::Canyon if r1 < 0.06 => (Prop::Sandstone, 0.6 + r2 * 0.5),
                    Biome::Pass if h > 120.0 => (Prop::RockSnowy, 1.0 + r1 * 1.8),
                    _ if r1 < 0.5 => (Prop::RockLarge, 0.4 + r1 * 0.9),
                    _ => (Prop::Rock, 1.0 + r1 * 1.8),
                };
                let col = match (biome, prop) {
                    (_, Prop::Cactus) => [1.0; 3],
                    (Biome::Pass, _) => [0.85; 3],
                    _ => [1.15, 0.78, 0.6],
                };
                put(
                    m,
                    prop.mesh(),
                    stand(p - Vec3::Z * 0.2 * s, r2 * 9.0, s),
                    col,
                );
            }
            Biome::Volcanic | Biome::Dunes => {
                // Basalt spires (and the odd dark rock in the sand).
                let s = 1.2 + r1 * 3.5;
                let tall = if biome == Biome::Volcanic {
                    2.6 + r2 * 3.0
                } else {
                    0.7
                };
                let t = Mat4::from_scale_rotation_translation(
                    Vec3::new(s, s * 0.8, s * tall),
                    Quat::from_rotation_z(r2 * 3.0),
                    p + Vec3::Z * s * tall * 0.35,
                );
                put(
                    m,
                    &cube,
                    t,
                    if biome == Biome::Volcanic {
                        [0.09, 0.08, 0.08]
                    } else {
                        [0.45, 0.30, 0.2]
                    },
                );
            }
            Biome::Tundra => {
                // Stunted spruce, frosted.
                let height = 3.0 + r1 * 4.0;
                put(
                    m,
                    Prop::PineSnowy.mesh(),
                    stand(p, r2 * 9.0, height / 9.7),
                    [0.8 + r2 * 0.4; 3],
                );
            }
            Biome::Marsh => {
                // A clump of reeds, never standing in open water; now and then a bush.
                if e.water(x, y).is_some() {
                    continue;
                }
                if r1 < 0.2 {
                    put(m, Prop::Bush.mesh(), stand(p, r2 * 9.0, 0.8 + r2), [0.9; 3]);
                    continue;
                }
                for i in 0..4 {
                    let a = r1 * 6.0 + i as f32 * 1.6;
                    let off = Vec3::new(a.cos(), a.sin(), 0.0) * (0.6 + r2);
                    put(
                        m,
                        Prop::Reeds.mesh(),
                        stand(p + off, a, 0.9 + (i as f32 * 0.37 + r1).fract() * 0.8),
                        [1.0; 3],
                    );
                }
            }
            Biome::Vineyard => {
                // A tall, slim cypress.
                let height = 7.0 + r1 * 6.0;
                put(
                    m,
                    &cone,
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(height * 0.16, height * 0.16, height),
                        Quat::IDENTITY,
                        p,
                    ),
                    [0.08, 0.22, 0.12].map(|c| c * (0.8 + r2 * 0.4)),
                );
            }
            Biome::Alpine if h > 40.0 => {}
            _ => {
                let alpine = matches!(biome, Biome::Alpine | Biome::Pass);
                let height = (5.0 + r1 * 6.0) * if alpine { 1.6 } else { 1.0 };
                let shade = 0.8 + r2 * 0.3;
                let conifer = alpine || biome == Biome::Forest && r1 < 0.5;
                // Now and then a bush instead, in the open country.
                if !conifer && r2 < 0.15 {
                    put(
                        m,
                        Prop::Bush.mesh(),
                        stand(p, r1 * 9.0, 0.8 + r1),
                        [shade; 3],
                    );
                    continue;
                }
                let (prop, tall) = match (conifer, r2 < 0.5) {
                    (true, true) => (Prop::PineTall, 13.4),
                    (true, false) => (Prop::Pine, 10.6),
                    (false, true) => (Prop::Broadleaf, 8.1),
                    (false, false) => (Prop::BroadleafLarge, 8.4),
                };
                let col = if alpine {
                    [0.75 * shade, 0.9 * shade, 0.85 * shade]
                } else {
                    [shade; 3]
                };
                put(m, prop.mesh(), stand(p, r1 * 9.0 + r2, height / tall), col);
            }
        }
    }
}

/// The road between samples `pts[0]` and `pts[last]`: asphalt, edge lines, a dashed centre line, kerbs.
/// The road as two meshes: the running surface, drawn with the road material ([`ROAD_MATERIAL`]) so the
/// shader paints asphalt, setts or gravel per pixel at their true size, and the marks on it (lines, studs,
/// kerbs) as ordinary matte surfaces.
///
/// The surface's vertex colours are not colours: red and green carry the road's direction (as `0.5 + 0.5 *
/// dir`), and blue carries the road kind and the position across the road, as `(kind + 0.98 * across) / 6`
/// with `across` from 0 (left edge) to 1 (right edge) and kind 0 asphalt, 1 highway, 2 lane, 3 gravel, 4 cobbles,
/// 5 a patch of newer asphalt.
pub fn road_mesh(pts: &[RoadPoint]) -> (MeshData, MeshData) {
    let mut surf = MeshData::default();
    let mut m = MeshData::default();
    let hw = (ROAD_WIDTH / 2.0) as f32;
    let kw = KERB_WIDTH as f32;
    let at = |p: &RoadPoint| {
        (
            Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32),
            Vec3::new(-p.dir[1] as f32, p.dir[0] as f32, 0.0),
        )
    };
    for w in pts.windows(2) {
        let ((p, l), (q, lq)) = (at(&w[0]), at(&w[1]));
        let up = Vec3::Z * 0.02;
        let kind = w[0].kind;
        let k = (w[0].s / STEP).round() as i64;
        let code = |kind: f32, across: f32, d: [f64; 2]| {
            [
                0.5 + 0.5 * d[0] as f32,
                0.5 + 0.5 * d[1] as f32,
                (kind + 0.98 * across.clamp(0.0, 1.0)) / 6.0,
            ]
        };
        // Two strips across, so `across` interpolates exactly between the edges; where two kinds of road meet,
        // eight, each of one kind or the other in patches (`RoadPoint::kind_at`, which the tyres feel too).
        let mixer = if w[0].mix > 0.0 { &w[0] } else { &w[1] };
        let strips: &[(f32, f32)] = if mixer.mix > 0.0 {
            &[
                (-1.0, -0.75),
                (-0.75, -0.5),
                (-0.5, -0.25),
                (-0.25, 0.0),
                (0.0, 0.25),
                (0.25, 0.5),
                (0.5, 0.75),
                (0.75, 1.0),
            ]
        } else {
            &[(-1.0, 0.0), (0.0, 1.0)]
        };
        for &(x0, x1) in strips {
            let (a0, a1) = (x0 * 0.5 + 0.5, x1 * 0.5 + 0.5);
            let kn = road_kind_code(mixer.kind_at(w[0].s + STEP / 2.0, ((a0 + a1) / 2.0) as f64));
            surf.quad_colored(
                [
                    p + l * x0 * hw + up,
                    q + lq * x0 * hw + up,
                    q + lq * x1 * hw + up,
                    p + l * x1 * hw + up,
                ],
                [
                    code(kn, a0, w[0].dir),
                    code(kn, a0, w[1].dir),
                    code(kn, a1, w[1].dir),
                    code(kn, a1, w[0].dir),
                ],
            );
        }
        // Now and then a patch of newer, darker asphalt over one lane.
        let s = w[0].s;
        let cell = (s / 37.0).floor();
        let h = crate::landmarks::hash(0xA5F1, cell as u64);
        let from = cell * 37.0 + crate::landmarks::unit(h, 1) as f64 * 20.0;
        let patched = matches!(kind, RoadKind::Asphalt | RoadKind::Lane);
        let chance = if kind == RoadKind::Lane { 0.7 } else { 0.3 };
        if patched
            && crate::landmarks::unit(h, 0) < chance
            && s >= from
            && s < from + 4.0 + crate::landmarks::unit(h, 2) as f64 * 10.0
        {
            let side = if h & 1 == 0 { 1.0f32 } else { -1.0 };
            let (x0, x1) = (side * 0.4, side * (hw - 0.6));
            let (x0, x1) = if side > 0.0 { (x0, x1) } else { (x1, x0) };
            let e = Vec3::Z * 0.022;
            let (u0, u1) = (x0 / (2.0 * hw) + 0.5, x1 / (2.0 * hw) + 0.5);
            surf.quad_colored(
                [
                    p + l * x0 + e,
                    q + lq * x0 + e,
                    q + lq * x1 + e,
                    p + l * x1 + e,
                ],
                [
                    code(5.0, u0, w[0].dir),
                    code(5.0, u0, w[1].dir),
                    code(5.0, u1, w[1].dir),
                    code(5.0, u1, w[0].dir),
                ],
            );
        }
        let e = Vec3::Z * 0.025;
        let lined = matches!(kind, RoadKind::Asphalt | RoadKind::Highway);
        for s in [-1.0f32, 1.0] {
            if !lined {
                break;
            }
            let (a0, a1) = (p + l * s * (hw - 0.45), p + l * s * (hw - 0.2));
            let (b0, b1) = (q + lq * s * (hw - 0.45), q + lq * s * (hw - 0.2));
            if s > 0.0 {
                m.quad([a0 + e, b0 + e, b1 + e, a1 + e], LINE);
            } else {
                m.quad([a1 + e, b1 + e, b0 + e, a0 + e], LINE);
            }
        }
        if kind == RoadKind::Highway {
            // A double centre line, and a white stud every few metres between.
            for (c0, c1) in [(-0.26f32, -0.14f32), (0.14, 0.26)] {
                m.quad(
                    [
                        p + l * c0 + e,
                        q + lq * c0 + e,
                        q + lq * c1 + e,
                        p + l * c1 + e,
                    ],
                    [0.95, 0.78, 0.22],
                );
            }
            if k % 3 == 0 {
                let c = 0.07f32;
                let f = q - p;
                let stud = Vec3::Z * 0.04;
                m.quad(
                    [
                        p - l * c + stud,
                        p + f * 0.12 - l * c + stud,
                        p + f * 0.12 + l * c + stud,
                        p + l * c + stud,
                    ],
                    [1.0, 1.0, 1.0],
                );
            }
        } else if kind == RoadKind::Asphalt && (k / 2) % 2 == 0 {
            let c = 0.08f32;
            m.quad(
                [p - l * c + e, q - lq * c + e, q + lq * c + e, p + l * c + e],
                LINE,
            );
        }
        if w[0].kerb && lined {
            let col = if k % 2 == 0 { KERB_RED } else { LINE };
            for s in [-1.0f32, 1.0] {
                let (a0, a1) = (p + l * s * hw, p + l * s * (hw + kw));
                let (b0, b1) = (q + lq * s * hw, q + lq * s * (hw + kw));
                if s > 0.0 {
                    m.quad([a0 + up, b0 + up, b1 + up, a1 + up], col);
                } else {
                    m.quad([a1 + up, b1 + up, b0 + up, a0 + up], col);
                }
            }
        }
    }
    (surf, m)
}

/// Draw-item alpha that selects the road material in the scene shader (see [`road_mesh`]).
pub const ROAD_MATERIAL: f32 = 7.0;

fn road_kind_code(kind: RoadKind) -> f32 {
    match kind {
        RoadKind::Asphalt => 0.0,
        RoadKind::Highway => 1.0,
        RoadKind::Lane => 2.0,
        RoadKind::Gravel => 3.0,
        RoadKind::Cobbles => 4.0,
    }
}

/// Parapet blocks on the drop-off side of mountain roads (ghats and passes), painted in alternating yellow and
/// white as on Indian ghat roads. Only scenery: the physics does not know about them.
///
/// `own` is the road these samples are on (as [`Endless::nearest`] numbers them): nothing is set down on another
/// road's asphalt, as where the two legs of a junction still overlap.
pub fn roadside(
    e: &Endless,
    own: usize,
    pts: &[RoadPoint],
    tunnels: &[(f64, f64)],
    m: &mut MeshData,
) {
    const OUT: f64 = EDGE + 0.9;
    let free = |x: f64, y: f64| !crate::gore::on_other_road(e, own, x, y, -1.0);
    let cube = MeshData::unit_box();
    for (i, p) in pts.iter().enumerate().step_by(2) {
        // The city has pavements and the tunnels walls instead.
        if crate::tunnel::inside(tunnels, p.s, 2.0) || e.biome(p.pos[0], p.pos[1]) == Biome::City {
            continue;
        }
        let left = [-p.dir[1], p.dir[0]];
        // Over a river or lake the road is a bridge: a girder down each side and a parapet on top.
        if e.bridge(p) {
            bridge_span(p, &free, m);
            continue;
        }
        let mountain =
            matches!(e.biome(p.pos[0], p.pos[1]), Biome::Ghat | Biome::Pass) || p.hairpin;
        for side in [-1.0, 1.0] {
            let at =
                |o: f64| e.height(p.pos[0] + left[0] * o * side, p.pos[1] + left[1] * o * side);
            // Only where the land falls away beyond the road; elsewhere, marker posts.
            // Round the outside of a hairpin too, as on real ghats.
            let outside_pin = p.hairpin && side * p.curvature < 0.0;
            if !mountain || (at(14.0) > p.z - 3.0 && !outside_pin) {
                marker_post(e, p, side, &free, m);
                continue;
            }
            let k = (p.s / STEP).round() as i64 + i as i64;
            let col = if (k / 2) % 2 == 0 {
                [0.96, 0.86, 0.2]
            } else {
                [0.95, 0.95, 0.92]
            };
            let pos = Vec3::new(
                (p.pos[0] + left[0] * OUT * side) as f32,
                (p.pos[1] + left[1] * OUT * side) as f32,
                p.z as f32 + 0.22,
            );
            if !free(pos.x as f64, pos.y as f64) {
                continue;
            }
            let t = Mat4::from_scale_rotation_translation(
                Vec3::new(1.1, 0.3, 0.45),
                Quat::from_rotation_z(p.dir[1].atan2(p.dir[0]) as f32),
                pos,
            );
            let start = m.vertices.len();
            m.append(&cube, t);
            for v in &mut m.vertices[start..] {
                v.color = [
                    v.color[0] * col[0],
                    v.color[1] * col[1],
                    v.color[2] * col[2],
                ];
            }
        }
    }
}

/// Two samples' worth of bridge at `p`: girders under the deck's edges and parapets along them.
fn bridge_span(p: &RoadPoint, free: &dyn Fn(f64, f64) -> bool, m: &mut MeshData) {
    let cube = MeshData::unit_box();
    let left = [-p.dir[1], p.dir[0]];
    let yaw = Quat::from_rotation_z(p.dir[1].atan2(p.dir[0]) as f32);
    let len = (2.0 * STEP) as f32 + 0.1;
    for side in [-1.0, 1.0] {
        let o = (EDGE + 0.3) * side;
        let at = Vec3::new(
            (p.pos[0] + left[0] * o) as f32,
            (p.pos[1] + left[1] * o) as f32,
            p.z as f32,
        );
        if !free(at.x as f64, at.y as f64) {
            continue;
        }
        for (size, dz, col) in [
            ([len, 0.6, 1.6], -1.6, [0.35, 0.34, 0.33]),
            ([len, 0.35, 0.9], 0.0, [0.62, 0.60, 0.56]),
        ] {
            let t = Mat4::from_scale_rotation_translation(
                Vec3::from(size),
                yaw,
                at + Vec3::Z * (dz + size[2] * 0.5),
            );
            let start = m.vertices.len();
            m.append(&cube, t);
            for v in &mut m.vertices[start..] {
                v.color = [
                    v.color[0] * col[0],
                    v.color[1] * col[1],
                    v.color[2] * col[2],
                ];
            }
        }
    }
    // A pier every 24 m, down into the water.
    if ((p.s / STEP).round() as i64).rem_euclid((24.0 / STEP) as i64) < 2 {
        let t = Mat4::from_scale_rotation_translation(
            Vec3::new(1.4, (2.0 * EDGE) as f32, 9.0),
            yaw,
            Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32 - 6.2),
        );
        let start = m.vertices.len();
        m.append(&cube, t);
        for v in &mut m.vertices[start..] {
            v.color = [v.color[0] * 0.4, v.color[1] * 0.39, v.color[2] * 0.38];
        }
    }
}

/// Spacing of the marker posts along the road, m (a multiple of 2 * STEP).
const POST_EVERY: f64 = 20.0;

/// A white marker post with a reflector beside the road every [`POST_EVERY`] m, as on country roads. Posts
/// passing at a steady rhythm are one of the clearest cues of speed: at 100 km/h about one and a half go by a
/// second, at 200 km/h about three. Only scenery: the physics does not know about them.
fn marker_post(
    e: &Endless,
    p: &RoadPoint,
    side: f64,
    free: &dyn Fn(f64, f64) -> bool,
    m: &mut MeshData,
) {
    let k = (p.s / STEP).round() as i64;
    if k.rem_euclid((POST_EVERY / STEP) as i64) != 0 {
        return;
    }
    const OUT: f64 = EDGE + 1.0;
    let left = [-p.dir[1], p.dir[0]];
    let (x, y) = (
        p.pos[0] + left[0] * OUT * side,
        p.pos[1] + left[1] * OUT * side,
    );
    if !free(x, y) {
        return;
    }
    let ground = e.land(x, y).min(p.z + 0.5).max(p.z - 1.5) as f32;
    let yaw = Quat::from_rotation_z(p.dir[1].atan2(p.dir[0]) as f32);
    let cube = MeshData::unit_box();
    let mut add = |size: Vec3, z: f32, col: [f32; 3]| {
        let t = Mat4::from_scale_rotation_translation(
            size,
            yaw,
            Vec3::new(x as f32, y as f32, ground + z),
        );
        let start = m.vertices.len();
        m.append(&cube, t);
        for v in &mut m.vertices[start..] {
            v.color = [
                v.color[0] * col[0],
                v.color[1] * col[1],
                v.color[2] * col[2],
            ];
        }
    };
    add(Vec3::new(0.14, 0.14, 1.0), 0.5, [0.95, 0.95, 0.92]);
    add(Vec3::new(0.15, 0.15, 0.16), 0.86, [0.12, 0.12, 0.12]);
    // Amber on the right of the road, white on the left (as in most of Europe), facing the traffic.
    let glint = if side < 0.0 {
        [1.0, 0.62, 0.12]
    } else {
        [0.98, 0.98, 0.98]
    };
    add(Vec3::new(0.16, 0.1, 0.08), 0.86, glint);
}

pub use apex_spec::city::chunk_points;

struct Tile {
    mesh: MeshId,
    glow: Option<MeshId>,
    cell: f64,
}

/// A built road chunk: its solid mesh, the glowing parts (city lights, tunnel strips) and its lights.
struct Chunk {
    mesh: MeshId,
    /// The running surface, drawn with the road material.
    road: Option<MeshId>,
    glow: Option<MeshId>,
    lamps: Vec<StreetLamp>,
}

/// The endless world as the renderer sees it: the generator plus the tiles and road chunks built so far.
pub struct EndlessScene {
    pub road: Endless,
    tiles: HashMap<(i32, i32), Tile>,
    chunks: HashMap<u64, Chunk>,
    /// Chunks of the branch roads at junctions, by junction and chunk number.
    spur_chunks: HashMap<(i64, u64), Chunk>,
    /// The wonders in view, by region: solid and glowing meshes.
    wonders: HashMap<(i64, i64), (MeshId, Option<MeshId>)>,
    /// The postcard places in view, by road and window: solid and glowing meshes, and their lamps.
    postcards: HashMap<(i64, i64), Card>,
    /// The roadside scenes in view, the same way.
    life: HashMap<(i64, i64), Card>,
    /// The start and finish gates of the great roads in view, by street and window * 2 (+1 for a finish).
    gates: HashMap<(i64, i64), Card>,
    /// Where the postcards were last looked for, and the road's version then.
    cards_at: ([f64; 2], u64),
    /// The road's [`Endless::version`] the chunks were built for, and the junction then waiting.
    version: u64,
    pending: Option<apex_spec::endless::Junction>,
    free: Vec<MeshId>,
    /// Distance along the road of the car, m.
    s: f64,
    /// How brightly the city's lights burn (1 as built; the flow meter raises it).
    pub glow: f32,
    /// Junctions decided so far, in order, as (junction id, took the branch): a world builder elsewhere replays them.
    forks: Vec<(i64, bool)>,
    /// Set when the meshes are built off the page's thread: jobs wait here to be sent and come back by `deliver`.
    remote: Option<Remote>,
    /// Where the car was at the last update: x, y and distance along the road.
    car: [f64; 3],
    /// The land wanted round the car then.
    reach: Reach,
}

/// Build jobs handed to a [`WorldBuilder`] on another thread: those not yet sent, and those sent and not back.
#[derive(Default)]
struct Remote {
    queue: Vec<(Job, u64)>,
    flying: HashSet<Job>,
}

/// How many build jobs may be out at once: enough to keep a worker busy, few enough that the nearest go first.
const IN_FLIGHT: usize = 24;
/// Sorts finer detail for land already there after every gap.
const GAP_FIRST: f64 = 1e6;
/// How far either side of the road a junction's decision can change the land, m.
const REDO_REACH: f64 = 260.0;

impl EndlessScene {
    pub fn new(seed: u64) -> Self {
        Self::on(Endless::new(seed))
    }

    /// The open world of `seed` (see [`Endless::world`]).
    pub fn world(seed: u64) -> Self {
        Self::on(Endless::world(seed))
    }

    fn on(road: Endless) -> Self {
        Self {
            road,
            tiles: HashMap::new(),
            chunks: HashMap::new(),
            spur_chunks: HashMap::new(),
            wonders: HashMap::new(),
            postcards: HashMap::new(),
            life: HashMap::new(),
            gates: HashMap::new(),
            cards_at: ([f64::MAX; 2], 0),
            version: 0,
            pending: None,
            free: Vec::new(),
            s: 0.0,
            glow: 1.0,
            forks: Vec::new(),
            remote: None,
            car: [0.0; 3],
            reach: Reach::default(),
        }
    }

    /// Take a leg of the junction waiting ahead (see [`Endless::take`]), remembering it for a remote builder.
    pub fn take(&mut self, id: i64, branch: bool) -> bool {
        let ok = self.road.take(id, branch);
        if ok {
            self.forks.push((id, branch));
        }
        ok
    }

    /// The junctions decided so far, in order.
    pub fn forks(&self) -> &[(i64, bool)] {
        &self.forks
    }

    /// Where the car was at the last update: `[x, y, s]`.
    pub fn car(&self) -> [f64; 3] {
        self.car
    }

    /// Build meshes off this thread (true): `update` then only queues jobs, collected by `take_jobs`, and the
    /// meshes arrive by `deliver`. False builds them here again.
    pub fn set_remote(&mut self, on: bool) {
        if on != self.remote.is_some() {
            self.remote = on.then(Remote::default);
        }
    }

    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    /// The jobs queued since the last call, each with the road version it is for, marked as sent.
    pub fn take_jobs(&mut self) -> Vec<(Job, u64)> {
        let Some(r) = &mut self.remote else {
            return Vec::new();
        };
        let jobs = std::mem::take(&mut r.queue);
        r.flying.extend(jobs.iter().map(|j| j.0));
        jobs
    }

    /// Put a mesh built elsewhere into the world. Dropped (and asked for again) when the road has changed since
    /// the job was sent, or when its place is no longer wanted. True when it was used.
    pub fn deliver(&mut self, renderer: &mut Renderer, device: &wgpu::Device, b: Built) -> bool {
        if let Some(r) = &mut self.remote {
            r.flying.remove(&b.job);
        }
        if b.version != self.road.version() || !self.wanted(b.job) {
            return false;
        }
        self.install(renderer, device, b);
        true
    }

    /// Forget a job the remote builder could not build, so it is asked for again.
    pub fn drop_job(&mut self, job: Job) {
        if let Some(r) = &mut self.remote {
            r.flying.remove(&job);
        }
    }

    /// Whether a job's place is still in view and not built yet at that detail.
    fn wanted(&self, job: Job) -> bool {
        let s = self.car[2];
        match job {
            Job::Tile { ix, iy, cell } => {
                self.reach.outside(ix, iy) <= TILE
                    && self
                        .tiles
                        .get(&(ix, iy))
                        .is_none_or(|t| t.cell != cell as f64)
            }
            Job::Chunk(k) => {
                let (lo, hi) = chunk_range(s);
                (lo..=hi).contains(&k) && !self.chunks.contains_key(&k)
            }
            Job::Spur { id, k } => {
                !self.spur_chunks.contains_key(&(id, k)) && branch_line(&self.road, id).is_some()
            }
        }
    }

    /// Ask for a job: built here at once, or queued for the remote builder unless it is already on its way.
    /// True when it was built here.
    fn order(&mut self, renderer: &mut Renderer, device: &wgpu::Device, job: Job) -> bool {
        if let Some(r) = &mut self.remote {
            if r.flying.len() + r.queue.len() < IN_FLIGHT
                && !r.flying.contains(&job)
                && !r.queue.iter().any(|q| q.0 == job)
            {
                r.queue.push((job, self.road.version()));
            }
            return false;
        }
        let built = match job {
            Job::Chunk(k) => build_chunk(&mut self.road, k),
            Job::Spur { id, k } => build_road(&mut self.road, id, k),
            Job::Tile { ix, iy, cell } => Some(build_tile(&self.road, ix, iy, cell)),
        };
        if let Some(b) = built {
            self.install(renderer, device, b);
        }
        true
    }

    /// Upload a built job's meshes and keep them in the world, replacing what stood in its place.
    fn install(&mut self, renderer: &mut Renderer, device: &wgpu::Device, b: Built) {
        let opt = |s: &mut Self, renderer: &mut Renderer, m: &MeshData| {
            (!m.vertices.is_empty()).then(|| s.upload(renderer, device, m))
        };
        match b.job {
            Job::Tile { ix, iy, cell } => {
                let id = match self.tiles.remove(&(ix, iy)) {
                    Some(old) => {
                        self.free.extend(old.glow);
                        renderer.replace_mesh(device, old.mesh, &b.mesh);
                        old.mesh
                    }
                    None => self.upload(renderer, device, &b.mesh),
                };
                let glow = opt(self, renderer, &b.glow);
                self.tiles.insert(
                    (ix, iy),
                    Tile {
                        mesh: id,
                        glow,
                        cell: cell as f64,
                    },
                );
            }
            Job::Chunk(_) | Job::Spur { .. } => {
                let road = opt(self, renderer, &b.road);
                let mesh = self.upload(renderer, device, &b.mesh);
                let glow = opt(self, renderer, &b.glow);
                let c = Chunk {
                    mesh,
                    road,
                    glow,
                    lamps: b.lamps,
                };
                let old = match b.job {
                    Job::Chunk(k) => self.chunks.insert(k, c),
                    Job::Spur { id, k } => self.spur_chunks.insert((id, k), c),
                    Job::Tile { .. } => None,
                };
                if let Some(o) = old {
                    self.free.push(o.mesh);
                    self.free.extend(o.road);
                    self.free.extend(o.glow);
                }
            }
        }
    }

    fn upload(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        data: &MeshData,
    ) -> MeshId {
        match self.free.pop() {
            Some(id) => {
                renderer.replace_mesh(device, id, data);
                id
            }
            None => renderer.add_mesh(device, data),
        }
    }

    /// Bring the world around `car` up to date, building at most `budget` land tiles (nearest first).
    /// Returns how many tiles are still waiting.
    pub fn update(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        car: Vec3,
        budget: usize,
    ) -> usize {
        self.update_within(renderer, device, car, budget, &mut || true)
    }

    /// Like [`EndlessScene::update`], but stops building land tiles (after the first) once `more` says the
    /// frame's time is spent.
    pub fn update_within(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        car: Vec3,
        budget: usize,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        let (cx, cy) = (car.x as f64, car.y as f64);
        // The open world: load the roads round the car and drive the nearest (its distances are its own).
        let main_before = self.road.main_id();
        self.road.aim(cx, cy);
        if self.road.main_id() != main_before {
            if let Some(s) = self.road.locate(cx, cy, 1e5) {
                self.s = s;
            }
        }
        if let Some(s) = self.road.locate_near(cx, cy, 300.0, self.s) {
            self.s = s;
        }
        self.car = [cx, cy, self.s];
        // Road for blending the land up to the far edge of the view, and kept well behind.
        self.road.ensure_x(cx + AHEAD + 100.0);
        self.road.ensure(self.s + AHEAD);
        self.road.trim(self.s - 2500.0);

        // A junction was decided: the road past it is the other leg now, and places past it are known. Rebuild
        // those chunks, and the farther land, which may have been built before the road there was generated.
        if self.road.version() != self.version {
            self.version = self.road.version();
            if let Some(j) = self.pending {
                let from = j.s - 250.0;
                let span = CHUNK as f64 * STEP;
                let redo: Vec<u64> = self
                    .chunks
                    .keys()
                    .copied()
                    .filter(|&k| (k + 1) as f64 * span >= from)
                    .collect();
                for k in redo {
                    if let Some(c) = self.chunks.remove(&k) {
                        self.free.push(c.mesh);
                        self.free.extend(c.road);
                        self.free.extend(c.glow);
                    }
                }
                let legs: Vec<(i64, u64)> = self
                    .spur_chunks
                    .keys()
                    .copied()
                    .filter(|k| k.0 == j.id)
                    .collect();
                for k in legs {
                    if let Some(c) = self.spur_chunks.remove(&k) {
                        self.free.push(c.mesh);
                        self.free.extend(c.road);
                        self.free.extend(c.glow);
                    }
                }
                // Only the land beside the road from the split on can have changed (the leg taken is the road now,
                // and the road past where both legs stopped is new): rebuild those tiles, keep the rest.
                let mut redo = HashSet::new();
                let mut at = j.s - 250.0;
                while let Some(p) = self.road.at(at) {
                    let r = REDO_REACH;
                    for iy in ((p.pos[1] - r) / TILE).floor() as i32
                        ..=((p.pos[1] + r) / TILE).floor() as i32
                    {
                        for ix in ((p.pos[0] - r) / TILE).floor() as i32
                            ..=((p.pos[0] + r) / TILE).floor() as i32
                        {
                            redo.insert((ix, iy));
                        }
                    }
                    at += 32.0;
                }
                for (k, t) in self.tiles.iter_mut() {
                    if redo.contains(k) {
                        t.cell = -1.0;
                    }
                }
            }
        }
        self.pending = self.road.junction();

        // Road chunks within view.
        let first = (self.road.road().front().map_or(0.0, |p| p.s) / STEP) as u64;
        let (lo, hi) = chunk_range(self.s);
        let stale: Vec<u64> = self
            .chunks
            .keys()
            .copied()
            .filter(|&k| k < lo || k > hi)
            .collect();
        for k in stale {
            if let Some(c) = self.chunks.remove(&k) {
                self.free.push(c.mesh);
                self.free.extend(c.road);
                self.free.extend(c.glow);
            }
        }
        // Every chunk in view is generated in full before it is built: a chunk built while the road ahead was
        // still being generated would stay short, leaving a gap in the asphalt.
        // Places along a chunk are only known once the road is generated a kilometre past them.
        self.road
            .ensure(((hi + 1) * CHUNK as u64) as f64 * STEP + PLACES_AHEAD);
        for k in lo..=hi {
            // The open world draws every road alike, below.
            if self.road.is_world() {
                break;
            }
            if self.chunks.contains_key(&k) || k * (CHUNK as u64) < first {
                continue;
            }
            // Only a chunk the road has been generated through, in full, is built (see `chunk_points`).
            if chunk_points(&self.road, k).is_none() {
                continue;
            }
            self.order(renderer, device, Job::Chunk(k));
        }

        // The branch roads: the leg on offer at the junction ahead (built a chunk at a time as it is generated)
        // and legs left behind.
        let span = CHUNK as f64 * STEP;
        let mut wanted = Vec::new();
        for (line, j, live) in self.road.spurs() {
            for k in lo..=hi {
                let b = (k + 1) as f64 * span;
                if b < j.s || (live && b > line.end_s()) {
                    continue;
                }
                wanted.push((j.id, k));
            }
        }
        // The open world's roads (the one driven too): the chunks of each within view of the car.
        if self.road.is_world() {
            let main = self.road.main_id().map(|id| (id, self.road.line()));
            for (id, line) in main
                .into_iter()
                .chain(self.road.streets().map(|(id, l, _)| (id, l)))
            {
                for k in chunks_near(line, cx, cy, VIEW.max(LEAD + LEAD_R)) {
                    wanted.push((id, k));
                }
            }
        }
        // The town streets, a chunk at a time like the branches.
        for (id, line, _) in self.road.streets() {
            if self.road.is_world() {
                break;
            }
            let s0 = line.points().front().map_or(0.0, |p| p.s);
            for k in lo..=hi {
                let (a, b) = (k as f64 * span, (k + 1) as f64 * span);
                if b < s0 || a > line.end_s() {
                    continue;
                }
                wanted.push((id, k));
            }
        }
        let stale: Vec<(i64, u64)> = self
            .spur_chunks
            .keys()
            .copied()
            .filter(|k| !wanted.contains(k))
            .collect();
        for k in stale {
            if let Some(c) = self.spur_chunks.remove(&k) {
                self.free.push(c.mesh);
                self.free.extend(c.road);
                self.free.extend(c.glow);
            }
        }
        for (id, k) in wanted {
            if self.spur_chunks.contains_key(&(id, k)) {
                continue;
            }
            self.order(renderer, device, Job::Spur { id, k });
        }

        // The wonders in view (never one on a road), with their beacons.
        let near: Vec<_> = self
            .road
            .discoveries_near(cx, cy, VIEW + 150.0)
            .into_iter()
            .filter(|d| {
                self.road
                    .distance_to_road(d.pos[0], d.pos[1], 45.0)
                    .is_none()
            })
            .collect();
        let gone: Vec<(i64, i64)> = self
            .wonders
            .keys()
            .copied()
            .filter(|r| !near.iter().any(|d| d.region == *r))
            .collect();
        for r in gone {
            if let Some((m, g)) = self.wonders.remove(&r) {
                self.free.push(m);
                self.free.extend(g);
            }
        }
        for d in near {
            if self.wonders.contains_key(&d.region) {
                continue;
            }
            let (lit, glow) = crate::wonders::wonder(&self.road, &d);
            let m = self.upload(renderer, device, &lit);
            let g = (!glow.vertices.is_empty()).then(|| self.upload(renderer, device, &glow));
            self.wonders.insert(d.region, (m, g));
        }

        // The postcard places in view (open world only).
        let fresh = self.cards_at.1 != self.road.version()
            || (self.cards_at.0[0] - cx).hypot(self.cards_at.0[1] - cy) > 60.0;
        let cards = if fresh {
            self.cards_at = ([cx, cy], self.road.version());
            self.road.postcards_near(cx, cy, VIEW + 300.0)
        } else {
            Vec::new()
        };
        let gone: Vec<(i64, i64)> = self
            .postcards
            .keys()
            .copied()
            .filter(|key| fresh && !cards.iter().any(|c| c.key == *key))
            .collect();
        for key in gone {
            if let Some((m, g, _)) = self.postcards.remove(&key) {
                self.free.push(m);
                self.free.extend(g);
            }
        }
        for c in cards {
            if self.postcards.contains_key(&c.key) {
                continue;
            }
            let b = crate::postcards::postcard(&self.road, &c);
            let m = self.upload(renderer, device, &b.lit);
            let g = (!b.glow.vertices.is_empty()).then(|| self.upload(renderer, device, &b.glow));
            self.postcards.insert(c.key, (m, g, b.lamps));
        }
        // Roadside life, near enough to matter.
        if fresh {
            let scenes = self.road.roadlife_near(cx, cy, VIEW);
            let gone: Vec<(i64, i64)> = self
                .life
                .keys()
                .copied()
                .filter(|key| !scenes.iter().any(|c| c.key == *key))
                .collect();
            for key in gone {
                if let Some((m, g, _)) = self.life.remove(&key) {
                    self.free.push(m);
                    self.free.extend(g);
                }
            }
            for c in scenes {
                if self.life.contains_key(&c.key) {
                    continue;
                }
                let b = crate::roadlife::scene(&self.road, &c);
                let m = self.upload(renderer, device, &b.lit);
                let g =
                    (!b.glow.vertices.is_empty()).then(|| self.upload(renderer, device, &b.glow));
                self.life.insert(c.key, (m, g, b.lamps));
            }
        }

        // The start and finish gates of the great roads in view.
        if fresh {
            let mut ends = Vec::new();
            for g in self.road.great_roads_near(cx, cy, VIEW) {
                ends.push(((g.key.0, g.key.1 * 2), g.start, false));
                ends.push(((g.key.0, g.key.1 * 2 + 1), g.end, true));
            }
            let gone: Vec<(i64, i64)> = self
                .gates
                .keys()
                .copied()
                .filter(|key| !ends.iter().any(|e| e.0 == *key))
                .collect();
            for key in gone {
                if let Some((m, g, _)) = self.gates.remove(&key) {
                    self.free.push(m);
                    self.free.extend(g);
                }
            }
            for (key, p, finish) in ends {
                if self.gates.contains_key(&key) {
                    continue;
                }
                let b = crate::postcards::great_gate(&self.road, &p, finish);
                let m = self.upload(renderer, device, &b.lit);
                let g =
                    (!b.glow.vertices.is_empty()).then(|| self.upload(renderer, device, &b.glow));
                self.gates.insert(key, (m, g, b.lamps));
            }
        }

        // Land tiles within reach (mostly ahead), at the detail their distance from the car calls for.
        let lead = self
            .road
            .at(self.s + LEAD)
            .map_or([cx, cy], |p| [p.pos[0], p.pos[1]]);
        self.reach = Reach {
            car: [cx, cy],
            lead,
        };
        let reach = self.reach;
        let centre =
            |ix: i32, iy: i32| ((ix as f64 + 0.5) * TILE - cx).hypot((iy as f64 + 0.5) * TILE - cy);
        let gone: Vec<(i32, i32)> = self
            .tiles
            .keys()
            .copied()
            .filter(|&(ix, iy)| reach.outside(ix, iy) > TILE)
            .collect();
        for k in gone {
            if let Some(t) = self.tiles.remove(&k) {
                self.free.push(t.mesh);
                self.free.extend(t.glow);
            }
        }
        // Gaps first (land not there at all), nearest the way the car is heading first; then finer detail for
        // land already there, nearest the car first.
        let ahead = self
            .road
            .at(self.s + TILE)
            .map_or([cx, cy], |p| [p.pos[0], p.pos[1]]);
        let mut want: Vec<(f64, i32, i32, f64)> = Vec::new();
        for (ix, iy) in reach.tiles() {
            let d = centre(ix, iy);
            let had = self.tiles.get(&(ix, iy)).map(|t| t.cell);
            let cell = cell_keep(d, had);
            if had == Some(cell) {
                continue;
            }
            let near =
                ((ix as f64 + 0.5) * TILE - ahead[0]).hypot((iy as f64 + 0.5) * TILE - ahead[1]);
            let key = match had {
                None => near.min(d),
                Some(_) => GAP_FIRST + d,
            };
            want.push((key, ix, iy, cell));
        }
        want.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut built = 0;
        let mut sent = 0;
        for &(_, ix, iy, cell) in want.iter() {
            if self.remote.is_some() {
                self.order(
                    renderer,
                    device,
                    Job::Tile {
                        ix,
                        iy,
                        cell: cell as u32,
                    },
                );
                sent += 1;
                continue;
            }
            if built >= budget || (built > 0 && !more()) {
                break;
            }
            built += 1;
            self.order(
                renderer,
                device,
                Job::Tile {
                    ix,
                    iy,
                    cell: cell as u32,
                },
            );
        }
        want.len() - built - sent.min(want.len() - built)
    }

    /// Draw items for the land and road.
    pub fn items(&self, out: &mut Vec<DrawItem>) {
        let item = |mesh| DrawItem {
            mesh,
            model: Mat4::IDENTITY,
            color: [1.0; 4],
        };
        out.extend(self.tiles.values().map(|t| item(t.mesh)));
        // Lava glows whatever the hour: unlit, at full strength.
        out.extend(
            self.tiles
                .values()
                .filter_map(|t| t.glow)
                .map(|g| DrawItem {
                    mesh: g,
                    model: Mat4::IDENTITY,
                    color: [1.0, 1.0, 1.0, 0.0],
                }),
        );
        out.extend(self.spur_chunks.values().map(|c| item(c.mesh)));
        // The road surfaces, in the road material.
        out.extend(
            self.chunks
                .values()
                .chain(self.spur_chunks.values())
                .filter_map(|c| c.road)
                .map(|mesh| DrawItem {
                    mesh,
                    model: Mat4::IDENTITY,
                    color: [1.0, 1.0, 1.0, ROAD_MATERIAL],
                }),
        );
        for (m, g, _) in self
            .postcards
            .values()
            .chain(self.life.values())
            .chain(self.gates.values())
        {
            out.push(item(*m));
            if let Some(g) = g {
                out.push(DrawItem {
                    mesh: *g,
                    model: Mat4::IDENTITY,
                    color: [1.0, 1.0, 1.0, 0.0],
                });
            }
        }
        for (m, g) in self.wonders.values() {
            out.push(item(*m));
            if let Some(g) = g {
                out.push(DrawItem {
                    mesh: *g,
                    model: Mat4::IDENTITY,
                    color: [1.0, 1.0, 1.0, 0.0],
                });
            }
        }
        for c in self.chunks.values() {
            out.push(item(c.mesh));
        }
        // Every road's lights: the main road's and the other roads' alike (in the open world every street but the
        // one the car is on is drawn as a side road).
        for c in self.chunks.values().chain(self.spur_chunks.values()) {
            if let Some(g) = c.glow {
                // Unlit, so the lights glow and bloom.
                out.push(DrawItem {
                    mesh: g,
                    model: Mat4::IDENTITY,
                    color: [self.glow, self.glow, self.glow, 0.0],
                });
            }
        }
    }

    /// The streetlights, neon signs and tunnel lamps of the road built so far.
    pub fn lamps(&self) -> impl Iterator<Item = &StreetLamp> {
        self.chunks
            .values()
            .chain(self.spur_chunks.values())
            .flat_map(|c| c.lamps.iter())
            .chain(self.postcards.values().flat_map(|p| p.2.iter()))
            .chain(self.life.values().flat_map(|p| p.2.iter()))
            .chain(self.gates.values().flat_map(|p| p.2.iter()))
    }

    /// Height of the ground, m.
    pub fn height(&self, x: f32, y: f32) -> f32 {
        self.road.height(x as f64, y as f64) as f32
    }

    /// Distance along the road of the car, m.
    pub fn distance(&self) -> f64 {
        self.s
    }

    /// The biome the car is in.
    pub fn biome(&self) -> Biome {
        self.road
            .at(self.s)
            .map_or(Biome::Meadow, |p| self.road.biome(p.pos[0], p.pos[1]))
    }
}

/// The far mountain ranges drawn on the horizon for a biome (see [`crate::scene::Scene::range`]): height (the
/// sine of the highest peaks' elevation), snow, flat tops and sharp ridges.
pub fn biome_range(b: Biome) -> [f32; 4] {
    match b {
        // Far snowy peaks beyond the fields.
        Biome::Meadow => [0.09, 0.55, 0.0, 0.7],
        Biome::Forest => [0.13, 0.65, 0.0, 0.8],
        // Low mesas on the skyline.
        Biome::Desert => [0.06, 0.0, 0.85, 0.1],
        // Snow-capped peaks all round.
        Biome::Alpine => [0.24, 0.85, 0.0, 0.9],
        // Steep green escarpment ridges.
        Biome::Ghat => [0.16, 0.0, 0.0, 0.6],
        // The highest, most jagged and snowiest.
        Biome::Pass => [0.3, 1.0, 0.0, 1.0],
        // None: the canyon's own mesas stand all round, and painted ones above the haze looked to float.
        Biome::Canyon => [0.0, 0.0, 0.0, 0.0],
        // Dark hills behind the towers.
        Biome::City => [0.05, 0.2, 0.0, 0.5],
        Biome::Dunes => [0.04, 0.0, 0.3, 0.2],
        Biome::SaltFlat => [0.1, 0.7, 0.0, 0.8],
        Biome::Volcanic => [0.22, 0.0, 0.0, 1.0],
        Biome::Tundra => [0.12, 1.0, 0.3, 0.4],
        Biome::Marsh => [0.05, 0.3, 0.0, 0.3],
        Biome::Vineyard => [0.1, 0.4, 0.0, 0.7],
    }
}

impl EndlessScene {
    /// How much city glow lights the sky where the car is (1 in the city, fading in and out at its borders).
    pub fn sky_glow(&self) -> f32 {
        let Some(p) = self.road.at(self.s) else {
            return 0.0;
        };
        self.road
            .biomes(p.pos[0], p.pos[1])
            .iter()
            .filter(|(b, _)| *b == Biome::City)
            .map(|(_, w)| *w as f32)
            .sum()
    }

    /// Valley mist where the car is (see [`crate::scene::Scene::mist`]): it pools in low ground and over water,
    /// in the lands that hold it, thickest in the hours round dawn (`night` 0 day to 1 full night) and lifting in
    /// rain. None on flat land, where the car would only sit in it.
    pub fn mist(&self, night: f32, rain: f32) -> [f32; 4] {
        let Some(p) = self.road.at(self.s) else {
            return [0.0; 4];
        };
        let (x, y) = (p.pos[0], p.pos[1]);
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        let mut wet = 0.0f64;
        for k in 0..12 {
            let a = k as f64 * std::f64::consts::TAU / 12.0;
            for r in [250.0, 600.0] {
                let (qx, qy) = (x + r * a.cos(), y + r * a.sin());
                let h = self.road.height(qx, qy);
                lo = lo.min(h);
                hi = hi.max(h);
                if self.road.water(qx, qy).is_some_and(|w| w >= h) {
                    wet += 1.0 / 24.0;
                }
            }
        }
        let relief = ((hi - lo) as f32 - 12.0).clamp(0.0, 60.0) / 60.0;
        let damp: f32 = self
            .road
            .biomes(x, y)
            .iter()
            .map(|(b, w)| {
                *w as f32
                    * match b {
                        Biome::Marsh | Biome::Forest | Biome::Ghat => 1.0,
                        Biome::Meadow | Biome::Vineyard | Biome::Alpine => 0.8,
                        Biome::Pass | Biome::Tundra => 0.5,
                        Biome::City | Biome::Volcanic => 0.25,
                        _ => 0.0,
                    }
            })
            .sum();
        let pooled = relief.max(wet as f32 * 0.8);
        // Strongest in the grey before dawn and the blue after dusk, faint at full night, none by day.
        let hour = (night * 1.6).min(1.0) * (1.0 - 0.45 * ((night - 0.65) / 0.35).clamp(0.0, 1.0));
        let density = 0.05 * damp * pooled.sqrt() * hour * (1.0 - rain).max(0.0);
        if density < 1e-4 {
            return [0.0; 4];
        }
        [lo as f32 + 8.0, density, 10.0 + 14.0 * relief, 0.0]
    }

    /// The far ranges where the car is, blended across biome borders.
    pub fn range(&self) -> [f32; 4] {
        let Some(p) = self.road.at(self.s) else {
            return biome_range(Biome::Meadow);
        };
        let mut out = [0.0; 4];
        for (b, w) in self.road.biomes(p.pos[0], p.pos[1]) {
            for (o, v) in out.iter_mut().zip(biome_range(b)) {
                *o += v * w as f32;
            }
        }
        out
    }
}

/// A piece of the endless world to build: a land tile at a grid spacing (m), a road chunk, or a chunk of the
/// branch road at junction `id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Job {
    Tile { ix: i32, iy: i32, cell: u32 },
    Chunk(u64),
    Spur { id: i64, k: u64 },
}

impl Job {
    /// The job as four numbers `[kind, a, b, c]` (kind 0 tile `ix, iy, cell`, 1 chunk `k`, 2 spur `id, k`).
    pub fn to_f64s(self) -> [f64; 4] {
        match self {
            Job::Tile { ix, iy, cell } => [0.0, ix as f64, iy as f64, cell as f64],
            Job::Chunk(k) => [1.0, k as f64, 0.0, 0.0],
            Job::Spur { id, k } => [2.0, id as f64, k as f64, 0.0],
        }
    }

    pub fn from_f64s(v: &[f64]) -> Option<Job> {
        Some(match (*v.first()? as i64, v.get(1..4)?) {
            (0, &[a, b, c]) => Job::Tile {
                ix: a as i32,
                iy: b as i32,
                cell: c as u32,
            },
            (1, &[a, _, _]) => Job::Chunk(a as u64),
            (2, &[a, b, _]) => Job::Spur {
                id: a as i64,
                k: b as u64,
            },
            _ => return None,
        })
    }
}

/// What a job built: the solid mesh, the road surface (drawn in the road material), the glowing parts, and the
/// lights, for the road version it was built on.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub job: Job,
    pub version: u64,
    pub mesh: MeshData,
    pub road: MeshData,
    pub glow: MeshData,
    pub lamps: Vec<StreetLamp>,
}

impl Built {
    fn new(job: Job, version: u64) -> Self {
        Self {
            job,
            version,
            mesh: MeshData::default(),
            road: MeshData::default(),
            glow: MeshData::default(),
            lamps: Vec::new(),
        }
    }

    /// Pack into bytes to pass between threads (little-endian 32-bit words).
    pub fn encode(&self) -> Vec<u8> {
        let mut w: Vec<u32> = Vec::new();
        let j = self.job.to_f64s();
        w.push(j[0] as u32);
        for v in &j[1..] {
            let b = (*v as i64) as u64;
            w.extend([b as u32, (b >> 32) as u32]);
        }
        w.extend([self.version as u32, (self.version >> 32) as u32]);
        for m in [&self.mesh, &self.road, &self.glow] {
            w.extend([m.vertices.len() as u32, m.indices.len() as u32]);
            w.extend_from_slice(bytemuck::cast_slice(&m.vertices));
            w.extend_from_slice(&m.indices);
        }
        w.push(self.lamps.len() as u32);
        for l in &self.lamps {
            let f = [
                l.foot.x, l.foot.y, l.foot.z, l.head.x, l.head.y, l.head.z, l.color[0], l.color[1],
                l.color[2], l.reach,
            ];
            w.extend(f.map(f32::to_bits));
        }
        w.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    /// Unpack what [`Built::encode`] made; None for anything malformed.
    pub fn decode(bytes: &[u8]) -> Option<Built> {
        if !bytes.len().is_multiple_of(4) {
            return None;
        }
        let w: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        let mut i = 0;
        let mut take = |n: usize| -> Option<&[u32]> {
            let s = w.get(i..i + n)?;
            i += n;
            Some(s)
        };
        let kind = take(1)?[0];
        let mut nums = [kind as f64, 0.0, 0.0, 0.0];
        for n in nums.iter_mut().skip(1) {
            let p = take(2)?;
            *n = ((p[0] as u64) | ((p[1] as u64) << 32)) as i64 as f64;
        }
        let job = Job::from_f64s(&nums)?;
        let p = take(2)?;
        let version = (p[0] as u64) | ((p[1] as u64) << 32);
        let mut b = Built::new(job, version);
        let per = std::mem::size_of::<crate::mesh::Vertex>() / 4;
        for m in [&mut b.mesh, &mut b.road, &mut b.glow] {
            let p = take(2)?;
            let (nv, ni) = (p[0] as usize, p[1] as usize);
            let v = take(nv * per)?;
            m.vertices = bytemuck::pod_collect_to_vec(v);
            m.indices = take(ni)?.to_vec();
            if m.indices.iter().any(|&x| x as usize >= nv) {
                return None;
            }
        }
        let n = take(1)?[0] as usize;
        for _ in 0..n {
            let f: Vec<f32> = take(10)?.iter().map(|&x| f32::from_bits(x)).collect();
            b.lamps.push(StreetLamp {
                foot: Vec3::new(f[0], f[1], f[2]),
                head: Vec3::new(f[3], f[4], f[5]),
                color: [f[6], f[7], f[8]],
                reach: f[9],
            });
        }
        Some(b)
    }
}

/// Build road chunk `k`: its surface, kerbs and roadside, landmarks, places, ground cover, city, tunnels and
/// gantries. None until the road is generated through the whole chunk.
fn build_chunk(road: &mut Endless, k: u64) -> Option<Built> {
    // Places along a chunk are only known once the road is generated a kilometre past them.
    road.ensure(((k + 1) * CHUNK as u64) as f64 * STEP + PLACES_AHEAD);
    let pts = chunk_points(road, k)?;
    let (s0, s1) = (pts[0].s, pts[pts.len() - 1].s);
    let tunnels = crate::tunnel::tunnels(road, s0 - 200.0, s1 + 200.0);
    let mut b = Built::new(Job::Chunk(k), road.version());
    let (surface, mut mesh) = road_mesh(&pts);
    b.road = surface;
    crate::gore::clip_paint(road, 0, &mut mesh);
    roadside(road, 0, &pts, &tunnels, &mut mesh);
    crate::landmarks::landmarks(road, k, &pts, &mut mesh, &mut b.glow);
    crate::places::places(road, &pts, &tunnels, &mut mesh);
    cover(road, k, &pts, &tunnels, &mut mesh);
    crate::city::endless(
        road,
        k,
        &pts,
        &tunnels,
        &mut mesh,
        &mut b.glow,
        &mut b.lamps,
    );
    crate::tunnel::build(&pts, &tunnels, &mut mesh, &mut b.glow, &mut b.lamps);
    crate::places::fork_gantry(road, &pts, &mut mesh, &mut b.glow);
    b.mesh = mesh;
    Some(b)
}

/// Build chunk `k` of the branch road at junction `id`.
/// The line of branch road or town street `id`, its number (as [`Endless::nearest`] counts lines) and how far
/// below the road it leaves it is drawn, m.
fn branch_line(road: &Endless, id: i64) -> Option<(&apex_spec::endless::Line, usize, f64)> {
    if road.main_id() == Some(id) {
        return Some((road.line(), 0, 0.0));
    }
    if let Some(i) = road.spurs().position(|sp| sp.1.id == id) {
        let (line, _, _) = road.spurs().nth(i)?;
        return Some((line, 1 + i, 0.03));
    }
    let (_, line, cross) = road.streets().find(|st| st.0 == id)?;
    // Streets along the road sit a hair below those across it, so the two never fight where they cross.
    Some((line, road.street_line(id)?, if cross { 0.03 } else { 0.05 }))
}

/// Build chunk `k` of branch road, town street or (in the open world) road `id`. Every road of the open world is
/// built in full, roadside, places and cities included, just as the road driven is.
pub fn build_road(road: &mut Endless, id: i64, k: u64) -> Option<Built> {
    if !road.is_world() {
        return build_spur(road, id, k);
    }
    let was = road.main_id();
    if !road.swap_main(id) {
        return None;
    }
    let built = build_chunk(road, k).map(|mut b| {
        b.job = Job::Spur { id, k };
        b
    });
    if let Some(w) = was {
        road.swap_main(w);
    }
    built
}

fn build_spur(road: &Endless, id: i64, k: u64) -> Option<Built> {
    let (line, own, below) = branch_line(road, id)?;
    let mut pts: Vec<RoadPoint> = (0..=CHUNK)
        .filter_map(|i| line.at((k * CHUNK as u64 + i as u64) as f64 * STEP))
        .collect();
    if pts.len() < 2 {
        return None;
    }
    // A hair below the road it leaves, so the two never fight where they overlap at the split.
    for p in &mut pts {
        p.z -= below;
    }
    let mut b = Built::new(Job::Spur { id, k }, road.version());
    let (surface, mut paint) = road_mesh(&pts);
    b.road = surface;
    crate::gore::clip_paint(road, own, &mut paint);
    let mut mesh = MeshData::default();
    roadside(road, own, &pts, &[], &mut mesh);
    // The divider between this leg and the road's.
    if let Some(g) = road.gores().find(|g| g.junction.id == id) {
        let (s0, s1) = (pts[0].s, pts[pts.len() - 1].s);
        let mut glow = MeshData::default();
        crate::gore::draw(g, s0, s1, &mut paint, &mut mesh, &mut glow);
        b.glow = glow;
    }
    paint.append(&mesh, Mat4::IDENTITY);
    b.mesh = paint;
    Some(b)
}

/// Build land tile `(ix, iy)` at grid spacing `cell` m.
fn build_tile(road: &Endless, ix: i32, iy: i32, cell: u32) -> Built {
    let mut b = Built::new(Job::Tile { ix, iy, cell }, road.version());
    (b.mesh, b.glow) = land_tile_parts(road, ix, iy, cell as f64);
    b
}

/// Builds the endless world's meshes away from the page (in a worker): its own copy of the road, generated from
/// the same seed and taking the same junctions, so it builds exactly what [`EndlessScene`] would.
pub struct WorldBuilder {
    road: Endless,
    applied: usize,
}

impl WorldBuilder {
    pub fn new(seed: u64) -> Self {
        let mut road = Endless::new(seed);
        road.set_auto(false);
        Self { road, applied: 0 }
    }

    /// A builder for the open world of `seed`.
    pub fn world(seed: u64) -> Self {
        Self {
            road: Endless::world(seed),
            applied: 0,
        }
    }

    /// Build `job` as the scene would with the car at `car` (`[x, y, s]`), after the junctions `forks` decided
    /// on the page (all of them so far, in order). None when it cannot be built (yet), or the forks don't match.
    pub fn build(&mut self, job: Job, forks: &[(i64, bool)], car: [f64; 3]) -> Option<Built> {
        let [cx, cy, s] = car;
        if self.road.is_world() {
            // The open world holds the roads round the car: the same as the page's, given the same car.
            self.road.aim(cx, cy);
            return match job {
                Job::Chunk(_) => None,
                Job::Spur { id, k } => build_road(&mut self.road, id, k),
                Job::Tile { ix, iy, cell } => Some(build_tile(&self.road, ix, iy, cell)),
            };
        }
        // Generate what the scene had, taking each junction the page took as the road reaches it.
        loop {
            self.road.ensure_x(cx + AHEAD + 100.0);
            self.road.ensure(s + AHEAD);
            if let Job::Chunk(k) = job {
                self.road
                    .ensure(((k + 1) * CHUNK as u64) as f64 * STEP + PLACES_AHEAD);
            }
            match (self.road.junction(), forks.get(self.applied)) {
                (Some(j), Some(&(id, branch))) if j.id == id => {
                    if !self.road.take(id, branch) {
                        return None;
                    }
                    self.applied += 1;
                }
                _ => break,
            }
        }
        if self.applied != forks.len() {
            return None;
        }
        self.road.trim(s - 2500.0);
        match job {
            Job::Chunk(k) => build_chunk(&mut self.road, k),
            Job::Spur { id, k } => build_spur(&self.road, id, k),
            Job::Tile { ix, iy, cell } => Some(build_tile(&self.road, ix, iy, cell)),
        }
    }
}

/// Builds a seed's world for `length` m as the game does, taking each junction's branch when `pick(id)` says so,
/// and checks everything built against the placement rules (see [`crate::rules`]).
pub fn scan_world(
    seed: u64,
    length: f64,
    pick: impl Fn(i64) -> bool,
) -> Vec<crate::rules::Violation> {
    use crate::rules;
    let mut road = Endless::new(seed);
    road.set_auto(false);
    let mut s = 0.0;
    while s < length {
        s += 100.0;
        road.ensure(s + PLACES_AHEAD + AHEAD);
        if let Some(j) = road.junction() {
            road.take(j.id, pick(j.id));
        }
    }
    road.ensure_x(road.at(length).map_or(0.0, |p| p.pos[0]) + AHEAD + 100.0);
    let mut out = Vec::new();
    let last = (length / STEP) as u64 / CHUNK as u64;
    for k in 1..last {
        if let Some(b) = build_chunk(&mut road, k) {
            rules::check_built(&road, &b, &mut out);
        }
        rules::buildings_on_road(&road, k, &mut out);
    }
    let spurs: Vec<(i64, f64, f64)> = road
        .spurs()
        .map(|(l, j, _)| (j.id, j.s, l.end_s()))
        .collect();
    let streets: Vec<(i64, f64, f64)> = road
        .streets()
        .map(|(id, l, _)| (id, l.points().front().map_or(0.0, |p| p.s), l.end_s()))
        .collect();
    for (id, s0, s1) in spurs.into_iter().chain(streets) {
        let (k0, k1) = (
            (s0 / STEP) as u64 / CHUNK as u64,
            (s1 / STEP) as u64 / CHUNK as u64,
        );
        for k in k0..=k1 {
            if let Some(b) = build_spur(&road, id, k) {
                rules::check_built(&road, &b, &mut out);
            }
        }
    }
    for (ix, iy) in rules::tiles_along(&road, 0.0, length, 40.0) {
        for cell in [4, 16] {
            let b = build_tile(&road, ix, iy, cell);
            rules::check_built(&road, &b, &mut out);
        }
    }
    rules::road_in_water(&road, &mut out);
    rules::junctions_without_divider(&road, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_builder_elsewhere_builds_what_the_scene_would() {
        // The page's road: generated as the car drives, taking the branch at the first junction.
        let mut page = Endless::new(77);
        page.set_auto(false);
        let mut forks = Vec::new();
        let mut s = 0.0;
        while forks.is_empty() && s < 40_000.0 {
            s += 200.0;
            page.ensure(s);
            if let Some(j) = page.junction() {
                assert!(page.take(j.id, true));
                forks.push((j.id, true));
            }
        }
        assert_eq!(forks.len(), 1, "no junction in 40 km");
        let s = s + 600.0;
        page.ensure(s + AHEAD);
        let p = page.at(s).unwrap();
        let car = [p.pos[0], p.pos[1], s];
        page.ensure_x(car[0] + AHEAD + 100.0);
        let k = (s / STEP) as u64 / CHUNK as u64;
        let (ix, iy) = (
            (car[0] / TILE).floor() as i32,
            (car[1] / TILE).floor() as i32,
        );
        // A builder that starts from nothing, told only the seed, the forks and where the car is.
        let mut far = WorldBuilder::new(77);
        let chunk = far.build(Job::Chunk(k), &forks, car).expect("chunk");
        assert_eq!(chunk, build_chunk(&mut page, k).unwrap());
        let tile = far
            .build(Job::Tile { ix, iy, cell: 4 }, &forks, car)
            .unwrap();
        assert_eq!(tile, build_tile(&page, ix, iy, 4));
        assert!(!tile.mesh.vertices.is_empty() && !chunk.road.vertices.is_empty());
        // And what it built survives the trip between threads.
        for b in [chunk, tile] {
            assert_eq!(Built::decode(&b.encode()), Some(b.clone()));
        }
        assert!(Built::decode(&[1, 2, 3]).is_none());
    }

    #[test]
    fn placement_rules_hold_across_seeds() {
        // Everything the world builder makes for a stretch of each seed, junctions taken both ways, checked
        // against the placement rules: nothing on a road, no water on a road, buildings off the roads, a divider
        // at every junction. Seed 3 had grass and a level crossing's rails standing on its roads, seed 1 a lake
        // over its road; both have junctions early on. (`examples/rule_scan` scans many more, longer.)
        for (seed, km) in [(1u64, 7.0), (3, 6.5)] {
            for pick in [true, false] {
                let v = scan_world(seed, km * 1000.0, |id| (id % 2 == 0) == pick);
                assert!(
                    v.is_empty(),
                    "seed {seed}: {} rule breaks, first {:?}",
                    v.len(),
                    v.first()
                );
            }
        }
    }

    #[test]
    fn road_chunks_are_whole_or_not_built() {
        let mut e = Endless::new(3);
        e.ensure(1000.0);
        let last = (1000.0 / STEP) as u64 / CHUNK as u64;
        assert_eq!(chunk_points(&e, last - 1).map(|p| p.len()), Some(CHUNK + 1));
        e.trim(0.0);
        // The chunk the generator is part way through is refused, not built short.
        let partial = (e.road().back().unwrap().s / STEP) as u64 / CHUNK as u64;
        assert!(chunk_points(&e, partial).is_none());
    }

    #[test]
    fn land_never_covers_the_road_at_any_detail() {
        // Seed 2024 passes every biome in its first 56 km (canyon last, at about 54 km).
        let mut e = Endless::new(2024);
        e.ensure(56_000.0);
        e.ensure_x(e.road().back().unwrap().pos[0] + 400.0);
        for cell in [4.0, 8.0, 16.0] {
            for s in (200..55_000).step_by(300) {
                let p = e.at(s as f64).unwrap();
                let (ix, iy) = (
                    (p.pos[0] / TILE).floor() as i32,
                    (p.pos[1] / TILE).floor() as i32,
                );
                let m = land_tile(&e, ix, iy, cell);
                // Every land triangle whose middle is on the asphalt is below the road there.
                for t in m.indices.chunks(3) {
                    let c = t.iter().fold(Vec3::ZERO, |a, &i| {
                        a + Vec3::from(m.vertices[i as usize].pos)
                    }) / 3.0;
                    if let Some((d, z)) = e.road_near(c.x as f64, c.y as f64, ROAD_WIDTH / 2.0) {
                        let _ = d;
                        assert!(
                            (c.z as f64) < z + 0.01,
                            "cell {cell}: land {:.2} m above the road at s {s}",
                            c.z as f64 - z
                        );
                    }
                }
            }
        }
    }
}
