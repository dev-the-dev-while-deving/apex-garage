//! Turns a track file into a static mesh (grass, asphalt, kerbs, start line, distant valley horizon,
//! and motorsport architecture/props) and scenery items (multi-tier trees, broadleaf groves, bushes,
//! and emissive start lights).

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_4, PI, TAU};

use apex_spec::{CentrePoint, Terrain, Track};
use glam::{Mat4, Quat, Vec3};

use crate::mesh::MeshData;
use crate::scene::{DrawItem, MeshId};

/// Corners tighter than this radius get kerbs (matches the physics).
pub const KERB_RADIUS: f64 = apex_spec::KERB_RADIUS;

// Sun-drenched Art of Rally meadow palette.
const GRASS_A: [f32; 3] = [0.33, 0.56, 0.24];
const GRASS_B: [f32; 3] = [0.28, 0.51, 0.22];
const GRASS_WARM: [f32; 3] = [0.43, 0.58, 0.25];
const GRASS_DEEP: [f32; 3] = [0.22, 0.44, 0.21];

// Asphalt and rubbered racing groove tones.
const ASPHALT_CROWN: [f32; 3] = [0.335, 0.345, 0.375];
const ASPHALT_EDGE: [f32; 3] = [0.365, 0.372, 0.395];
const ASPHALT_RUBBER: [f32; 3] = [0.175, 0.182, 0.205];

// Lines, kerbs, gravel, barriers.
const LINE: [f32; 3] = [0.94, 0.93, 0.89];
const KERB_RED: [f32; 3] = [0.85, 0.17, 0.14];
const KERB_WHITE: [f32; 3] = [0.95, 0.93, 0.88];
const KERB_RED_OUT: [f32; 3] = [0.64, 0.12, 0.10];
const KERB_WHITE_OUT: [f32; 3] = [0.75, 0.74, 0.70];
const GRAVEL_A: [f32; 3] = [0.84, 0.74, 0.54];
const GRAVEL_B: [f32; 3] = [0.75, 0.65, 0.46];
const WALL: [f32; 3] = [0.68, 0.69, 0.72];
const WALL_RAIL: [f32; 3] = [0.80, 0.81, 0.84];
const WALL_TOP: [f32; 3] = [0.90, 0.90, 0.88];
const WALL_BLUE: [f32; 3] = [0.20, 0.39, 0.72];
const TYRE_RED: [f32; 3] = [0.82, 0.16, 0.14];
const TYRE_WHITE: [f32; 3] = [0.93, 0.92, 0.89];
const TYRE_BASE: [f32; 3] = [0.14, 0.14, 0.16];
const CONCRETE: [f32; 3] = [0.56, 0.56, 0.54];

// Motorsport architecture & prop palette.
const STRUCT_WHITE: [f32; 3] = [0.92, 0.91, 0.88];
const STRUCT_GREY: [f32; 3] = [0.56, 0.58, 0.62];
const STRUCT_DARK: [f32; 3] = [0.16, 0.17, 0.20];
const GLASS_DARK: [f32; 3] = [0.14, 0.21, 0.30];
const PADDOCK_CONCRETE: [f32; 3] = [0.43, 0.44, 0.47];
const ACCENT_RED: [f32; 3] = [0.86, 0.18, 0.15];
const ACCENT_BLUE: [f32; 3] = [0.18, 0.42, 0.76];
const ACCENT_YELLOW: [f32; 3] = [0.95, 0.74, 0.14];
const ACCENT_ORANGE: [f32; 3] = [0.93, 0.40, 0.12];
const ACCENT_TEAL: [f32; 3] = [0.15, 0.62, 0.64];

/// Barrier height, m (tyre walls and Armco are about a metre).
const WALL_HEIGHT: f32 = 1.0;

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn scale3(c: [f32; 3], k: f32) -> [f32; 3] {
    [
        (c[0] * k).clamp(0.0, 1.0),
        (c[1] * k).clamp(0.0, 1.0),
        (c[2] * k).clamp(0.0, 1.0),
    ]
}

fn hash_u64(seed: u64, a: u64) -> u64 {
    let mut h = seed ^ a.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^ (h >> 33)
}

fn hash_unit(seed: u64, a: u64) -> f32 {
    (hash_u64(seed, a) >> 40) as f32 / (1u64 << 24) as f32
}

/// Smooth organic multi-tone meadow colour at world position `(x, y)` with gentle mown-stripe rhythm.
fn grass_color(x: f64, y: f64, seed: u64) -> [f32; 3] {
    let phase = (seed & 0xFFFF) as f64 * 0.013;
    let w1 = ((x * 0.017 + phase).sin() * (y * 0.015 - phase * 0.7).cos()) as f32;
    let w2 = (((x * 0.031 - y * 0.024) + phase * 1.3).sin()) as f32;
    let stripe = ((x / 8.0).floor() as i64).rem_euclid(2) == 0;
    let base = if stripe { GRASS_A } else { GRASS_B };
    let patch = 0.5 * (w1 * 0.65 + w2 * 0.35);
    if patch > 0.0 {
        mix3(base, GRASS_WARM, (patch * 0.75).min(0.65))
    } else {
        mix3(base, GRASS_DEEP, (-patch * 0.75).min(0.65))
    }
}

