//! Endless mode: a road and the land around it, generated from a seed as the car drives, forever.
//!
//! Everything is a pure function of the seed, so the physics (in its worker) and the renderer (on the page) each
//! build their own copy and get exactly the same ground without sending any geometry between them.
//!
//! - **The land** is fractal noise whose character changes every couple of kilometres between seven biomes
//!   (meadow, forest hills, desert, alpine, ghat, mountain pass, canyon), blending over a few hundred metres.
//!   Ghats and passes lift the whole biome into a ridge the road has to climb and come down again.
//! - **The road** is laid one 2 m step at a time. Its heading wanders with smooth noise but never turns more than
//!   about 63° off the +x axis, so `x` always increases along the road: it can never cross or double back on
//!   itself, and finding the road near a point is a binary search on `x`. Its height follows the land's broad
//!   shape with a limited grade and gentle crests, so it cuts through hills and rides embankments over dips.
//! - **Near the road** the land eases from the road's height back to its own over [`SPREAD`] metres, exactly as on
//!   a hilly circuit ([`crate::Terrain`]).
//!
//! The road is generated ahead of the car on demand ([`Endless::ensure`]) and dropped far behind it
//! ([`Endless::trim`]), so memory stays flat however far you drive.

use std::collections::VecDeque;

use crate::terrain::KERB_RADIUS;
use crate::terrain::{Patch, SPREAD};

/// Distance between road samples, m.
pub const STEP: f64 = 2.0;
/// Asphalt width, m.
pub const ROAD_WIDTH: f64 = 9.0;
/// Kerb width on tight corners, m.
pub const KERB_WIDTH: f64 = 0.9;
/// Steepest grade the road takes, rise over run. Real main roads rarely exceed 10-12%.
pub const MAX_GRADE: f64 = 0.10;
/// Furthest the road heads from +x, radians (about 63°). Keeps `x` increasing along the road.
pub const MAX_HEADING: f64 = 1.1;
/// Length of one biome, m along x.
pub const BIOME_LENGTH: f64 = 2400.0;
/// How far a biome blends into the next, m.
pub const BIOME_BLEND: f64 = 500.0;

/// The kinds of land the road passes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Biome {
    Meadow = 0,
    Forest = 1,
    Desert = 2,
    Alpine = 3,
    /// A ghat road: a steep, jungle-covered escarpment climbed on tight back-to-back bends.
    Ghat = 4,
    /// A high mountain pass: bare rock and snow, the road cut into the slopes up to a col.
    Pass = 5,
    /// Red-rock canyon country: flat-topped mesas with steep walls, the road on the canyon floor.
    Canyon = 6,
}

impl Biome {
    pub const ALL: [Biome; 7] = [
        Biome::Meadow,
        Biome::Forest,
        Biome::Desert,
        Biome::Alpine,
        Biome::Ghat,
        Biome::Pass,
        Biome::Canyon,
    ];

    /// Name shown when the road enters the biome.
    pub fn name(self) -> &'static str {
        match self {
            Biome::Meadow => "Meadows",
            Biome::Forest => "Forest hills",
            Biome::Desert => "Desert",
            Biome::Alpine => "Alpine valley",
            Biome::Ghat => "Ghat road",
            Biome::Pass => "Mountain pass",
            Biome::Canyon => "Canyon",
        }
    }

    /// Tightest corner the road takes here, m of radius.
    pub fn min_radius(self) -> f64 {
        match self {
            Biome::Ghat => 28.0,
            Biome::Pass => 35.0,
            _ => 60.0,
        }
    }

    fn shape(self) -> Shape {
        match self {
            // amplitude (m), wavelength of the broad shape (m), detail amplitude (m), how much the road wanders.
            Biome::Meadow => Shape {
                amp: 8.0,
                wave: 420.0,
                detail: 1.2,
                twist: 0.8,
                follow: 1.0,
                lift: 0.0,
                bends: 0.0,
            },
            Biome::Forest => Shape {
                amp: 26.0,
                wave: 380.0,
                detail: 3.0,
                twist: 1.0,
                follow: 0.8,
                lift: 0.0,
                bends: 0.0,
            },
            Biome::Desert => Shape {
                amp: 10.0,
                wave: 300.0,
                detail: 4.0,
                twist: 0.45,
                follow: 0.9,
                lift: 0.0,
                bends: 0.0,
            },
            Biome::Alpine => Shape {
                amp: 70.0,
                wave: 520.0,
                detail: 8.0,
                twist: 1.15,
                follow: 0.45,
                lift: 0.0,
                bends: 0.0,
            },
            Biome::Ghat => Shape {
                amp: 24.0,
                wave: 300.0,
                detail: 3.0,
                twist: 1.0,
                follow: 0.9,
                lift: 85.0,
                bends: 1.0,
            },
            Biome::Pass => Shape {
                amp: 40.0,
                wave: 600.0,
                detail: 7.0,
                twist: 0.9,
                follow: 0.8,
                lift: 100.0,
                bends: 0.85,
            },
            Biome::Canyon => Shape {
                amp: 6.0,
                wave: 500.0,
                detail: 1.5,
                twist: 0.7,
                follow: 0.3,
                lift: 0.0,
                bends: 0.0,
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Shape {
    amp: f64,
    wave: f64,
    detail: f64,
    twist: f64,
    /// How much of the land's broad shape the road follows: below 1 it keeps to the valleys and cuts through.
    follow: f64,
    /// Height of the ridge the whole biome rises into and falls from again, m (0 for none).
    lift: f64,
    /// How much tight, short-wavelength bending the road does on top of its wander.
    bends: f64,
}

/// A point on the generated road.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadPoint {
    pub pos: [f64; 2],
    /// Unit direction of travel.
    pub dir: [f64; 2],
    /// Distance from the start, m.
    pub s: f64,
    /// Height of the road, m.
    pub z: f64,
    /// Signed curvature, 1/m (positive turns left).
    pub curvature: f64,
    pub kerb: bool,
}

/// Where the road generator has got to.
#[derive(Clone, Copy, Debug)]
struct Head {
    k: u64,
    x: f64,
    y: f64,
    heading: f64,
    z: f64,
    grade: f64,
}

/// Closest point of one stretch of road: distance, distance along the road, road height, kerbs there.
#[derive(Clone, Copy, Debug)]
struct Near {
    d: f64,
    s: f64,
    z: f64,
    kerb: bool,
}

/// A seeded endless road and its land.
pub struct Endless {
    seed: u64,
    /// Generated road, oldest first. `pts[0]` is sample number `first`.
    pts: VecDeque<RoadPoint>,
    first: u64,
    head: Head,
    /// Heading of the last two samples, for curvature.
    prev_heading: f64,
}

/// Size of the tight bends in twisty biomes (heading, radians) and their wavelength along the road, m.
const BENDS: f64 = 0.42;
const BENDS_WAVE: f64 = 70.0;
/// Height of a canyon's mesas, m.
const MESA: f64 = 42.0;

/// The ridge a lifted biome rises into: 0 at the ends of its cell, 1 in the middle, smooth throughout.
fn ridge(x: f64) -> f64 {
    let f = (x / BIOME_LENGTH).rem_euclid(1.0);
    (std::f64::consts::PI * f).sin().powi(2)
}

/// Background weight: how firmly the land keeps its own shape away from the road (as on circuits).
const W_GROUND: f64 = 1.0 / 900.0;
/// Half width plus kerbs: the level road.
pub const EDGE: f64 = ROAD_WIDTH / 2.0 + KERB_WIDTH;

impl Endless {
    pub fn new(seed: u64) -> Self {
        let mut e = Self {
            seed,
            pts: VecDeque::new(),
            first: 0,
            head: Head {
                k: 0,
                x: 0.0,
                y: 0.0,
                heading: 0.0,
                z: 0.0,
                grade: 0.0,
            },
            prev_heading: 0.0,
        };
        // Start level with the land, heading where the road wants to go.
        e.head.z = e.road_target(0.0, 0.0);
        e.head.heading = e.target_heading(0.0, 0.0);
        e.prev_heading = e.head.heading;
        e.ensure(600.0);
        e
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Generate the road at least to `s` metres from the start.
    pub fn ensure(&mut self, s: f64) {
        while (self.head.k as f64) * STEP <= s + STEP {
            self.extend();
        }
    }

    /// Generate the road at least until it passes `x`.
    pub fn ensure_x(&mut self, x: f64) {
        while self.head.x <= x {
            self.extend();
        }
    }

    /// Forget the road more than `s` metres from the start behind (keeps at least two points).
    pub fn trim(&mut self, s: f64) {
        while self.pts.len() > 2 && self.pts[1].s < s {
            self.pts.pop_front();
            self.first += 1;
        }
    }

    /// The road generated so far (and not yet trimmed), oldest first.
    pub fn road(&self) -> &VecDeque<RoadPoint> {
        &self.pts
    }

    /// The road sample `s` metres from the start, if it is generated.
    pub fn at(&self, s: f64) -> Option<RoadPoint> {
        let k = (s / STEP).round();
        if k < self.first as f64 {
            return None;
        }
        self.pts.get((k as u64 - self.first) as usize).copied()
    }

    fn extend(&mut self) {
        let h = self.head;
        let target = self.target_heading(h.k as f64 * STEP, h.x);
        // The heading noise is smooth, so the road turns smoothly; never past MAX_HEADING.
        let heading = target.clamp(-MAX_HEADING, MAX_HEADING);
        let dir = [heading.cos(), heading.sin()];
        let curvature = wrap(heading - self.prev_heading) / STEP;
        let point = RoadPoint {
            pos: [h.x, h.y],
            dir,
            s: h.k as f64 * STEP,
            z: h.z,
            curvature,
            kerb: curvature.abs() > 1.0 / KERB_RADIUS,
        };
        if let Some(last) = self.pts.back_mut() {
            // Kerbs where either end of a segment is tight (as on circuits).
            last.kerb |= point.kerb;
        }
        self.pts.push_back(point);
        // Next sample.
        let (nx, ny) = (h.x + dir[0] * STEP, h.y + dir[1] * STEP);
        // Height: steer the grade towards the land's broad shape, limited, and change it gently (rounded crests).
        let want = ((self.road_target(nx, ny) - h.z) / 60.0).clamp(-MAX_GRADE, MAX_GRADE);
        let grade = h.grade + (want - h.grade) * (STEP / 40.0);
        self.prev_heading = heading;
        self.head = Head {
            k: h.k + 1,
            x: nx,
            y: ny,
            heading,
            z: h.z + grade * STEP,
            grade,
        };
    }

    /// Where the road wants to head `s` metres along, at `x`: smooth noise, wandering more in twisty biomes.
    fn target_heading(&self, s: f64, x: f64) -> f64 {
        let twist: f64 = self
            .biomes(x)
            .iter()
            .map(|(b, w)| b.shape().twist * w)
            .sum();
        let bends: f64 = self
            .biomes(x)
            .iter()
            .map(|(b, w)| b.shape().bends * w)
            .sum();
        let n = 0.6 * noise1(self.seed ^ 0xA1, s / 900.0)
            + twist
                * (0.3 * noise1(self.seed ^ 0xA2, s / 320.0)
                    + 0.14 * noise1(self.seed ^ 0xA3, s / 140.0))
            + bends * BENDS * noise1(self.seed ^ 0xA4, s / BENDS_WAVE);
        // A smooth limit (no kink in the curvature) just inside MAX_HEADING.
        MAX_HEADING * (n * 1.15 / MAX_HEADING).tanh()
    }

    /// Which biomes are at `x`, with weights that sum to 1 (one biome, or two while blending).
    pub fn biomes(&self, x: f64) -> Vec<(Biome, f64)> {
        let cell = (x / BIOME_LENGTH).floor();
        let f = x - cell * BIOME_LENGTH;
        let here = self.biome_of(cell as i64);
        if f < BIOME_LENGTH - BIOME_BLEND {
            return vec![(here, 1.0)];
        }
        let next = self.biome_of(cell as i64 + 1);
        let t = smooth((f - (BIOME_LENGTH - BIOME_BLEND)) / BIOME_BLEND);
        if next == here {
            vec![(here, 1.0)]
        } else {
            vec![(here, 1.0 - t), (next, t)]
        }
    }

    /// The main biome at `x`.
    pub fn biome(&self, x: f64) -> Biome {
        self.biomes(x)
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(Biome::Meadow, |b| b.0)
    }

    fn biome_of(&self, cell: i64) -> Biome {
        // The start is always a meadow, so the first kilometre is gentle.
        if cell <= 0 {
            return Biome::Meadow;
        }
        const N: u64 = Biome::ALL.len() as u64;
        let raw = |c: i64| (hash(self.seed ^ 0xB1, c, 0) >> 20) % N;
        let mut b = raw(cell);
        if b == raw(cell - 1) {
            b = (b + 1 + (hash(self.seed ^ 0xB2, cell, 0) >> 20) % (N - 1)) % N;
        }
        Biome::ALL[b as usize]
    }

    /// The height the road heads for at `(x, y)`: the land's broad shape, flattened where it is mountainous.
    fn road_target(&self, x: f64, y: f64) -> f64 {
        let follow: f64 = self
            .biomes(x)
            .iter()
            .map(|(b, w)| b.shape().follow * w)
            .sum();
        follow * self.broad(x, y)
    }

    /// The land's broad shape at `(x, y)`, m.
    fn broad(&self, x: f64, y: f64) -> f64 {
        self.biomes(x)
            .iter()
            .map(|&(b, w)| {
                let sh = b.shape();
                let sd = self.seed ^ (b as u64 * 0x1000);
                let n = noise2(sd, x / sh.wave, y / sh.wave)
                    + 0.5 * noise2(sd ^ 1, x / (sh.wave * 0.5), y / (sh.wave * 0.5));
                w * (sh.amp * n / 1.5 + ridge(x) * sh.lift)
            })
            .sum()
    }

    /// The land's own height at `(x, y)`, before the road shapes it, m.
    pub fn land(&self, x: f64, y: f64) -> f64 {
        self.biomes(x)
            .iter()
            .map(|&(b, w)| {
                let sh = b.shape();
                let sd = self.seed ^ (b as u64 * 0x1000);
                let wave = sh.wave;
                let mut h = sh.amp
                    * (noise2(sd, x / wave, y / wave)
                        + 0.5 * noise2(sd ^ 1, x / (wave * 0.5), y / (wave * 0.5)))
                    / 1.5
                    + ridge(x) * sh.lift;
                let d = sh.detail;
                h += match b {
                    // Dunes: sharp-crested ripples.
                    Biome::Desert => d * (1.0 - noise2(sd ^ 2, x / 70.0, y / 45.0).abs() * 2.0),
                    // Mesas: flat tops with steep (but drivable-looking) walls, rising from the canyon floor.
                    Biome::Canyon => {
                        let m = noise2(sd ^ 2, x / 170.0, y / 170.0)
                            + 0.3 * noise2(sd ^ 3, x / 60.0, y / 60.0);
                        MESA * smooth((m + 0.2) / 0.85) + d * noise2(sd ^ 4, x / 30.0, y / 30.0)
                    }
                    // Craggy peaks.
                    Biome::Alpine | Biome::Pass => {
                        d * (noise2(sd ^ 2, x / 90.0, y / 90.0)
                            + 0.5 * noise2(sd ^ 3, x / 35.0, y / 35.0))
                    }
                    _ => {
                        d * (noise2(sd ^ 2, x / 60.0, y / 60.0)
                            + 0.4 * noise2(sd ^ 3, x / 25.0, y / 25.0))
                    }
                };
                w * h
            })
            .sum()
    }

    /// Index range of road samples whose `x` is within `reach` of `x`.
    fn span(&self, x: f64, reach: f64) -> (usize, usize) {
        let lo = self.pts.partition_point(|p| p.pos[0] < x - reach);
        let hi = self.pts.partition_point(|p| p.pos[0] <= x + reach);
        (lo, hi)
    }

    /// The closest point of each separate stretch of road within `reach` of `(x, y)`.
    fn near(&self, x: f64, y: f64, reach: f64, out: &mut Vec<Near>) {
        out.clear();
        let (lo, hi) = self.span(x, reach + STEP);
        if hi <= lo + 1 {
            return;
        }
        // Coarse pass every 4th sample, then refine around each local minimum (one per stretch).
        const C: usize = 4;
        let d2 = |i: usize| {
            let p = self.pts[i].pos;
            (p[0] - x).powi(2) + (p[1] - y).powi(2)
        };
        let idx: Vec<usize> = (lo..hi).step_by(C).chain(std::iter::once(hi - 1)).collect();
        let ds: Vec<f64> = idx.iter().map(|&i| d2(i)).collect();
        let slack = reach + C as f64 * STEP;
        for j in 0..idx.len() {
            let left = j == 0 || ds[j] <= ds[j - 1];
            let right = j + 1 == idx.len() || ds[j] < ds[j + 1];
            if !(left && right) || ds[j] > slack * slack {
                continue;
            }
            let (a, b) = (idx[j].saturating_sub(C).max(lo), (idx[j] + C).min(hi - 1));
            let mut best: Option<Near> = None;
            for i in a..b.max(a + 1) {
                if i + 1 >= self.pts.len() {
                    break;
                }
                let n = self.project(i, x, y);
                if best.is_none_or(|bn| n.d < bn.d) {
                    best = Some(n);
                }
            }
            if let Some(n) = best.filter(|n| n.d <= reach) {
                out.push(n);
            }
        }
    }

    fn project(&self, i: usize, x: f64, y: f64) -> Near {
        let (p, q) = (self.pts[i], self.pts[i + 1]);
        let (dx, dy) = (q.pos[0] - p.pos[0], q.pos[1] - p.pos[1]);
        let len2 = (dx * dx + dy * dy).max(1e-12);
        let t = (((x - p.pos[0]) * dx + (y - p.pos[1]) * dy) / len2).clamp(0.0, 1.0);
        Near {
            d: (x - p.pos[0] - t * dx).hypot(y - p.pos[1] - t * dy),
            s: p.s + t * STEP,
            z: p.z + (q.z - p.z) * t,
            kerb: p.kerb,
        }
    }

    fn on_road(&self, x: f64, y: f64) -> Option<Near> {
        let mut v = Vec::new();
        self.near(x, y, EDGE + 1.0, &mut v);
        v.into_iter().min_by(|a, b| a.d.total_cmp(&b.d))
    }

    /// What is under `(x, y)`.
    pub fn patch(&self, x: f64, y: f64) -> Patch {
        match self.on_road(x, y) {
            Some(n) if n.d <= ROAD_WIDTH / 2.0 => Patch::Asphalt,
            Some(n) if n.kerb && n.d <= EDGE => Patch::Kerb,
            _ => Patch::Grass,
        }
    }

    /// Distance from the road's centreline, m, when within a metre of the kerbs.
    pub fn offset(&self, x: f64, y: f64) -> Option<f64> {
        self.on_road(x, y).map(|n| n.d)
    }

    /// Distance from the road's centreline when within `reach` of it, m.
    pub fn distance_to_road(&self, x: f64, y: f64, reach: f64) -> Option<f64> {
        let mut v = Vec::new();
        self.near(x, y, reach, &mut v);
        v.into_iter().map(|n| n.d).min_by(f64::total_cmp)
    }

    /// Distance from the road's centreline and the road's height there, for the closest road within `reach`.
    pub fn road_near(&self, x: f64, y: f64, reach: f64) -> Option<(f64, f64)> {
        let mut v = Vec::new();
        self.near(x, y, reach, &mut v);
        v.into_iter()
            .min_by(|a, b| a.d.total_cmp(&b.d))
            .map(|n| (n.d, n.z))
    }

    /// Distance along the road of the closest road point within `reach` of `(x, y)`.
    pub fn locate(&self, x: f64, y: f64, reach: f64) -> Option<f64> {
        let mut v = Vec::new();
        self.near(x, y, reach, &mut v);
        v.into_iter()
            .min_by(|a, b| a.d.total_cmp(&b.d))
            .map(|n| n.s)
    }

    /// Height of the ground at `(x, y)`, m.
    pub fn height(&self, x: f64, y: f64) -> f64 {
        let mut v = Vec::new();
        self.near(x, y, EDGE + SPREAD, &mut v);
        self.blend(x, y, &v)
    }

    fn blend(&self, x: f64, y: f64, near: &[Near]) -> f64 {
        if let Some(n) = near
            .iter()
            .filter(|n| n.d <= EDGE)
            .min_by(|a, b| a.d.total_cmp(&b.d))
        {
            return n.z;
        }
        let land = self.land(x, y);
        let (mut num, mut den) = (W_GROUND * land, W_GROUND);
        for n in near {
            let beyond = (n.d - EDGE).max(1e-6);
            let fade = (1.0 - beyond / SPREAD).max(0.0);
            let w = fade * fade / (beyond * beyond);
            num += w * n.z;
            den += w;
        }
        num / den
    }

    /// Height and upward unit normal `[nx, ny, nz]` at `(x, y)`, the normal from central differences.
    pub fn height_normal(&self, x: f64, y: f64) -> (f64, [f64; 3]) {
        const E: f64 = 0.05;
        // The road near a point barely changes over 5 cm, so find it once and reuse it for the differences.
        let mut v = Vec::new();
        self.near(x, y, EDGE + SPREAD + 0.1, &mut v);
        let at = |px: f64, py: f64| {
            let n: Vec<Near> = v
                .iter()
                .map(|n| {
                    // Re-measure the distance to the same stretch: project onto its closest sample pair.
                    let k = ((n.s / STEP).floor() as u64).saturating_sub(self.first) as usize;
                    let k = k.min(self.pts.len().saturating_sub(2));
                    let mut best = self.project(k, px, py);
                    for i in [k.saturating_sub(1), k + 1] {
                        if i + 1 < self.pts.len() {
                            let c = self.project(i, px, py);
                            if c.d < best.d {
                                best = c;
                            }
                        }
                    }
                    best
                })
                .collect();
            self.blend(px, py, &n)
        };
        let h = at(x, y);
        let dx = (at(x + E, y) - at(x - E, y)) / (2.0 * E);
        let dy = (at(x, y + E) - at(x, y - E)) / (2.0 * E);
        let len = (dx * dx + dy * dy + 1.0).sqrt();
        (h, [-dx / len, -dy / len, 1.0 / len])
    }
}

fn wrap(mut a: f64) -> f64 {
    while a > std::f64::consts::PI {
        a -= std::f64::consts::TAU;
    }
    while a < -std::f64::consts::PI {
        a += std::f64::consts::TAU;
    }
    a
}

/// Quintic smoothstep: continuous slope and curvature, so the road's curvature has no jumps.
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn hash(seed: u64, a: i64, b: i64) -> u64 {
    let mut h = seed
        ^ (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^ (h >> 33)
}

/// Lattice value in -1..1.
fn lattice(seed: u64, a: i64, b: i64) -> f64 {
    (hash(seed, a, b) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// Smooth 1D value noise in -1..1.
pub fn noise1(seed: u64, t: f64) -> f64 {
    let i = t.floor();
    let f = smooth(t - i);
    let (a, b) = (lattice(seed, i as i64, 0), lattice(seed, i as i64 + 1, 0));
    a + (b - a) * f
}

/// Smooth 2D value noise in -1..1.
pub fn noise2(seed: u64, x: f64, y: f64) -> f64 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(x - ix), smooth(y - iy));
    let (ix, iy) = (ix as i64, iy as i64);
    let v00 = lattice(seed, ix, iy);
    let v10 = lattice(seed, ix + 1, iy);
    let v01 = lattice(seed, ix, iy + 1);
    let v11 = lattice(seed, ix + 1, iy + 1);
    let a = v00 + (v10 - v00) * fx;
    let b = v01 + (v11 - v01) * fx;
    a + (b - a) * fy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_world_however_it_is_streamed() {
        let mut a = Endless::new(7);
        a.ensure(20_000.0);
        let mut b = Endless::new(7);
        for s in (0..20_000).step_by(700) {
            b.ensure(s as f64);
            b.trim(s as f64 - 1500.0);
        }
        b.ensure(20_000.0);
        let pa = a.at(19_000.0).unwrap();
        let pb = b.at(19_000.0).unwrap();
        assert_eq!(pa, pb);
        let (x, y) = (pa.pos[0] + 30.0, pa.pos[1] - 12.0);
        assert_eq!(a.height(x, y), b.height(x, y));
        assert_ne!(Endless::new(8).at(400.0), Endless::new(7).at(400.0));
    }

    #[test]
    fn road_moves_forward_turns_gently_and_climbs_within_limits() {
        for seed in [1, 2, 3, 99, 12345] {
            let mut e = Endless::new(seed);
            e.ensure(40_000.0);
            let pts: Vec<RoadPoint> = e.road().iter().copied().collect();
            let mut biomes = std::collections::HashSet::new();
            for w in pts.windows(3) {
                assert!(w[1].pos[0] > w[0].pos[0], "x must increase along the road");
                let tightest = e
                    .biomes(w[1].pos[0])
                    .iter()
                    .map(|(b, _)| b.min_radius())
                    .fold(f64::MAX, f64::min);
                assert!(
                    w[1].curvature.abs() < 1.0 / tightest,
                    "corner tighter than {tightest} m radius at {}",
                    w[1].s
                );
                let grade = (w[2].z - w[0].z) / (2.0 * STEP);
                assert!(
                    grade.abs() <= MAX_GRADE + 1e-6,
                    "grade {grade} at {}",
                    w[1].s
                );
                let vc = (w[2].z - 2.0 * w[1].z + w[0].z) / (STEP * STEP);
                assert!(vc.abs() < 0.004, "crest too sharp at {}", w[1].s);
                biomes.insert(e.biome(w[1].pos[0]) as u8);
            }
            assert!(
                biomes.len() >= 3,
                "seed {seed}: the land should change ({biomes:?})"
            );
        }
    }

    #[test]
    fn ground_is_the_road_on_the_road_and_continuous_off_it() {
        let mut e = Endless::new(42);
        e.ensure(6_000.0);
        for s in (100..5_900).step_by(37) {
            let p = e.at(s as f64).unwrap();
            let left = [-p.dir[1], p.dir[0]];
            assert_eq!(e.patch(p.pos[0], p.pos[1]), Patch::Asphalt);
            assert!((e.height(p.pos[0], p.pos[1]) - p.z).abs() < 0.05);
            // Walk out sideways: no cliffs (steps over 0.6 m per half metre) between the road and the land.
            let mut last = p.z;
            for k in 1..200 {
                let o = k as f64 * 0.5;
                let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
                let h = e.height(x, y);
                assert!(
                    (h - last).abs() < 0.6,
                    "step of {} m at s {s}, {o} m out ({:?})",
                    h - last,
                    e.biomes(x)
                );
                last = h;
            }
            let (_, n) = e.height_normal(p.pos[0], p.pos[1]);
            assert!(n[2] > 0.99, "road should be level across and gently sloped");
        }
    }

    #[test]
    fn trimming_keeps_memory_flat() {
        let mut e = Endless::new(5);
        for s in (0..200_000).step_by(1000) {
            e.ensure(s as f64 + 1500.0);
            e.trim(s as f64 - 2000.0);
        }
        assert!(e.road().len() < 3000, "{} points kept", e.road().len());
    }
}

#[cfg(test)]
mod biome_tests {
    use super::*;

    /// Every biome turns up, and the ghats and passes are the twisty, climbing roads they should be.
    #[test]
    fn new_biomes_appear_and_have_their_character() {
        let mut seen = [0usize; 7];
        let mut tightest = [f64::MAX; 7];
        let mut climb = [0.0f64; 7];
        for seed in [1u64, 2, 3, 4, 5, 6] {
            let mut e = Endless::new(seed);
            e.ensure(60_000.0);
            let pts: Vec<RoadPoint> = e.road().iter().copied().collect();
            for w in pts.windows(2) {
                let b = e.biome(w[0].pos[0]) as usize;
                seen[b] += 1;
                if w[0].curvature.abs() > 1e-9 {
                    tightest[b] = tightest[b].min(1.0 / w[0].curvature.abs());
                }
                climb[b] += (w[1].z - w[0].z).abs();
            }
        }
        for (i, b) in Biome::ALL.iter().enumerate() {
            eprintln!(
                "{:>14}: {:6} pts, tightest {:5.0} m, climb {:4.1} m/km",
                b.name(),
                seen[i],
                tightest[i],
                climb[i] / (seen[i].max(1) as f64 * STEP) * 1000.0
            );
            assert!(seen[i] > 0, "{} never appears", b.name());
        }
        let per_km = |b: Biome| climb[b as usize] / (seen[b as usize] as f64 * STEP) * 1000.0;
        assert!(per_km(Biome::Ghat) > 1.5 * per_km(Biome::Meadow));
        assert!(
            tightest[Biome::Ghat as usize] < 50.0,
            "ghats need hairpin-ish bends"
        );
    }

    /// Off the road there are no sheer cliffs, for several seeds. Alpine banks already reach about 55 degrees
    /// where the road cuts deep; the rock cuttings of passes and canyons may go to about 63 degrees (rise/run 2).
    #[test]
    fn no_cliffs_beside_the_road_anywhere() {
        let mut worst = [0.0f64; 7];
        for seed in [1u64, 2, 3, 4] {
            let mut e = Endless::new(seed);
            e.ensure(30_000.0);
            for s in (300..29_500).step_by(211) {
                let p = e.at(s as f64).unwrap();
                for side in [-1.0, 1.0] {
                    let left = [-p.dir[1] * side, p.dir[0] * side];
                    let mut last = p.z;
                    for k in 1..120 {
                        let o = k as f64 * 0.5;
                        let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
                        let h = e.height(x, y);
                        let b = e.biome(x) as usize;
                        worst[b] = worst[b].max((h - last).abs() / 0.5);
                        last = h;
                    }
                }
            }
        }
        eprintln!("steepest bank per biome (rise/run): {worst:.2?}");
        for b in Biome::ALL {
            let limit = if matches!(b, Biome::Pass | Biome::Canyon) {
                2.0
            } else {
                1.45
            };
            assert!(
                worst[b as usize] <= limit,
                "{}: {:.2}",
                b.name(),
                worst[b as usize]
            );
        }
    }
}