/// Spatial hash grid over centreline samples for fast O(1) distance/clearance queries.
struct TrackGrid<'a> {
    pts: &'a [CentrePoint],
    cell: f64,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl<'a> TrackGrid<'a> {
    fn new(pts: &'a [CentrePoint], cell: f64) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, p) in pts.iter().enumerate() {
            let k = (
                (p.pos[0] / cell).floor() as i32,
                (p.pos[1] / cell).floor() as i32,
            );
            cells.entry(k).or_default().push(i);
        }
        Self { pts, cell, cells }
    }

    /// True if any centreline point lies strictly closer than `dist` to `(x, y)`.
    fn near(&self, x: f64, y: f64, dist: f64) -> bool {
        let r = (dist / self.cell).ceil() as i32;
        let cx = (x / self.cell).floor() as i32;
        let cy = (y / self.cell).floor() as i32;
        let d2 = dist * dist;
        for gy in (cy - r)..=(cy + r) {
            for gx in (cx - r)..=(cx + r) {
                if let Some(indices) = self.cells.get(&(gx, gy)) {
                    for &i in indices {
                        let p = self.pts[i].pos;
                        let dx = p[0] - x;
                        let dy = p[1] - y;
                        if dx * dx + dy * dy < d2 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// True if any centreline point outside `[exclude_start..]` (within `exclude_span` indices of 0)
    /// lies closer than `dist` to `(x, y)`.
    fn near_excluding_start(&self, x: f64, y: f64, dist: f64, exclude_span: usize) -> bool {
        let n = self.pts.len();
        let r = (dist / self.cell).ceil() as i32;
        let cx = (x / self.cell).floor() as i32;
        let cy = (y / self.cell).floor() as i32;
        let d2 = dist * dist;
        for gy in (cy - r)..=(cy + r) {
            for gx in (cx - r)..=(cx + r) {
                if let Some(indices) = self.cells.get(&(gx, gy)) {
                    for &i in indices {
                        let wrap = i.min(n - i);
                        if wrap <= exclude_span {
                            continue;
                        }
                        let p = self.pts[i].pos;
                        let dx = p[0] - x;
                        let dy = p[1] - y;
                        if dx * dx + dy * dy < d2 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// Shared footprint descriptor for the start/finish grandstand and pit complex so scenery trees never
/// spawn inside buildings and barriers/gravel traps never clip into them.
struct StartComplex {
    origin: Vec3,
    fwd: Vec3,
    left: Vec3,
    yaw: f32,
    gs_s_center: f32,
    gs_offset_left: f32,
    gs_clear: bool,
    pit_s_center: f32,
    pit_offset_right: f32,
    pit_clear: bool,
}

impl StartComplex {
    fn compute(
        track: &Track,
        pts: &[CentrePoint],
        terrain: &Terrain,
        grid: &TrackGrid<'_>,
    ) -> Self {
        let p = pts[0];
        let fwd = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0).normalize_or(Vec3::X);
        let left = Vec3::new(-fwd.y, fwd.x, 0.0);
        let yaw = fwd.y.atan2(fwd.x);
        let origin = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32);
        let hw = (track.width_m * 0.5) as f32;
        let verges = terrain.verges();

        // Check a candidate building footprint (spanning `[s_center - half_len, s_center + half_len]`
        // longitudinally and `[lat_base, lat_base + depth]` laterally on `side = +1` left / `-1` right)
        // against both non-start track segments and all barriers/gravel verges.
        let min_clear = track.width_m * 0.5 + track.kerb_width_m + 5.0;
        let choose_placement =
            |side: f32, half_len: f32, depth: f32, default_behind: f32| -> (f32, f32, bool) {
                let side_idx = if side > 0.0 { 0 } else { 1 };
                let default_lat = hw + track.runoff_m.map_or(default_behind, |r| r as f32 + 2.8);
                // Try positions astride and slightly ahead of the start gantry first so buildings frame the
                // chase camera cleanly and avoid final-corner gravel traps right behind s = 0.
                let candidates = [4.0f32, 16.0, 28.0, -10.0, -20.0];
                let mut best: Option<(f32, f32, f32)> = None; // (score, s_center, lat)

                for &s_center in &candidates {
                    let s0 = s_center - half_len - 5.0;
                    let s1 = s_center + half_len + 5.0;

                    // Measure the actual furthest barrier/wall projection along this building's span.
                    let mut max_lat = default_lat;
                    let mut has_gravel = false;
                    for v in &verges {
                        let dp =
                            Vec3::new(v.pos[0] as f32 - origin.x, v.pos[1] as f32 - origin.y, 0.0);
                        let along = dp.dot(fwd);
                        let c_lat = dp.dot(left).abs();
                        if along < s0 || along > s1 || c_lat > 55.0 {
                            continue;
                        }
                        let wx = v.pos[0] + v.left[0] * side as f64 * (v.wall[side_idx] + 0.8);
                        let wy = v.pos[1] + v.left[1] * side as f64 * (v.wall[side_idx] + 0.8);
                        let w_lat = Vec3::new(wx as f32 - origin.x, wy as f32 - origin.y, 0.0)
                            .dot(left * side);
                        if w_lat > max_lat {
                            max_lat = w_lat;
                        }
                        if v.gravel[side_idx] {
                            has_gravel = true;
                        }
                    }
                    let lat_base = max_lat + 2.4;

                    // Verify the full building footprint doesn't encroach on any other stretch of track
                    // or sit inside any barrier/run-off enclosure.
                    let mut clear = true;
                    'check: for &s_frac in &[-1.0f32, -0.5, 0.0, 0.5, 1.0] {
                        let s_off = s_center + s_frac * (half_len + 2.0);
                        for &d_off in &[0.0f32, depth * 0.5, depth] {
                            let q = origin + fwd * s_off + left * (side * (lat_base + d_off));
                            if grid.near_excluding_start(q.x as f64, q.y as f64, min_clear, 40) {
                                clear = false;
                                break 'check;
                            }
                            if terrain
                                .wall_margin(q.x as f64, q.y as f64, origin.z as f64 + 0.5)
                                .is_some_and(|(over, _)| over < 0.8)
                            {
                                clear = false;
                                break 'check;
                            }
                        }
                    }
                    if !clear {
                        continue;
                    }
                    // Strongly prefer positions without an adjacent gravel flare and close to the start line.
                    let score = (if has_gravel { 100.0 } else { 0.0 })
                        + (lat_base - default_lat).max(0.0) * 3.0
                        + (s_center - 4.0).abs() * 0.4;
                    if best.is_none_or(|(b_score, _, _)| score < b_score) {
                        best = Some((score, s_center, lat_base));
                    }
                }
                if let Some((_, s_c, lat)) = best {
                    (s_c, lat, true)
                } else {
                    (-16.0, default_lat, false)
                }
            };

        let (gs_s_center, gs_offset_left, gs_clear) = choose_placement(1.0, 23.0, 12.5, 11.0);
        let (pit_s_center, pit_offset_right, pit_clear) = choose_placement(-1.0, 26.0, 17.5, 10.0);

        Self {
            origin,
            fwd,
            left,
            yaw,
            gs_s_center,
            gs_offset_left,
            gs_clear,
            pit_s_center,
            pit_offset_right,
            pit_clear,
        }
    }

    /// True if `(x, y)` lies inside the grandstand or pit complex footprint.
    fn contains(&self, x: f64, y: f64) -> bool {
        let d = Vec3::new(x as f32 - self.origin.x, y as f32 - self.origin.y, 0.0);
        let along = d.dot(self.fwd);
        let lat = d.dot(self.left);
        if self.gs_clear
            && (along - self.gs_s_center).abs() <= 28.0
            && lat >= self.gs_offset_left - 3.0
            && lat <= self.gs_offset_left + 17.0
        {
            return true;
        }
        if self.pit_clear
            && (along - self.pit_s_center).abs() <= 31.0
            && -lat >= self.pit_offset_right - 3.0
            && -lat <= self.pit_offset_right + 21.0
        {
            return true;
        }
        false
    }
}

/// Precompute the rubbered racing-line lateral position `u ∈ [-0.7, 0.7]` and rubber darkness `k ∈ [0, 1]`
/// along the closed centreline so corners and braking zones show an authentic darkened racing groove.
fn compute_racing_groove(pts: &[CentrePoint]) -> (Vec<f32>, Vec<f32>) {
    let n = pts.len();
    let mut raw_u = vec![0.0f32; n];
    let mut raw_k = vec![0.0f32; n];
    for i in 0..n {
        let avg_k = |from: isize, to: isize| -> f64 {
            let mut sum = 0.0;
            let count = (to - from + 1) as f64;
            for d in from..=to {
                let idx = (i as isize + d).rem_euclid(n as isize) as usize;
                sum += pts[idx].curvature;
            }
            sum / count
        };
        let k_now = avg_k(-4, 4);
        let k_ahead = avg_k(8, 28);
        let k_behind = avg_k(-26, -8);

        // Inside apex for current turn (+left for positive curvature); swing to the outside for braking
        // entry and throttle exit.
        let apex = (k_now * 95.0).clamp(-1.0, 1.0) as f32;
        let entry = -(k_ahead * 75.0).clamp(-1.0, 1.0) as f32;
        let exit = -(k_behind * 65.0).clamp(-1.0, 1.0) as f32;
        let u = if apex.abs() > 0.28 {
            apex * 0.64
        } else {
            (apex * 0.55 + entry * 0.42 + exit * 0.30).clamp(-0.62, 0.62)
        };
        raw_u[i] = u;

        // Heavy rubber deposition in corners AND in braking zones approaching a corner!
        let corner_load = (k_now.abs() * 145.0).clamp(0.0, 1.0) as f32;
        let brake_load =
            ((k_ahead.abs() - k_now.abs() * 0.4).max(0.0) * 120.0).clamp(0.0, 1.0) as f32;
        let exit_load = (k_behind.abs() * 80.0).clamp(0.0, 0.65) as f32;
        raw_k[i] = (0.34 + 0.66 * corner_load.max(brake_load * 0.92).max(exit_load)).min(1.0);
    }

    // Two-pass box blur around the closed loop so the groove flows organically without kinks.
    let smooth = |src: &[f32], rad: usize| -> Vec<f32> {
        let mut out = vec![0.0f32; n];
        let denom = (2 * rad + 1) as f32;
        for (i, slot) in out.iter_mut().enumerate() {
            let mut acc = 0.0;
            for d in -(rad as isize)..=(rad as isize) {
                let idx = (i as isize + d).rem_euclid(n as isize) as usize;
                acc += src[idx];
            }
            *slot = acc / denom;
        }
        out
    };
    let u1 = smooth(&raw_u, 6);
    let u2 = smooth(&u1, 5);
    let k1 = smooth(&raw_k, 5);
    let k2 = smooth(&k1, 4);
    (u2, k2)
}

/// Asphalt colour at centreline index `i` and normalized lateral position `u ∈ [-1, 1]`.
fn asphalt_color(i: usize, u: f32, groove_u: f32, groove_k: f32) -> [f32; 3] {
    let edge_t = (u.abs() - 0.55).max(0.0) / 0.45;
    let base = mix3(ASPHALT_CROWN, ASPHALT_EDGE, edge_t * edge_t);
    // Gaussian rubber ribbon centred on `groove_u` (slightly wider in heavy braking zones).
    let d = u - groove_u;
    let half_w = 0.29 + 0.06 * groove_k;
    let g = (-(d * d) / (half_w * half_w)).exp();
    // Subtle twin-tyre imprint inside the racing groove for extra realism at high resolution.
    let tyre_a = (-((d - 0.12) * (d - 0.12)) / 0.016).exp();
    let tyre_b = (-((d + 0.12) * (d + 0.12)) / 0.016).exp();
    let rubber = (g * 0.72 + (tyre_a + tyre_b) * 0.28).min(1.0) * groove_k;
    // Gentle longitudinal surface tonal variation.
    let wave = 1.0 + 0.016 * ((i as f32 * 0.19).sin() * 0.6 + (i as f32 * 0.47).cos() * 0.4);
    scale3(mix3(base, ASPHALT_RUBBER, rubber * 0.92), wave)
}

/// The ground, track surface, 3D kerbs, horizon silhouettes, and motorsport complex as one static mesh.
pub fn track_mesh(track: &Track) -> MeshData {
    let mut m = MeshData::default();
    let pts = track.centreline(2.0);
    let n = pts.len();
    if n < 3 {
        return m;
    }
    let seed = track.scenery.seed;
    let grid = TrackGrid::new(&pts, 20.0);

    // Grass: lush multi-tone meadow around the whole circuit. On a hilly track the land near it is a height
    // grid following the exact terrain the physics drives on, and multi-tone flat patches cover the rest.
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in &pts {
        x0 = x0.min(p.pos[0]);
        x1 = x1.max(p.pos[0]);
        y0 = y0.min(p.pos[1]);
        y1 = y1.max(p.pos[1]);
    }
    let margin = 1200.0;
    let (bx0, bx1, by0, by1) = (x0, x1, y0, y1);
    let terrain = Terrain::new(track);
    if terrain.is_hilly() {
        let (mut hx0, mut hx1, mut hy0, mut hy1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in pts.iter().filter(|p| p.z.abs() > 0.01) {
            hx0 = hx0.min(p.pos[0]);
            hx1 = hx1.max(p.pos[0]);
            hy0 = hy0.min(p.pos[1]);
            hy1 = hy1.max(p.pos[1]);
        }
        let reach = track.width_m / 2.0 + track.kerb_width_m + apex_spec::SPREAD + 8.0;
        let cell = 4.0;
        let snap = |v: f64, up: bool| {
            if up {
                (v / 8.0).ceil() * 8.0
            } else {
                (v / 8.0).floor() * 8.0
            }
        };
        let (hx0, hx1, hy0, hy1) = (
            snap(hx0 - reach, false),
            snap(hx1 + reach, true),
            snap(hy0 - reach, false),
            snap(hy1 + reach, true),
        );
        let (nx, ny) = (((hx1 - hx0) / cell) as usize, ((hy1 - hy0) / cell) as usize);
        let edge = track.width_m / 2.0 + track.kerb_width_m;
        let z: Vec<f32> = (0..=ny)
            .flat_map(|j| (0..=nx).map(move |i| (i, j)))
            .map(|(i, j)| {
                let (x, y) = (hx0 + i as f64 * cell, hy0 + j as f64 * cell);
                let sink = terrain
                    .offset(x, y)
                    .map_or(0.0, |d| 0.15 * (1.0 - ((d - edge) / 3.0).clamp(0.0, 1.0)));
                (terrain.height(x, y) - sink) as f32
            })
            .collect();
        for j in 0..ny {
            for i in 0..nx {
                let v = |a: usize, b: usize| {
                    let (x, y) = (hx0 + a as f64 * cell, hy0 + b as f64 * cell);
                    let zv = z[b * (nx + 1) + a];
                    // Slight warm slope highlight on raised hillsides.
                    let c = grass_color(x, y, seed);
                    let c = mix3(c, GRASS_WARM, (zv / 32.0).clamp(0.0, 0.35));
                    (Vec3::new(x as f32, y as f32, zv), c)
                };
                let (p00, c00) = v(i, j);
                let (p10, c10) = v(i + 1, j);
                let (p11, c11) = v(i + 1, j + 1);
                let (p01, c01) = v(i, j + 1);
                m.quad_colored([p00, p10, p11, p01], [c00, c10, c11, c01]);
            }
        }
        let (ox0, ox1, oy0, oy1) = (bx0 - margin, bx1 + margin, by0 - margin, by1 + margin);
        ground_patches(&mut m, ox0, ox1, oy0, hy0, 64.0, seed);
        ground_patches(&mut m, ox0, ox1, hy1, oy1, 64.0, seed);
        ground_patches(&mut m, ox0, hx0, hy0, hy1, 64.0, seed);
        ground_patches(&mut m, hx1, ox1, hy0, hy1, 64.0, seed);
    } else {
        // Inner near-track meadow at 32 m cells for smooth multi-tone variation, outer apron at 128 m cells.
        let near = 220.0;
        let snap128 = |v: f64, up: bool| {
            if up {
                (v / 128.0).ceil() * 128.0
            } else {
                (v / 128.0).floor() * 128.0
            }
        };
        let (nx0, nx1, ny0, ny1) = (
            snap128(bx0 - near, false),
            snap128(bx1 + near, true),
            snap128(by0 - near, false),
            snap128(by1 + near, true),
        );
        let (ox0, ox1, oy0, oy1) = (bx0 - margin, bx1 + margin, by0 - margin, by1 + margin);
        ground_patches(&mut m, nx0, nx1, ny0, ny1, 32.0, seed);
        ground_patches(&mut m, ox0, ox1, oy0, ny0, 128.0, seed);
        ground_patches(&mut m, ox0, ox1, ny1, oy1, 128.0, seed);
        ground_patches(&mut m, ox0, nx0, ny0, ny1, 128.0, seed);
        ground_patches(&mut m, nx1, ox1, ny0, ny1, 128.0, seed);
    }

    // Track surface: multi-strip asphalt with rubbered racing groove, white edge lines, and 3D beveled kerbs.
    let hw = (track.width_m / 2.0) as f32;
    let kw = track.kerb_width_m as f32;
    let (groove_u, groove_k) = compute_racing_groove(&pts);
    let at = |i: usize| {
        let p = pts[i % n];
        let pos = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32);
        let left = Vec3::new(-p.dir[1] as f32, p.dir[0] as f32, 0.0);
        (pos, left, p.curvature.abs() > 1.0 / KERB_RADIUS)
    };
    const STATIONS: [f32; 7] = [-1.0, -0.72, -0.42, 0.0, 0.42, 0.72, 1.0];
    let up = Vec3::Z * 0.02;
    let edge_z = Vec3::Z * 0.026;

    for i in 0..n {
        let j = (i + 1) % n;
        let (p, l, kerb_a) = at(i);
        let (q, lq, kerb_b) = at(j);

        // Asphalt split into 6 smooth vertex-coloured strips carrying the rubbered racing groove.
        for w in STATIONS.windows(2) {
            let (u0, u1) = (w[0], w[1]);
            let c_p0 = asphalt_color(i, u0, groove_u[i], groove_k[i]);
            let c_q0 = asphalt_color(j, u0, groove_u[j], groove_k[j]);
            let c_q1 = asphalt_color(j, u1, groove_u[j], groove_k[j]);
            let c_p1 = asphalt_color(i, u1, groove_u[i], groove_k[i]);
            m.quad_colored(
                [
                    p + l * (u0 * hw) + up,
                    q + lq * (u0 * hw) + up,
                    q + lq * (u1 * hw) + up,
                    p + l * (u1 * hw) + up,
                ],
                [c_p0, c_q0, c_q1, c_p1],
            );
        }

        // Crisp white edge lines, 0.24 m wide just inside the asphalt edge.
        for s in [-1.0f32, 1.0] {
            let (a0, a1) = (p + l * (s * (hw - 0.44)), p + l * (s * (hw - 0.20)));
            let (b0, b1) = (q + lq * (s * (hw - 0.44)), q + lq * (s * (hw - 0.20)));
            if s > 0.0 {
                m.quad([a0 + edge_z, b0 + edge_z, b1 + edge_z, a1 + edge_z], LINE);
            } else {
                m.quad([a1 + edge_z, b1 + edge_z, b0 + edge_z, a0 + edge_z], LINE);
            }
        }

        // 3D beveled kerbs on corners, alternating rich red and warm cream every 2 m.
        if kerb_a || kerb_b {
            let red = i % 2 == 0;
            let top_col = if red { KERB_RED } else { KERB_WHITE };
            let ramp_col = scale3(top_col, 0.94);
            let drop_col = if red { KERB_RED_OUT } else { KERB_WHITE_OUT };

            // Taper height cleanly to asphalt level at kerb entry/exit ends so no hollow gaps appear.
            let prev_kerb = at((i + n - 1) % n).2;
            let next_kerb = at((j + 1) % n).2;
            let h_a: f32 = if !kerb_a && !prev_kerb { 0.0 } else { 1.0 };
            let h_b: f32 = if !kerb_b && !next_kerb { 0.0 } else { 1.0 };

            let profile: [(f32, f32); 4] = [
                (hw - 0.04, 0.022),
                (hw + kw * 0.26, 0.095),
                (hw + kw * 0.82, 0.105),
                (hw + kw + 0.10, -0.06),
            ];
            let face_cols = [ramp_col, top_col, drop_col];

            for s in [-1.0f32, 1.0] {
                for (f, w) in profile.windows(2).enumerate() {
                    let (d0, z0) = w[0];
                    let (d1, z1) = w[1];
                    let za0 = 0.02 + (z0 - 0.02) * h_a;
                    let za1 = 0.02 + (z1 - 0.02) * h_a;
                    let zb0 = 0.02 + (z0 - 0.02) * h_b;
                    let zb1 = 0.02 + (z1 - 0.02) * h_b;
                    let a0 = p + l * (s * d0) + Vec3::Z * za0;
                    let a1 = p + l * (s * d1) + Vec3::Z * za1;
                    let b0 = q + lq * (s * d0) + Vec3::Z * zb0;
                    let b1 = q + lq * (s * d1) + Vec3::Z * zb1;
                    if s > 0.0 {
                        m.quad([a0, b0, b1, a1], face_cols[f]);
                    } else {
                        m.quad([a1, b1, b0, a0], face_cols[f]);
                    }
                }
            }
        }
    }

    // Chequered start/finish line and staggered starting grid boxes on the asphalt.
    start_line_and_grid(&mut m, &pts, hw);

    // Barriers, 3D tyre walls, gravel traps, bridge decks, sponsor hoardings, and marshal posts.
    barriers(&mut m, track, &terrain, &grid, seed);

    // 150 / 100 / 50 m braking distance marker boards and open-track corner hoardings.
    braking_boards(&mut m, track, &pts, &terrain, &grid, seed);

    // Rich start/finish complex: dramatic gantry, multi-tier covered grandstand, and pit garages.
    let complex = StartComplex::compute(track, &pts, &terrain, &grid);
    start_finish_complex(&mut m, track, &pts, &terrain, &complex, seed);

    // Layered low-poly distant valley & mountain horizon silhouettes (360° around the circuit).
    horizon_ring(&mut m, &pts, &grid, seed);

    m
}

/// Chequered start/finish line + crisp staggered starting grid slots behind it.
fn start_line_and_grid(m: &mut MeshData, pts: &[CentrePoint], hw: f32) {
    let n = pts.len();
    let p0 = pts[0];
    let pos0 = Vec3::new(p0.pos[0] as f32, p0.pos[1] as f32, p0.z as f32);
    let left0 = Vec3::new(-p0.dir[1] as f32, p0.dir[0] as f32, 0.0);
    let fwd0 = Vec3::new(p0.dir[0] as f32, p0.dir[1] as f32, p0.grade as f32).normalize();
    let z_line = Vec3::Z * 0.032;

    // Two-row chequered strip with thin white timing borders front & back.
    let cells = 12;
    let cell_w = 2.0 * hw / cells as f32;
    for c in 0..cells {
        for r in 0..2 {
            let a = -hw + c as f32 * cell_w;
            let b = a + cell_w;
            let (f0, f1) = (r as f32 * 0.85 - 0.85, r as f32 * 0.85);
            let col = if (c + r) % 2 == 0 {
                LINE
            } else {
                [0.08, 0.08, 0.09]
            };
            m.quad(
                [
                    pos0 + left0 * a + fwd0 * f0 + z_line,
                    pos0 + left0 * a + fwd0 * f1 + z_line,
                    pos0 + left0 * b + fwd0 * f1 + z_line,
                    pos0 + left0 * b + fwd0 * f0 + z_line,
                ],
                col,
            );
        }
    }
    for &f_edge in &[-1.08f32, 0.88] {
        m.quad(
            [
                pos0 - left0 * (hw - 0.25) + fwd0 * f_edge + z_line,
                pos0 - left0 * (hw - 0.25) + fwd0 * (f_edge + 0.18) + z_line,
                pos0 + left0 * (hw - 0.25) + fwd0 * (f_edge + 0.18) + z_line,
                pos0 + left0 * (hw - 0.25) + fwd0 * f_edge + z_line,
            ],
            LINE,
        );
    }

    // 8 staggered F1/GT starting grid slots walking backwards along the centreline (2 m per sample).
    let z_grid = Vec3::Z * 0.029;
    let lane = (hw * 0.44).clamp(1.6, 3.2);
    let box_hw = 1.25f32.min(hw * 0.34);
    let bar = 0.22f32;
    let side_len = 1.45f32;
    for slot in 0..8usize {
        let back_samples = 5 + slot * 2; // 10 m, 14 m, 18 m, ..., 38 m behind start line.
        if back_samples >= n / 2 {
            break;
        }
        let idx = (n - back_samples) % n;
        let ps = pts[idx];
        // Stop placing slots if the circuit curves tightly right behind the start.
        if ps.curvature.abs() > 1.0 / 55.0 {
            break;
        }
        let center = Vec3::new(ps.pos[0] as f32, ps.pos[1] as f32, ps.z as f32);
        let l = Vec3::new(-ps.dir[1] as f32, ps.dir[0] as f32, 0.0);
        let f = Vec3::new(ps.dir[0] as f32, ps.dir[1] as f32, ps.grade as f32).normalize();
        let lat = if slot % 2 == 0 { lane } else { -lane };
        let c = center + l * lat + z_grid;

        // Front transverse stop bar.
        m.quad(
            [
                c - l * box_hw - f * bar,
                c - l * box_hw,
                c + l * box_hw,
                c + l * box_hw - f * bar,
            ],
            LINE,
        );
        // Left & right longitudinal bracket arms.
        for s in [-1.0f32, 1.0] {
            let (in_e, out_e) = if s > 0.0 {
                (box_hw - bar, box_hw)
            } else {
                (-box_hw, -box_hw + bar)
            };
            m.quad(
                [
                    c + l * in_e - f * side_len,
                    c + l * in_e - f * bar,
                    c + l * out_e - f * bar,
                    c + l * out_e - f * side_len,
                ],
                LINE,
            );
        }
    }
}

/// Gravel traps, 3D tyre barriers, Armco walls, bridge decks, corner sponsor boards, and marshal posts.
fn barriers(m: &mut MeshData, track: &Track, terrain: &Terrain, grid: &TrackGrid<'_>, seed: u64) {
    let v = terrain.verges();
    let n = v.len();
    if n < 3 {
        return;
    }
    let edge = track.width_m / 2.0 + track.kerb_width_m;
    let at = |i: usize, side: usize, d: f64| {
        let g = &v[i % n];
        let sign = if side == 0 { 1.0 } else { -1.0 };
        [
            g.pos[0] + g.left[0] * sign * d,
            g.pos[1] + g.left[1] * sign * d,
        ]
    };
    let shown: Vec<[bool; 2]> = (0..n)
        .map(|i| {
            [0, 1].map(|side| {
                let q = at(i, side, v[i].wall[side]);
                terrain
                    .wall_margin(q[0], q[1], v[i].z + 0.5)
                    .is_some_and(|(over, _)| over > -0.8)
            })
        })
        .collect();

    let mut last_marshal_i = [usize::MAX / 2; 2];
    let mut last_hoarding_i = [usize::MAX / 2; 2];
    let min_clear = edge + 2.5;

    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (&v[i], &v[j]);
        for side in 0..2 {
            let sign = if side == 0 { 1.0f32 } else { -1.0f32 };
            // Gravel trap with raked tonal variation.
            if a.gravel[side]
                && b.gravel[side]
                && a.wall[side] > edge + 2.0
                && b.wall[side] > edge + 2.0
            {
                let p = |k: usize, d: f64| {
                    let q = at(k, side, d);
                    Vec3::new(
                        q[0] as f32,
                        q[1] as f32,
                        terrain.height(q[0], q[1]) as f32 + 0.04,
                    )
                };
                let (a0, a1) = (p(i, edge + 0.9), p(i, a.wall[side] - 0.25));
                let (b0, b1) = (p(j, edge + 0.9), p(j, b.wall[side] - 0.25));
                let g_in = if (i / 2) % 2 == 0 { GRAVEL_A } else { GRAVEL_B };
                let g_out = if (i / 2) % 2 == 0 { GRAVEL_B } else { GRAVEL_A };
                if side == 0 {
                    m.quad_colored([a0, b0, b1, a1], [g_in, g_in, g_out, g_out]);
                } else {
                    m.quad_colored([a1, b1, b0, a0], [g_out, g_out, g_in, g_in]);
                }
            }

            if !(shown[i][side] && shown[j][side]) {
                continue;
            }
            let (qa, qb) = (at(i, side, a.wall[side]), at(j, side, b.wall[side]));
            let ground = |q: [f64; 2], g: &apex_spec::Verge| {
                let land = terrain.height_at(q[0], q[1], g.z + 0.5);
                if g.bridge {
                    (
                        g.z,
                        (terrain.height(q[0], q[1]).max(g.z + WALL_HEIGHT as f64)) as f32,
                    )
                } else {
                    (land, (land + WALL_HEIGHT as f64) as f32)
                }
            };
            let ((za0, za1), (zb0, zb1)) = (ground(qa, a), ground(qb, b));
            let (za1, zb1) = (
                za1.max(za0 as f32 + WALL_HEIGHT),
                zb1.max(zb0 as f32 + WALL_HEIGHT),
            );
            let pa = Vec3::new(qa[0] as f32, qa[1] as f32, za0 as f32);
            let pb = Vec3::new(qb[0] as f32, qb[1] as f32, zb0 as f32);
            let ta = Vec3::new(pa.x, pa.y, za1);
            let tb = Vec3::new(pb.x, pb.y, zb1);
            let out_a = Vec3::new(a.left[0] as f32, a.left[1] as f32, 0.0) * sign;
            let out_b = Vec3::new(b.left[0] as f32, b.left[1] as f32, 0.0) * sign;

            if a.bridge {
                // Solid concrete bridge parapet.
                m.quad([pa, pb, tb, ta], CONCRETE);
                m.quad([pb, pa, ta, tb], CONCRETE);
                let cap_a = out_a * 0.42;
                let cap_b = out_b * 0.42;
                if side == 0 {
                    m.quad([ta, tb, tb + cap_b, ta + cap_a], WALL_TOP);
                } else {
                    m.quad([ta + cap_a, tb + cap_b, tb, ta], WALL_TOP);
                }
            } else if a.gravel[side] {
                // Chunky 3D red/white tyre-wall blocks with a dark rubber lower band and matching cap!
                let col = if (i / 2) % 2 == 0 {
                    TYRE_RED
                } else {
                    TYRE_WHITE
                };
                let cap_col = scale3(col, 1.06);
                let back_col = scale3(col, 0.82);
                let ma = Vec3::new(pa.x, pa.y, pa.z + 0.26);
                let mb = Vec3::new(pb.x, pb.y, pb.z + 0.26);
                let da = out_a * 0.65;
                let db = out_b * 0.65;

                // Track-facing lower rubber skirt + upper painted band, top cap, and outward back face.
                if side == 0 {
                    m.quad([pa, pb, mb, ma], TYRE_BASE);
                    m.quad([ma, mb, tb, ta], col);
                    m.quad([ta, tb, tb + db, ta + da], cap_col);
                    m.quad([pb + db, pa + da, ta + da, tb + db], back_col);
                } else {
                    m.quad([pb, pa, ma, mb], TYRE_BASE);
                    m.quad([mb, ma, ta, tb], col);
                    m.quad([ta + da, tb + db, tb, ta], cap_col);
                    m.quad([pa + da, pb + db, tb + db, ta + da], back_col);
                }

                // Occasional marshal post cleanly behind the tyre barrier near gravel traps.
                let gap = i.saturating_sub(last_marshal_i[side]);
                let away_from_start = i > 35 && i + 35 < n;
                if away_from_start && gap >= 95 && i % 4 == 0 {
                    let mq = at(i, side, a.wall[side] + 2.8);
                    if !grid.near(mq[0], mq[1], min_clear) {
                        let dir = Vec3::new(
                            (b.pos[0] - a.pos[0]) as f32,
                            (b.pos[1] - a.pos[1]) as f32,
                            0.0,
                        )
                        .normalize_or(Vec3::X);
                        let yaw = dir.y.atan2(dir.x);
                        let z_m = terrain.height(mq[0], mq[1]) as f32;
                        push_marshal_post(
                            m,
                            Vec3::new(mq[0] as f32, mq[1] as f32, z_m),
                            yaw,
                            sign,
                            hash_u64(seed, (i as u64) * 3 + side as u64),
                        );
                        last_marshal_i[side] = i;
                    }
                }
            } else {
                // Armco barrier with subtle metallic top rail and periodic racing-blue panels.
                let col = if (i / 3) % 4 == 0 { WALL_BLUE } else { WALL };
                let rail_a = Vec3::new(pa.x, pa.y, pa.z + 0.52);
                let rail_b = Vec3::new(pb.x, pb.y, pb.z + 0.52);
                m.quad([pa, pb, rail_b, rail_a], scale3(col, 0.85));
                m.quad([pb, pa, rail_a, rail_b], scale3(col, 0.85));
                m.quad([rail_a, rail_b, tb, ta], col);
                m.quad([rail_b, rail_a, ta, tb], col);
                let cap_a = out_a * 0.32;
                let cap_b = out_b * 0.32;
                if side == 0 {
                    m.quad([ta, tb, tb + cap_b, ta + cap_a], WALL_RAIL);
                } else {
                    m.quad([ta + cap_a, tb + cap_b, tb, ta], WALL_RAIL);
                }

                // Trackside colourful sponsor hoardings perched behind Armco walls along straights/sweeps.
                let gap = i.saturating_sub(last_hoarding_i[side]);
                let away_from_start = i > 28 && i + 28 < n;
                if away_from_start && gap >= 42 && i % 5 == 0 {
                    let hq = at(i, side, a.wall[side] + 1.0);
                    if !grid.near(hq[0], hq[1], min_clear) {
                        let dir = Vec3::new(
                            (b.pos[0] - a.pos[0]) as f32,
                            (b.pos[1] - a.pos[1]) as f32,
                            0.0,
                        )
                        .normalize_or(Vec3::X);
                        let yaw = dir.y.atan2(dir.x);
                        let z_h = terrain.height(hq[0], hq[1]) as f32;
                        push_sponsor_board(
                            m,
                            Vec3::new(hq[0] as f32, hq[1] as f32, z_h),
                            yaw,
                            hash_u64(seed ^ 0x51A0, (i as u64) * 5 + side as u64),
                        );
                        last_hoarding_i[side] = i;
                    }
                }
            }
        }

        // Bridge deck girders under the road edges where land drops away below.
        if a.bridge && b.bridge {
            for side in 0..2 {
                let (qa, qb) = (at(i, side, edge + 0.3), at(j, side, edge + 0.3));
                let below = terrain
                    .height(qa[0], qa[1])
                    .min(terrain.height(qb[0], qb[1]));
                if below < a.z - 2.0 {
                    let pa = Vec3::new(qa[0] as f32, qa[1] as f32, a.z as f32);
                    let pb = Vec3::new(qb[0] as f32, qb[1] as f32, b.z as f32);
                    let d = Vec3::Z * 1.2;
                    m.quad([pa - d, pb - d, pb, pa], CONCRETE);
                    m.quad([pb - d, pa - d, pa, pb], CONCRETE);
                }
            }
        }
    }
}

/// Compact marshal post with shelter, orange roof canopy, and bright marshal flag.
fn push_marshal_post(m: &mut MeshData, base: Vec3, yaw: f32, side: f32, h: u64) {
    // Face inward toward the track (`side > 0` sits on left, faces -left).
    let face_yaw = if side > 0.0 {
        yaw - std::f32::consts::FRAC_PI_2
    } else {
        yaw + std::f32::consts::FRAC_PI_2
    };
    let rot = Quat::from_rotation_z(face_yaw);
    let place = |m: &mut MeshData, size: Vec3, local: Vec3, col: [f32; 3]| {
        m.push_box(size, rot, base + rot * local, col);
    };
    // Foundation plinth (sunk 0.6 m so it never floats on slopes).
    place(
        m,
        Vec3::new(2.2, 2.8, 0.9),
        Vec3::new(0.0, 0.0, -0.15),
        CONCRETE,
    );
    // Lower booth wall + back wall + side cheeks.
    place(
        m,
        Vec3::new(1.9, 2.5, 1.0),
        Vec3::new(0.0, 0.0, 0.8),
        STRUCT_WHITE,
    );
    place(
        m,
        Vec3::new(0.22, 2.5, 1.3),
        Vec3::new(-0.84, 0.0, 1.95),
        STRUCT_WHITE,
    );
    for sy in [-1.14f32, 1.14] {
        place(
            m,
            Vec3::new(1.9, 0.20, 1.3),
            Vec3::new(0.0, sy, 1.95),
            STRUCT_GREY,
        );
    }
    // Bright orange cantilevered roof canopy.
    place(
        m,
        Vec3::new(2.5, 2.9, 0.22),
        Vec3::new(0.18, 0.0, 2.7),
        ACCENT_ORANGE,
    );
    // Thin flagpole + vibrant marshal flag (yellow or green).
    place(
        m,
        Vec3::new(0.08, 0.08, 3.6),
        Vec3::new(0.7, 1.45, 2.0),
        STRUCT_DARK,
    );
    let flag_col = if h & 1 == 0 {
        ACCENT_YELLOW
    } else {
        [0.18, 0.82, 0.28]
    };
    place(
        m,
        Vec3::new(0.06, 0.95, 0.62),
        Vec3::new(0.7, 1.95, 3.45),
        flag_col,
    );
}

/// Colourful low-poly motorsport hoarding board aligned with the track edge.
fn push_sponsor_board(m: &mut MeshData, base: Vec3, yaw: f32, h: u64) {
    const SCHEMES: [([f32; 3], [f32; 3]); 5] = [
        (ACCENT_RED, STRUCT_WHITE),
        (ACCENT_BLUE, ACCENT_YELLOW),
        (STRUCT_WHITE, ACCENT_RED),
        (ACCENT_ORANGE, STRUCT_DARK),
        (ACCENT_TEAL, STRUCT_WHITE),
    ];
    let (primary, stripe) = SCHEMES[(h as usize) % SCHEMES.len()];
    let rot = Quat::from_rotation_z(yaw);
    let place = |m: &mut MeshData, size: Vec3, local: Vec3, col: [f32; 3]| {
        m.push_box(size, rot, base + rot * local, col);
    };
    // Support posts sunk into ground.
    for sx in [-2.8f32, 2.8] {
        place(
            m,
            Vec3::new(0.14, 0.14, 1.8),
            Vec3::new(sx, 0.0, 0.45),
            STRUCT_DARK,
        );
    }
    // Main panel + bold horizontal accent stripe.
    place(
        m,
        Vec3::new(7.4, 0.22, 1.15),
        Vec3::new(0.0, 0.0, 0.95),
        primary,
    );
    place(
        m,
        Vec3::new(7.44, 0.26, 0.28),
        Vec3::new(0.0, 0.0, 0.98),
        stripe,
    );
}

/// Detect heavy corners along the centreline and place 150 / 100 / 50 m braking distance boards on the
/// outside verge ahead of each braking zone, plus corner sponsor hoardings on open tracks.
fn braking_boards(
    m: &mut MeshData,
    track: &Track,
    pts: &[CentrePoint],
    terrain: &Terrain,
    grid: &TrackGrid<'_>,
    seed: u64,
) {
    let n = pts.len();
    if n < 100 {
        return;
    }
    let verges = terrain.verges();
    let hw = track.width_m * 0.5;
    let kw = track.kerb_width_m;
    let edge = hw + kw;

    // Smoothed signed curvature over 5 samples (~10 m).
    let smooth_k: Vec<f64> = (0..n)
        .map(|i| {
            let mut s = 0.0;
            for d in -2isize..=2 {
                s += pts[(i as isize + d).rem_euclid(n as isize) as usize].curvature;
            }
            s / 5.0
        })
        .collect();

    const K_HEAVY: f64 = 1.0 / 92.0;
    const K_APPROACH: f64 = 1.0 / 110.0;
    let mut placed_entries: Vec<usize> = Vec::new();

    for i in 0..n {
        let prev = (i + n - 1) % n;
        if !(smooth_k[i].abs() >= K_HEAVY && smooth_k[prev].abs() < K_HEAVY) {
            continue;
        }
        // Require a reasonably straight approach over the preceding ~56 m.
        let straight_approach = (6..=28).all(|d| smooth_k[(i + n - d) % n].abs() < K_APPROACH);
        if !straight_approach {
            continue;
        }
        // Keep braking zones spaced apart so chicanes don't double-up boards.
        let too_close = placed_entries.iter().any(|&p| {
            let diff = i.abs_diff(p);
            diff.min(n - diff) < 75
        });
        if too_close {
            continue;
        }
        // Determine dominant turn sign over the upcoming 24 m of corner.
        let mut turn_sum = 0.0;
        for d in 0..12 {
            turn_sum += smooth_k[(i + d) % n];
        }
        // Outside of the corner: right (-1) for left turn (+), left (+1) for right turn (-).
        let side: f64 = if turn_sum >= 0.0 { -1.0 } else { 1.0 };
        let side_idx = if side > 0.0 { 0 } else { 1 };
        placed_entries.push(i);

        // Place 3 boards: 150 m (3 stripes), 100 m (2 stripes), 50 m (1 stripe).
        for &(dist_m, stripes) in &[(150usize, 3usize), (100, 2), (50, 1)] {
            let back = dist_m / 2;
            if back >= n / 2 {
                continue;
            }
            let idx = (i + n - back) % n;
            // Skip if the approach is already curving tightly at this distance (short straights still get 50/100m).
            if smooth_k[idx].abs() >= K_HEAVY {
                continue;
            }
            // Skip if right on top of the start gantry or on a bridge.
            if idx < 4 || idx + 4 > n {
                continue;
            }
            if let Some(v) = verges.get(idx) {
                if v.bridge {
                    continue;
                }
            }
            let p = pts[idx];
            let left = [-p.dir[1], p.dir[0]];
            let lat = if let Some(v) = verges.get(idx) {
                (v.wall[side_idx] - 0.7).min(edge + 4.2).max(edge + 1.9)
            } else {
                edge + 2.4
            };
            let bx = p.pos[0] + left[0] * side * lat;
            let by = p.pos[1] + left[1] * side * lat;
            // Never clip another stretch of track.
            if grid.near(bx, by, edge + 1.2) {
                continue;
            }
            let bz = terrain.height(bx, by) as f32;
            let yaw = (p.dir[1] as f32).atan2(p.dir[0] as f32);
            push_braking_board(m, Vec3::new(bx as f32, by as f32, bz), yaw, stripes);
        }

        // On open tracks without barriers, place a sleek sponsor board on the outside of the corner apex.
        if verges.is_empty() {
            let apex_i = (i + 12) % n;
            if apex_i > 24 && apex_i + 24 < n {
                let p = pts[apex_i];
                let left = [-p.dir[1], p.dir[0]];
                let lat = edge + 5.2;
                let hx = p.pos[0] + left[0] * side * lat;
                let hy = p.pos[1] + left[1] * side * lat;
                if !grid.near(hx, hy, edge + 3.0) {
                    let hz = terrain.height(hx, hy) as f32;
                    let yaw = (p.dir[1] as f32).atan2(p.dir[0] as f32);
                    push_sponsor_board(
                        m,
                        Vec3::new(hx as f32, hy as f32, hz),
                        yaw,
                        hash_u64(seed ^ 0x4F9E, apex_i as u64),
                    );
                }
            }
        }
    }
}

/// Crisp FIA-style white/black-striped braking distance marker board facing oncoming cars.
fn push_braking_board(m: &mut MeshData, base: Vec3, yaw: f32, stripes: usize) {
    let rot = Quat::from_rotation_z(yaw);
    let place = |m: &mut MeshData, size: Vec3, local: Vec3, col: [f32; 3]| {
        m.push_box(size, rot, base + rot * local, col);
    };
    // Two slender dark posts sunk into the ground.
    for sy in [-0.45f32, 0.45] {
        place(
            m,
            Vec3::new(0.10, 0.10, 1.9),
            Vec3::new(0.0, sy, 0.55),
            STRUCT_DARK,
        );
    }
    // White board body (thin along road `x`, wide laterally `y`, tall in `z`).
    place(
        m,
        Vec3::new(0.12, 1.45, 1.05),
        Vec3::new(0.0, 0.0, 1.45),
        STRUCT_WHITE,
    );
    // Bright orange top header bar for instant readability against trees/grass.
    place(
        m,
        Vec3::new(0.15, 1.47, 0.14),
        Vec3::new(0.0, 0.0, 1.92),
        ACCENT_ORANGE,
    );
    // Bold black marker bars (3 = 150 m, 2 = 100 m, 1 = 50 m) on BOTH faces so it's readable from all angles.
    let bar_w = 0.22;
    let gap = 0.36;
    let start_y = -0.5 * (stripes as f32 - 1.0) * gap;
    for k in 0..stripes {
        let y = start_y + k as f32 * gap;
        place(
            m,
            Vec3::new(0.16, bar_w, 0.68),
            Vec3::new(0.0, y, 1.38),
            [0.08, 0.08, 0.09],
        );
    }
}

/// Dramatic start/finish gantry, multi-tier covered grandstand with spectators, and pit wall + pit garages.
fn start_finish_complex(
    m: &mut MeshData,
    track: &Track,
    pts: &[CentrePoint],
    terrain: &Terrain,
    complex: &StartComplex,
    seed: u64,
) {
    let p = pts[0];
    let rot = Quat::from_rotation_z(complex.yaw);
    let hw = (track.width_m * 0.5) as f32;
    let kw = track.kerb_width_m as f32;
    let span_half = hw + kw + 1.5;

    // 1. Tall Start/Finish Gantry spanning the track at s = 0.
    let line = complex.origin;
    let place_gantry = |m: &mut MeshData, size: Vec3, local: Vec3, col: [f32; 3]| {
        m.push_box(size, rot, line + rot * local, col);
    };
    for s in [-1.0f32, 1.0] {
        let pillar_pos = line + complex.left * (s * span_half);
        let z_ground = terrain.height(pillar_pos.x as f64, pillar_pos.y as f64) as f32;
        let dz = z_ground - line.z;
        // Concrete base plinth sunk into ground.
        place_gantry(
            m,
            Vec3::new(1.3, 1.3, 1.2),
            Vec3::new(0.0, s * span_half, dz + 0.1),
            CONCRETE,
        );
        // Dark steel twin-post truss tower.
        for dx in [-0.32f32, 0.32] {
            place_gantry(
                m,
                Vec3::new(0.28, 0.45, 7.6 - dz.min(0.0)),
                Vec3::new(dx, s * span_half, 3.8 + dz.min(0.0) * 0.5),
                STRUCT_DARK,
            );
        }
        // Horizontal cross-braces on the tower.
        for z_b in [2.4f32, 4.4] {
            place_gantry(
                m,
                Vec3::new(0.95, 0.36, 0.22),
                Vec3::new(0.0, s * span_half, z_b),
                STRUCT_GREY,
            );
        }
        // Tall antenna / flag finial atop each gantry tower.
        place_gantry(
            m,
            Vec3::new(0.14, 0.14, 1.8),
            Vec3::new(0.0, s * span_half, 8.5),
            ACCENT_RED,
        );
    }
    // Overhead gantry bridge beam + crisp white sponsor fascia + racing red/blue trim bands.
    let span_full = span_half * 2.0 + 1.4;
    place_gantry(
        m,
        Vec3::new(1.15, span_full, 1.35),
        Vec3::new(0.0, 0.0, 6.95),
        STRUCT_WHITE,
    );
    place_gantry(
        m,
        Vec3::new(1.22, span_full + 0.06, 0.26),
        Vec3::new(0.0, 0.0, 7.50),
        ACCENT_RED,
    );
    place_gantry(
        m,
        Vec3::new(1.22, span_full + 0.06, 0.22),
        Vec3::new(0.0, 0.0, 6.38),
        ACCENT_BLUE,
    );
    // Underslung matte-dark F1 starting light housing + 5 red light pods!
    place_gantry(
        m,
        Vec3::new(0.65, 6.8, 0.68),
        Vec3::new(-0.12, 0.0, 5.88),
        [0.09, 0.09, 0.11],
    );
    for k in 0..5 {
        let ly = -2.4 + k as f32 * 1.2;
        place_gantry(
            m,
            Vec3::new(0.72, 0.62, 0.42),
            Vec3::new(-0.14, ly, 5.88),
            [0.24, 0.08, 0.08],
        );
    }

    // 2. Multi-Tier Covered Grandstand on the LEFT side of the main straight.
    if complex.gs_clear {
        let mut gs_base = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, 0.0)
            + complex.left * complex.gs_offset_left
            + complex.fwd * complex.gs_s_center;
        // Sample ground across the grandstand footprint and sit on the lowest corner so nothing floats.
        let mut z_min = f32::MAX;
        for &sx in &[-22.0f32, 0.0, 22.0] {
            for &sy in &[0.0f32, 11.0] {
                let q = gs_base + complex.fwd * sx + complex.left * sy;
                z_min = z_min.min(terrain.height(q.x as f64, q.y as f64) as f32);
            }
        }
        gs_base.z = z_min;
        let place_gs = |m: &mut MeshData, size: Vec3, local: Vec3, col: [f32; 3]| {
            m.push_box(size, rot, gs_base + rot * local, col);
        };

        let len = 46.0f32;
        // Deep concrete plinth foundation + front retaining wall with racing stripes.
        place_gs(
            m,
            Vec3::new(len, 11.4, 2.2),
            Vec3::new(0.0, 5.7, -0.5),
            CONCRETE,
        );
        place_gs(
            m,
            Vec3::new(len + 0.2, 0.48, 1.3),
            Vec3::new(0.0, 0.14, 0.85),
            STRUCT_WHITE,
        );
        place_gs(
            m,
            Vec3::new(len + 0.3, 0.58, 0.30),
            Vec3::new(0.0, 0.14, 1.25),
            ACCENT_BLUE,
        );
        place_gs(
            m,
            Vec3::new(len + 0.3, 0.58, 0.22),
            Vec3::new(0.0, 0.14, 0.88),
            ACCENT_RED,
        );

        // 5 stepped seating tiers + alternating coloured seat rows.
        const CROWD: [[f32; 3]; 7] = [
            ACCENT_RED,
            ACCENT_YELLOW,
            ACCENT_BLUE,
            STRUCT_WHITE,
            ACCENT_ORANGE,
            ACCENT_TEAL,
            [0.20, 0.24, 0.36],
        ];
        for step in 0..5usize {
            let s = step as f32;
            let tier_h = 1.2 + s * 0.95;
            let tier_y = 1.4 + s * 1.9;
            place_gs(
                m,
                Vec3::new(len - 0.6, 1.95, tier_h),
                Vec3::new(0.0, tier_y, tier_h * 0.5),
                if step % 2 == 0 {
                    [0.68, 0.70, 0.74]
                } else {
                    [0.58, 0.61, 0.67]
                },
            );
            // Seat bench rail.
            place_gs(
                m,
                Vec3::new(len - 1.2, 0.55, 0.32),
                Vec3::new(0.0, tier_y + 0.2, tier_h + 0.16),
                if step % 2 == 0 {
                    ACCENT_BLUE
                } else {
                    ACCENT_RED
                },
            );
            // Colourful spectator clusters seated along the tier!
            for seat in 0..14usize {
                let h = hash_u64(seed ^ 0xC00D, (step * 31 + seat) as u64);
                if h.is_multiple_of(5) {
                    continue; // natural gaps in the crowd
                }
                let sx =
                    -len * 0.45 + seat as f32 * (len * 0.90 / 13.0) + (hash_unit(h, 1) - 0.5) * 1.1;
                let w = 0.75 + hash_unit(h, 2) * 0.65;
                let col = CROWD[(h as usize) % CROWD.len()];
                place_gs(
                    m,
                    Vec3::new(w, 0.52, 0.78),
                    Vec3::new(sx, tier_y + 0.15, tier_h + 0.52),
                    col,
                );
            }
        }

        // Back wall & side structural wind-cheeks (offset proud of end planes to avoid coplanar overlap).
        place_gs(
            m,
            Vec3::new(len - 0.4, 0.55, 8.4),
            Vec3::new(0.0, 10.75, 4.2),
            STRUCT_GREY,
        );
        for sx in [-len * 0.5 - 0.06, len * 0.5 + 0.06] {
            place_gs(
                m,
                Vec3::new(0.55, 11.1, 7.6),
                Vec3::new(sx, 5.55, 3.8),
                STRUCT_WHITE,
            );
        }

        // 5 steel roof-support columns along the rear/mid deck.
        for col_i in 0..5 {
            let sx = -len * 0.46 + col_i as f32 * (len * 0.92 / 4.0);
            place_gs(
                m,
                Vec3::new(0.42, 0.42, 9.2),
                Vec3::new(sx, 10.4, 4.6),
                STRUCT_DARK,
            );
            place_gs(
                m,
                Vec3::new(0.32, 0.32, 4.2),
                Vec3::new(sx, 5.4, 7.1),
                STRUCT_DARK,
            );
        }

        // Dramatic sloped cantilevered roof canopy tilted slightly upward toward the track!
        let roof_tilt = rot * Quat::from_rotation_x(0.11);
        let roof_center = gs_base + rot * Vec3::new(0.0, 5.8, 9.1);
        m.push_box(
            Vec3::new(len + 2.0, 12.6, 0.42),
            roof_tilt,
            roof_center,
            STRUCT_WHITE,
        );
        // Dark underside baffle + vivid racing-red front valance lip.
        m.push_box(
            Vec3::new(len + 1.6, 12.0, 0.18),
            roof_tilt,
            gs_base + rot * Vec3::new(0.0, 5.8, 8.84),
            STRUCT_DARK,
        );
        m.push_box(
            Vec3::new(len + 2.1, 0.45, 0.78),
            rot,
            gs_base + rot * Vec3::new(0.0, -0.4, 8.45),
            ACCENT_RED,
        );
    }

    // 3. Pit Wall, Paved Pit Apron, 6 Pit Garages & Race Control Tower on the RIGHT side.
    if complex.pit_clear {
        let mut pit_base = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, 0.0)
            - complex.left * complex.pit_offset_right
            + complex.fwd * complex.pit_s_center;
        let mut z_min = f32::MAX;
        for &sx in &[-24.0f32, 0.0, 24.0] {
            for &sy in &[0.0f32, -14.0] {
                let q = pit_base + complex.fwd * sx + complex.left * sy;
                z_min = z_min.min(terrain.height(q.x as f64, q.y as f64) as f32);
            }
        }
        pit_base.z = z_min;
        let place_pit = |m: &mut MeshData, size: Vec3, local: Vec3, col: [f32; 3]| {
            m.push_box(size, rot, pit_base + rot * local, col);
        };

        let pit_len = 50.0f32;
        // Paved concrete pit lane & paddock apron (sunk slightly below for clean edge).
        place_pit(
            m,
            Vec3::new(pit_len + 8.0, 17.5, 0.9),
            Vec3::new(0.0, -8.5, -0.38),
            PADDOCK_CONCRETE,
        );
        // Pit wall along the trackside edge with crisp blue/white livery.
        place_pit(
            m,
            Vec3::new(pit_len, 0.55, 1.15),
            Vec3::new(0.0, 0.0, 0.58),
            STRUCT_WHITE,
        );
        place_pit(
            m,
            Vec3::new(pit_len + 0.1, 0.60, 0.26),
            Vec3::new(0.0, 0.0, 0.92),
            ACCENT_BLUE,
        );
        // Race Timing / Pit-Wall Command Stand near the start line end.
        place_pit(
            m,
            Vec3::new(6.2, 1.8, 2.2),
            Vec3::new(14.0, -1.1, 1.1),
            STRUCT_DARK,
        );
        place_pit(
            m,
            Vec3::new(6.6, 2.3, 0.24),
            Vec3::new(14.0, -1.1, 2.35),
            ACCENT_RED,
        );

        // Main Pit Garage Complex (6 recessed bays + team header colours + VIP glass upper terrace).
        place_pit(
            m,
            Vec3::new(pit_len, 9.6, 5.4),
            Vec3::new(0.0, -12.6, 2.7),
            STRUCT_WHITE,
        );
        // Cantilevered flat paddock roof with crisp red fascia trim.
        place_pit(
            m,
            Vec3::new(pit_len + 1.8, 12.2, 0.48),
            Vec3::new(0.0, -11.4, 5.65),
            STRUCT_GREY,
        );
        place_pit(
            m,
            Vec3::new(pit_len + 1.9, 0.35, 0.55),
            Vec3::new(0.0, -5.3, 5.65),
            ACCENT_RED,
        );
        // Upper VIP lounge glass ribbon window along the paddock terrace.
        place_pit(
            m,
            Vec3::new(pit_len - 2.0, 0.30, 1.15),
            Vec3::new(0.0, -7.75, 4.55),
            GLASS_DARK,
        );
        // 6 distinct open pit garage bays with coloured team lintel banners!
        const TEAM_COLORS: [[f32; 3]; 6] = [
            ACCENT_RED,
            ACCENT_BLUE,
            ACCENT_YELLOW,
            ACCENT_TEAL,
            ACCENT_ORANGE,
            [0.22, 0.58, 0.28],
        ];
        let bay_span = (pit_len - 4.0) / 6.0;
        for (k, &team) in TEAM_COLORS.iter().enumerate() {
            let bx = -pit_len * 0.5 + 2.0 + (k as f32 + 0.5) * bay_span;
            // Dark recessed garage opening.
            place_pit(
                m,
                Vec3::new(bay_span - 1.3, 0.45, 2.85),
                Vec3::new(bx, -7.70, 1.45),
                STRUCT_DARK,
            );
            // Team colour banner above each bay.
            place_pit(
                m,
                Vec3::new(bay_span - 0.8, 0.38, 0.62),
                Vec3::new(bx, -7.68, 3.22),
                team,
            );
        }

        // Race Control Tower at the start-line end of the pit building!
        let tx = pit_len * 0.5 - 3.6;
        place_pit(
            m,
            Vec3::new(7.4, 7.4, 10.6),
            Vec3::new(tx, -12.0, 5.3),
            STRUCT_WHITE,
        );
        // Wrap-around dark observation deck glass + cantilevered top roof + antenna mast.
        place_pit(
            m,
            Vec3::new(7.7, 7.7, 2.0),
            Vec3::new(tx, -12.0, 8.9),
            GLASS_DARK,
        );
        place_pit(
            m,
            Vec3::new(8.6, 8.6, 0.48),
            Vec3::new(tx, -12.0, 10.85),
            STRUCT_DARK,
        );
        place_pit(
            m,
            Vec3::new(8.7, 8.7, 0.24),
            Vec3::new(tx, -12.0, 11.15),
            ACCENT_ORANGE,
        );
        place_pit(
            m,
            Vec3::new(0.18, 0.18, 3.4),
            Vec3::new(tx, -12.0, 12.9),
            STRUCT_GREY,
        );
    }
}

/// Three layered low-poly distant valley silhouettes (forested treeline ridge, rolling foothills,
/// and alpine peaks) ringing the circuit so every track sits in a scenic valley within the 800 m far plane,
/// capped in angular elevation so peaks sit gracefully below the clouds on both compact and large circuits.
fn horizon_ring(m: &mut MeshData, pts: &[CentrePoint], _grid: &TrackGrid<'_>, seed: u64) {
    const SECTORS: usize = 96;
    let n = pts.len() as f64;
    let (mut cx, mut cy) = (0.0, 0.0);
    for p in pts {
        cx += p.pos[0];
        cy += p.pos[1];
    }
    cx /= n;
    cy /= n;

    // Angular radial hull around the track centroid so elongated circuits get a tight scenic valley.
    let mut r_hull = [110.0f64; SECTORS];
    for p in pts {
        let dx = p.pos[0] - cx;
        let dy = p.pos[1] - cy;
        let r = (dx * dx + dy * dy).sqrt();
        let ang = dy.atan2(dx).rem_euclid(std::f64::consts::TAU);
        let bin = ((ang / std::f64::consts::TAU) * SECTORS as f64).floor() as usize % SECTORS;
        for d in [-2isize, -1, 0, 1, 2] {
            let b = (bin as isize + d).rem_euclid(SECTORS as isize) as usize;
            r_hull[b] = r_hull[b].max(r);
        }
    }
    // Smooth the hull while keeping it strictly outside the track.
    for _ in 0..5 {
        let prev = r_hull;
        for i in 0..SECTORS {
            let l = prev[(i + SECTORS - 1) % SECTORS];
            let r = prev[(i + 1) % SECTORS];
            r_hull[i] = prev[i].max(0.25 * l + 0.5 * prev[i] + 0.25 * r);
        }
    }

    // Strided track samples for fast exact minimum distance from any ridge point to the track.
    let stride = (pts.len() / 240).max(1);
    let min_dist_to_track = |x: f64, y: f64| -> f64 {
        let mut best_d2 = f64::MAX;
        for p in pts.iter().step_by(stride) {
            let dx = p.pos[0] - x;
            let dy = p.pos[1] - y;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
            }
        }
        best_d2.sqrt()
    };

    struct Layer {
        in_off: f64,
        crest_off: f64,
        out_off: f64,
        h_min: f32,
        h_max: f32,
        /// Maximum elevation slope (`height / min_dist_to_track`) so peaks never tower over clouds.
        max_slope: f32,
        base_col: [f32; 3],
        crest_col: [f32; 3],
        peak_col: [f32; 3],
        peak_threshold: f32,
        phase: f32,
        salt: u64,
    }

    // Tuned so ALL 3 layers remain clearly visible within Camera::default().far = 800 m, clear the
    // 125 m tree scatter, and stay gracefully in the lower ~15-26% of the sky well below clouds!
    let layers = [
        // Ring 1: Near pine treeline ridge (~2.5-4.0° elevation).
        Layer {
            in_off: 155.0,
            crest_off: 215.0,
            out_off: 280.0,
            h_min: 9.0,
            h_max: 20.0,
            max_slope: 0.062,
            base_col: [0.22, 0.44, 0.22],
            crest_col: [0.16, 0.34, 0.21],
            peak_col: [0.21, 0.40, 0.24],
            peak_threshold: 16.0,
            phase: 0.0,
            salt: 0x101,
        },
        // Ring 2: Mid-distance rolling blue-green foothills (~3.8-5.8° elevation).
        Layer {
            in_off: 240.0,
            crest_off: 325.0,
            out_off: 415.0,
            h_min: 18.0,
            h_max: 38.0,
            max_slope: 0.090,
            base_col: [0.21, 0.37, 0.31],
            crest_col: [0.28, 0.44, 0.42],
            peak_col: [0.36, 0.51, 0.50],
            peak_threshold: 31.0,
            phase: 1.37,
            salt: 0x202,
        },
        // Ring 3: Distant sculpted alpine peaks in atmospheric slate-blue (~5.2-7.6° elevation).
        Layer {
            in_off: 345.0,
            crest_off: 445.0,
            out_off: 550.0,
            h_min: 30.0,
            h_max: 64.0,
            max_slope: 0.125,
            base_col: [0.30, 0.42, 0.53],
            crest_col: [0.46, 0.55, 0.66],
            peak_col: [0.72, 0.77, 0.84],
            peak_threshold: 50.0,
            phase: 2.71,
            salt: 0x303,
        },
    ];

    for layer in &layers {
        let mut inner = Vec::with_capacity(SECTORS);
        let mut crest = Vec::with_capacity(SECTORS);
        let mut outer = Vec::with_capacity(SECTORS);
        let mut crest_c = Vec::with_capacity(SECTORS);

        for (i, &hull_r) in r_hull.iter().enumerate() {
            let ang = (i as f32 / SECTORS as f32) * TAU;
            let (ca, sa) = (ang.cos() as f64, ang.sin() as f64);
            let mut r_base = hull_r;
            // Ensure the inner foot always clears every part of the track by at least 145 m.
            for _ in 0..3 {
                let d_in = min_dist_to_track(
                    cx + ca * (r_base + layer.in_off),
                    cy + sa * (r_base + layer.in_off),
                );
                if d_in < 145.0 {
                    r_base += 145.0 - d_in + 10.0;
                } else {
                    break;
                }
            }
            let jitter = (hash_unit(seed ^ layer.salt, i as u64) - 0.5) * 24.0;
            let r_in = r_base + layer.in_off;
            let r_cr = r_base + layer.crest_off + jitter as f64;
            let r_out = r_base + layer.out_off;

            // Multi-harmonic ridge silhouette + crisp low-poly peak modulation.
            let p = layer.phase + (seed & 0xFF) as f32 * 0.07;
            let wave = 0.42 * (ang * 4.0 + p).sin()
                + 0.32 * (ang * 9.0 - p * 1.4).sin()
                + 0.26 * (ang * 17.0 + p * 0.6).cos();
            let rnd = hash_unit(seed ^ (layer.salt << 8), i as u64);
            let t = (0.5 + 0.36 * wave + 0.26 * (rnd - 0.5)).clamp(0.0, 1.0);
            let shaped = if layer.salt == 0x303 { t.powf(1.3) } else { t };
            let raw_h = layer.h_min + (layer.h_max - layer.h_min) * shaped;

            // Cap height by angular elevation from the nearest point on the track so peaks stay below clouds!
            let cr_x = cx + ca * r_cr;
            let cr_y = cy + sa * r_cr;
            let d_crest = min_dist_to_track(cr_x, cr_y) as f32;
            let h = raw_h.min((d_crest * layer.max_slope).max(layer.h_min * 0.65));

            let pt = |r: f64, z: f32| Vec3::new((cx + ca * r) as f32, (cy + sa * r) as f32, z);
            inner.push(pt(r_in, -2.5));
            crest.push(pt(r_cr, h));
            outer.push(pt(r_out, -2.5));

            let snow_t = ((h - layer.peak_threshold)
                / (layer.h_max - layer.peak_threshold).max(1.0))
            .clamp(0.0, 1.0);
            let tint = 0.94 + 0.12 * hash_unit(seed ^ (layer.salt << 16), i as u64);
            crest_c.push(scale3(mix3(layer.crest_col, layer.peak_col, snow_t), tint));
        }

        // Emit crisp low-poly faceted triangles along both slopes of the ridge ring.
        for i in 0..SECTORS {
            let j = (i + 1) % SECTORS;
            let bc = layer.base_col;
            let (b0, b1) = (inner[i], inner[j]);
            let (c0, c1) = (crest[i], crest[j]);
            let (o0, o1) = (outer[i], outer[j]);
            let (cc0, cc1) = (crest_c[i], crest_c[j]);

            // Inner slope (faces inward toward the track and upward).
            if i % 2 == 0 {
                m.tri_colored([b0, c0, c1], [bc, cc0, cc1]);
                m.tri_colored([b0, c1, b1], [bc, cc1, bc]);
            } else {
                m.tri_colored([b0, c0, b1], [bc, cc0, bc]);
                m.tri_colored([b1, c0, c1], [bc, cc0, cc1]);
            }
            // Outer slope (faces outward and upward).
            m.tri_colored([c0, o0, o1], [cc0, bc, bc]);
            m.tri_colored([c0, o1, c1], [cc0, bc, cc1]);
        }
    }
}

/// Flat multi-tone meadow patches covering a rectangle at ground level (`z = 0`), subdivided into
/// `cell`-sized quads with per-vertex colour variation so large areas have smooth organic colour and
/// zero depth-precision sliver issues.
fn ground_patches(m: &mut MeshData, x0: f64, x1: f64, y0: f64, y1: f64, cell: f64, seed: u64) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let ix0 = (x0 / cell).floor() as i32;
    let ix1 = (x1 / cell).ceil() as i32;
    let iy0 = (y0 / cell).floor() as i32;
    let iy1 = (y1 / cell).ceil() as i32;
    for iy in iy0..iy1 {
        let ya = (iy as f64 * cell).max(y0);
        let yb = ((iy + 1) as f64 * cell).min(y1);
        for ix in ix0..ix1 {
            let xa = (ix as f64 * cell).max(x0);
            let xb = ((ix + 1) as f64 * cell).min(x1);
            let c00 = grass_color(xa, ya, seed);
            let c10 = grass_color(xb, ya, seed);
            let c11 = grass_color(xb, yb, seed);
            let c01 = grass_color(xa, yb, seed);
            m.quad_colored(
                [
                    Vec3::new(xa as f32, ya as f32, 0.0),
                    Vec3::new(xb as f32, ya as f32, 0.0),
                    Vec3::new(xb as f32, yb as f32, 0.0),
                    Vec3::new(xa as f32, yb as f32, 0.0),
                ],
                [c00, c10, c11, c01],
            );
        }
    }
}

/// Varied multi-tier pines, cypresses, broadleaf trees, trackside bush clusters, and emissive start
/// gantry light pods, placed deterministically from the track's scenery seed.
pub fn scenery_items(track: &Track, boxes: MeshId, cones: MeshId) -> Vec<DrawItem> {
    let pts = track.centreline(2.0);
    let terrain = Terrain::new(track);
    let mut items = Vec::new();
    if pts.len() < 3 {
        return items;
    }

    let clearance =
        track.width_m / 2.0 + track.runoff_m.map_or(14.0, |r| (1.6 * r + 4.0).max(14.0));
    let grid = TrackGrid::new(&pts, clearance.max(16.0));
    let complex = StartComplex::compute(track, &pts, &terrain, &grid);

    let mut rng = track.scenery.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || {
        // xorshift64*
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        (rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    };

    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in &pts {
        x0 = x0.min(p.pos[0]);
        x1 = x1.max(p.pos[0]);
        y0 = y0.min(p.pos[1]);
        y1 = y1.max(p.pos[1]);
    }
    let pad = 125.0;

    // Seed natural grove anchors so foliage forms organic forest clusters alongside scattered trees.
    let n_groves = (track.scenery.trees as usize / 8).clamp(6, 48);
    let mut groves: Vec<(f64, f64, f32)> = Vec::with_capacity(n_groves);
    for _ in 0..n_groves {
        let gx = x0 - pad + next() * (x1 - x0 + 2.0 * pad);
        let gy = y0 - pad + next() * (y1 - y0 + 2.0 * pad);
        let kind_bias = next() as f32;
        groves.push((gx, gy, kind_bias));
    }

    let mut placed = 0;
    let mut tries = 0;
    let max_tries = (track.scenery.trees as usize).saturating_mul(24);
    while placed < track.scenery.trees as usize && tries < max_tries {
        tries += 1;
        // 65% clustered near a grove anchor for lush woodland banks, 35% scattered across the meadow.
        let (x, y, grove_bias) = if !groves.is_empty() && next() < 0.65 {
            let g = groves[(next() * groves.len() as f64) as usize % groves.len()];
            let ang = next() * std::f64::consts::TAU;
            let dist = (next().sqrt()) * 52.0;
            (g.0 + ang.cos() * dist, g.1 + ang.sin() * dist, g.2)
        } else {
            (
                x0 - pad + next() * (x1 - x0 + 2.0 * pad),
                y0 - pad + next() * (y1 - y0 + 2.0 * pad),
                next() as f32,
            )
        };

        if grid.near(x, y, clearance) || complex.contains(x, y) {
            continue;
        }

        let pos = Vec3::new(x as f32, y as f32, terrain.height(x, y) as f32);
        let kind_roll = (0.55 * next() as f32 + 0.45 * grove_bias).clamp(0.0, 0.999);
        let yaw = next() as f32 * TAU;
        let lean_x = (next() as f32 - 0.5) * 0.08;
        let lean_y = (next() as f32 - 0.5) * 0.08;
        let shade = 0.84 + next() as f32 * 0.30;
        let h_rand = next() as f32;
        let w_rand = next() as f32;
        let tint_roll = next() as f32;

        if kind_roll < 0.46 {
            // 1. Multi-tiered Alpine Pine (trunk + 3 stacked progressively narrower pine tiers).
            let h = 6.0 + h_rand * 6.5;
            let r = h * (0.30 + w_rand * 0.11);
            let lean = Quat::from_euler(glam::EulerRot::ZXY, yaw, lean_x, lean_y);
            items.push(DrawItem {
                mesh: boxes,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(0.48, 0.48, h * 0.28),
                    lean,
                    pos + Vec3::Z * (h * 0.12),
                ),
                color: [0.36, 0.24, 0.15, 1.0],
            });
            let tiers = [
                (0.20, 1.00, 0.46, [0.13, 0.34, 0.17]),
                (0.42, 0.78, 0.42, [0.17, 0.42, 0.20]),
                (0.64, 0.54, 0.38, [0.22, 0.49, 0.22]),
            ];
            for (t_i, &(z_frac, r_frac, h_frac, col)) in tiers.iter().enumerate() {
                let tier_rot =
                    Quat::from_euler(glam::EulerRot::ZXY, yaw + t_i as f32 * 0.85, lean_x, lean_y);
                let c = scale3(col, shade);
                items.push(DrawItem {
                    mesh: cones,
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::new(r * 2.0 * r_frac, r * 2.0 * r_frac, h * h_frac),
                        tier_rot,
                        pos + Vec3::Z * (h * z_frac),
                    ),
                    color: [c[0], c[1], c[2], 1.0],
                });
            }
        } else if kind_roll < 0.62 {
            // 2. Tall slender Mediterranean Cypress / Spruce (distinct narrow vertical silhouette).
            let h = 7.5 + h_rand * 5.5;
            let r = h * (0.16 + w_rand * 0.05);
            let lean = Quat::from_euler(glam::EulerRot::ZXY, yaw, lean_x * 0.6, lean_y * 0.6);
            items.push(DrawItem {
                mesh: boxes,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(0.38, 0.38, h * 0.22),
                    lean,
                    pos + Vec3::Z * (h * 0.09),
                ),
                color: [0.34, 0.23, 0.15, 1.0],
            });
            let c0 = scale3([0.13, 0.34, 0.20], shade);
            let c1 = scale3([0.18, 0.42, 0.24], shade);
            items.push(DrawItem {
                mesh: cones,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(r * 2.2, r * 2.2, h * 0.58),
                    lean,
                    pos + Vec3::Z * (h * 0.14),
                ),
                color: [c0[0], c0[1], c0[2], 1.0],
            });
            items.push(DrawItem {
                mesh: cones,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(r * 1.65, r * 1.65, h * 0.52),
                    lean * Quat::from_rotation_z(0.6),
                    pos + Vec3::Z * (h * 0.48),
                ),
                color: [c1[0], c1[1], c1[2], 1.0],
            });
        } else if kind_roll < 0.88 {
            // 3. Clustered Broadleaf / Oak Tree (sculpted overlapping rotated canopy blocks, with occasional
            //    Art of Rally golden-amber / russet accent trees!).
            let h = 5.2 + h_rand * 4.4;
            let crown_r = h * (0.42 + w_rand * 0.14);
            let lean = Quat::from_euler(glam::EulerRot::ZXY, yaw, lean_x, lean_y);
            items.push(DrawItem {
                mesh: boxes,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(0.58, 0.58, h * 0.46),
                    lean,
                    pos + Vec3::Z * (h * 0.22),
                ),
                color: [0.39, 0.27, 0.17, 1.0],
            });
            let (base_col, hi_col) = if tint_roll < 0.13 {
                // Golden-amber / autumn maple accent!
                ([0.74, 0.44, 0.15], [0.88, 0.62, 0.18])
            } else if tint_roll < 0.22 {
                // Warm russet-orange autumn accent!
                ([0.76, 0.30, 0.14], [0.88, 0.44, 0.16])
            } else if tint_roll < 0.55 {
                // Warm sunlit olive-meadow canopy.
                ([0.28, 0.51, 0.21], [0.39, 0.60, 0.24])
            } else {
                // Lush emerald summer broadleaf.
                ([0.20, 0.46, 0.20], [0.29, 0.56, 0.23])
            };
            let puffs = [
                (
                    Vec3::new(0.0, 0.0, h * 0.66),
                    Vec3::new(crown_r * 1.45, crown_r * 1.35, h * 0.44),
                    0.0,
                    base_col,
                ),
                (
                    Vec3::new(crown_r * 0.42, crown_r * 0.24, h * 0.58),
                    Vec3::new(crown_r * 1.05, crown_r * 0.98, h * 0.34),
                    FRAC_PI_4,
                    hi_col,
                ),
                (
                    Vec3::new(-crown_r * 0.38, -crown_r * 0.28, h * 0.72),
                    Vec3::new(crown_r * 0.98, crown_r * 0.95, h * 0.34),
                    -0.55,
                    hi_col,
                ),
            ];
            for (off, sc, spin, col) in puffs {
                let c = scale3(col, shade);
                let r_puff = Quat::from_euler(glam::EulerRot::ZXY, yaw + spin, 0.14, -0.10);
                items.push(DrawItem {
                    mesh: boxes,
                    model: Mat4::from_scale_rotation_translation(sc, r_puff, pos + lean * off),
                    color: [c[0], c[1], c[2], 1.0],
                });
            }
        } else {
            // 4. Low Trackside Bush / Shrub Cluster (2-3 overlapping low leafy mounds hugging the terrain).
            let r = 1.4 + w_rand * 1.2;
            let bh = 1.1 + h_rand * 1.1;
            let (col_a, col_b) = if tint_roll < 0.15 {
                ([0.24, 0.48, 0.20], [0.76, 0.56, 0.18]) // flowering gorse/broom shrub
            } else {
                ([0.20, 0.45, 0.19], [0.28, 0.54, 0.23])
            };
            let ca = scale3(col_a, shade);
            let cb = scale3(col_b, shade);
            items.push(DrawItem {
                mesh: boxes,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(r * 1.4, r * 1.2, bh),
                    Quat::from_euler(glam::EulerRot::ZXY, yaw, 0.12, 0.08),
                    pos + Vec3::Z * (bh * 0.42),
                ),
                color: [ca[0], ca[1], ca[2], 1.0],
            });
            items.push(DrawItem {
                mesh: cones,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(r * 1.5, r * 1.5, bh * 1.05),
                    Quat::from_rotation_z(yaw + PI * 0.3),
                    pos + Vec3::new(yaw.cos() * r * 0.45, yaw.sin() * r * 0.45, -0.05),
                ),
                color: [cb[0], cb[1], cb[2], 1.0],
            });
        }
        placed += 1;
    }

    // 5 emissive glowing red starting lights on the gantry housing (tint.a = 0.0 so they shine at dusk/night
    // and catch subtle bloom from both grid and approach views!).
    let rot = Quat::from_rotation_z(complex.yaw);
    for k in 0..5 {
        let ly = -2.4 + k as f32 * 1.2;
        items.push(DrawItem {
            mesh: boxes,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(0.78, 0.46, 0.28),
                rot,
                complex.origin + rot * Vec3::new(-0.14, ly, 5.88),
            ),
            color: [1.0, 0.16, 0.12, 0.0],
        });
    }

    items
}

/// Colours of the racing line: accelerate, hold (at the cornering limit), brake.
const LINE_GO: [f32; 3] = [0.55, 1.0, 0.2];
const LINE_HOLD: [f32; 3] = [0.98, 0.78, 0.15];
const LINE_BRAKE: [f32; 3] = [0.92, 0.15, 0.12];

/// The racing line painted on the asphalt, from `[x, y, speed, phase, ...]` (phase 1 accelerate, 0 hold, -1 brake),
/// as a closed loop, lying on the road surface `height(x, y)`. Drawn as short dashes so the track still reads
/// underneath.
pub fn racing_line_mesh(points: &[f32], height: impl Fn(f32, f32) -> f32) -> MeshData {
    let mut m = MeshData::default();
    let n = points.len() / 4;
    if n < 3 {
        return m;
    }
    let at = |i: usize| {
        let o = (i % n) * 4;
        let (x, y) = (points[o], points[o + 1]);
        (Vec3::new(x, y, height(x, y) + 0.038), points[o + 3])
    };
    let half = 0.35;
    for i in 0..n {
        // Every third segment is a gap.
        if i % 3 == 2 {
            continue;
        }
        let ((a, phase), (b, _), (c, _)) = (at(i + n - 1), at(i), at(i + 1));
        let (p, q) = (b, c);
        let d0 = (b - a).normalize_or_zero();
        let d1 = (c - b).normalize_or_zero();
        let l0 = Vec3::new(-d0.y, d0.x, 0.0).normalize_or_zero() * half;
        let l1 = Vec3::new(-d1.y, d1.x, 0.0).normalize_or_zero() * half;
        let col = if phase > 0.5 {
            LINE_GO
        } else if phase < -0.5 {
            LINE_BRAKE
        } else {
            LINE_HOLD
        };
        m.quad([p - l0, q - l1, q + l1, p + l0], col);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_track(file: &str) -> Track {
        let path = format!("{}/../../tracks/{file}", env!("CARGO_MANIFEST_DIR"));
        apex_spec::parse_track(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn track_meshes_and_scenery_are_valid_across_circuits() {
        for file in [
            "test-loop.json",
            "hill-loop.json",
            "spa.json",
            "suzuka.json",
            "class-reference.json",
        ] {
            let track = load_track(file);
            let t0 = std::time::Instant::now();
            let mesh = track_mesh(&track);
            let mesh_ms = t0.elapsed().as_millis();
            assert!(
                mesh.indices.len() > 1000 && mesh.indices.len().is_multiple_of(3),
                "{file}: bad index count {}",
                mesh.indices.len()
            );
            assert!(
                mesh.indices
                    .iter()
                    .all(|&i| (i as usize) < mesh.vertices.len()),
                "{file}: out of bounds index"
            );
            for v in &mesh.vertices {
                assert!(
                    v.pos.iter().all(|x| x.is_finite())
                        && v.normal.iter().all(|x| x.is_finite())
                        && v.color.iter().all(|x| x.is_finite()),
                    "{file}: non-finite vertex {v:?}"
                );
            }
            let tris = mesh.indices.len() / 3;
            // Keep static track geometry reasonable for WebGL2 on mid-range laptops.
            assert!(tris < 250_000, "{file}: too many triangles ({tris})");

            let t1 = std::time::Instant::now();
            let a = scenery_items(&track, MeshId(0), MeshId(1));
            let scen_ms = t1.elapsed().as_millis();
            let b = scenery_items(&track, MeshId(0), MeshId(1));
            assert_eq!(a, b, "{file}: scenery not deterministic");
            assert!(
                a.len() >= track.scenery.trees as usize,
                "{file}: {} items < {} trees",
                a.len(),
                track.scenery.trees
            );
            eprintln!(
                "{file}: {tris} tris ({mesh_ms} ms), {} scenery items ({scen_ms} ms)",
                a.len()
            );
        }
    }

    #[test]
    fn racing_groove_darkens_asphalt_in_corners() {
        let track = load_track("test-loop.json");
        let pts = track.centreline(2.0);
        let (gu, gk) = compute_racing_groove(&pts);
        let max_k = gk.iter().copied().fold(0.0f32, f32::max);
        let min_k = gk.iter().copied().fold(1.0f32, f32::min);
        assert!(max_k > 0.75, "expected heavy corner rubber, got {max_k}");
        assert!(min_k < max_k - 0.15, "expected straight vs corner contrast");
        // Groove shifts toward inside apex in corners.
        let max_abs_u = gu.iter().map(|u| u.abs()).fold(0.0f32, f32::max);
        assert!(
            max_abs_u > 0.25,
            "expected lateral groove shift, got {max_abs_u}"
        );
        // Rubbered groove vertex color is visibly darker than clean edge asphalt.
        let peak_i = gk
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        let dark = asphalt_color(peak_i, gu[peak_i], gu[peak_i], gk[peak_i]);
        let edge = asphalt_color(peak_i, -gu[peak_i].signum(), gu[peak_i], gk[peak_i]);
        let lum = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        assert!(
            lum(dark) < lum(edge) * 0.75,
            "groove ({:.3}) should be visibly darker than off-line ({:.3})",
            lum(dark),
            lum(edge)
        );
    }
}
