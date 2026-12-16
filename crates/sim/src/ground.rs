//! What vehicles drive on. Implement [`Ground`] for tracks, heightfields or meshes.

use glam::DVec3;

/// Surface properties. Grip and rolling resistance multiply the tyre's own values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub grip: f64,
    pub rolling: f64,
}

impl Surface {
    pub const ASPHALT: Surface = Surface {
        grip: 1.0,
        rolling: 1.0,
    };
    pub const WET_ASPHALT: Surface = Surface {
        grip: 0.7,
        rolling: 1.1,
    };
    pub const GRASS: Surface = Surface {
        grip: 0.45,
        rolling: 4.0,
    };
    pub const GRAVEL: Surface = Surface {
        grip: 0.6,
        rolling: 6.0,
    };
}

/// The ground under a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundHit {
    pub height: f64,
    /// Unit normal, pointing up out of the ground.
    pub normal: DVec3,
    pub surface: Surface,
}

/// Open water over the ground (a river, a lake): where its surface is and how it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterHit {
    /// Height of the water's surface, m.
    pub level: f64,
    /// The current, m/s (horizontal).
    pub flow: DVec3,
}

/// A drivable surface, sampled by horizontal position.
pub trait Ground: Send + Sync {
    fn sample(&self, x: f64, y: f64) -> GroundHit;

    /// The ground under `(x, y)` for something at height `z`. Differs from [`Ground::sample`] only where one
    /// road passes over another: a wheel on the bridge finds the bridge, a wheel below finds the road beneath.
    fn sample_at(&self, x: f64, y: f64, _z: f64) -> GroundHit {
        self.sample(x, y)
    }

    /// Ground height at `(x, y)` under something at height `z`. Override to skip surface classification and
    /// finite-difference normals when only height is needed.
    fn height_at(&self, x: f64, y: f64, z: f64) -> f64 {
        self.sample_at(x, y, z).height
    }

    /// Ground height and upward unit normal at `(x, y)` under something at height `z`. Override to skip
    /// surface classification when the surface is unused.
    fn height_normal_at(&self, x: f64, y: f64, z: f64) -> (f64, DVec3) {
        let hit = self.sample_at(x, y, z);
        (hit.height, hit.normal)
    }

    /// Constant height if the entire ground is a flat horizontal plane.
    fn flat_height(&self) -> Option<f64> {
        None
    }

    /// Upper bound on road grade (rise over run) while on paved road, if bounded.
    fn max_on_road_grade(&self) -> Option<f64> {
        None
    }

    /// Barriers: how far a point at height `z` is through one, m, and the horizontal unit direction back out.
    /// `None` where there is no barrier.
    fn wall(&self, _x: f64, _y: f64, _z: f64) -> Option<(f64, DVec3)> {
        None
    }

    /// Deepest barrier hit among `points` at height `z`: returns `(index, depth, normal)`.
    fn wall_deepest(&self, points: &[(f64, f64)], z: f64) -> Option<(usize, f64, DVec3)> {
        let mut deepest: Option<(usize, f64, DVec3)> = None;
        for (i, &(x, y)) in points.iter().enumerate() {
            if let Some((depth, n)) = self.wall(x, y, z) {
                if deepest.is_none_or(|(_, d, _)| depth > d) {
                    deepest = Some((i, depth, n));
                }
            }
        }
        deepest
    }

    /// Open water standing over the ground at `(x, y)`, if any. None by default (no rivers or lakes).
    fn water(&self, _x: f64, _y: f64) -> Option<WaterHit> {
        None
    }

    /// How much rain water stands at `(x, y)` against the road's average (1): more in puddles, less on the crown
    /// between them. The renderer paints the same puddles (see [`apex_spec::puddles`]).
    fn pool(&self, x: f64, y: f64) -> f64 {
        apex_spec::puddles::pool(x, y)
    }
}

/// An infinite flat plane.
#[derive(Clone, Copy, Debug)]
pub struct FlatGround {
    pub height: f64,
    pub surface: Surface,
}

impl Default for FlatGround {
    fn default() -> Self {
        Self {
            height: 0.0,
            surface: Surface::ASPHALT,
        }
    }
}

impl Ground for FlatGround {
    fn sample(&self, _x: f64, _y: f64) -> GroundHit {
        GroundHit {
            height: self.height,
            normal: DVec3::Z,
            surface: self.surface,
        }
    }

    fn height_at(&self, _x: f64, _y: f64, _z: f64) -> f64 {
        self.height
    }

    fn height_normal_at(&self, _x: f64, _y: f64, _z: f64) -> (f64, DVec3) {
        (self.height, DVec3::Z)
    }

    fn flat_height(&self) -> Option<f64> {
        Some(self.height)
    }

    fn max_on_road_grade(&self) -> Option<f64> {
        Some(0.0)
    }
}

/// Ground defined by a height function and a surface function. Normals come from finite differences.
pub struct HeightFnGround<H, S> {
    pub height: H,
    pub surface: S,
}

impl<H, S> Ground for HeightFnGround<H, S>
where
    H: Fn(f64, f64) -> f64 + Send + Sync,
    S: Fn(f64, f64) -> Surface + Send + Sync,
{
    fn sample(&self, x: f64, y: f64) -> GroundHit {
        let (height, normal) = self.height_normal_at(x, y, 0.0);
        GroundHit {
            height,
            normal,
            surface: (self.surface)(x, y),
        }
    }

    fn height_at(&self, x: f64, y: f64, _z: f64) -> f64 {
        (self.height)(x, y)
    }

    fn height_normal_at(&self, x: f64, y: f64, _z: f64) -> (f64, DVec3) {
        const E: f64 = 0.05;
        let h = (self.height)(x, y);
        let dx = ((self.height)(x + E, y) - (self.height)(x - E, y)) / (2.0 * E);
        let dy = ((self.height)(x, y + E) - (self.height)(x, y - E)) / (2.0 * E);
        (h, DVec3::new(-dx, -dy, 1.0).normalize())
    }
}

impl Surface {
    pub const KERB: Surface = Surface {
        grip: 0.95,
        rolling: 1.5,
    };
    /// A packed gravel road. Estimated: between loose gravel traps and asphalt, as rally stages on hard gravel.
    pub const GRAVEL_ROAD: Surface = Surface {
        grip: 0.75,
        rolling: 2.5,
    };
    /// Stone setts. Estimated: a little less grip and a little more drag than asphalt.
    pub const COBBLES: Surface = Surface {
        grip: 0.88,
        rolling: 1.6,
    };
}

/// Ground laid out from a track file: asphalt on the track, kerbs on the outside of corners, grass elsewhere,
/// and the track's hills (see [`apex_spec::Terrain`]).
pub struct TrackGround {
    terrain: apex_spec::Terrain,
    max_grade: f64,
}

/// Corners tighter than this radius (m) get kerbs.
pub const KERB_RADIUS: f64 = apex_spec::KERB_RADIUS;

impl TrackGround {
    pub fn new(track: &apex_spec::Track) -> Self {
        let terrain = apex_spec::Terrain::new(track);
        let max_grade = if terrain.is_hilly() {
            let pts = track.centreline(2.0);
            let n = pts.len();
            let mut g = 0.0f64;
            for i in 0..n {
                let (p, q) = (pts[i], pts[(i + 1) % n]);
                let len = (q.pos[0] - p.pos[0]).hypot(q.pos[1] - p.pos[1]);
                if len > 1e-6 {
                    g = g.max((q.z - p.z).abs() / len);
                }
            }
            g
        } else {
            0.0
        };
        Self { terrain, max_grade }
    }

    pub fn terrain(&self) -> &apex_spec::Terrain {
        &self.terrain
    }
}

fn track_surface(p: apex_spec::Patch) -> Surface {
    match p {
        apex_spec::Patch::Asphalt => Surface::ASPHALT,
        apex_spec::Patch::Kerb => Surface::KERB,
        apex_spec::Patch::Grass => Surface::GRASS,
        apex_spec::Patch::Gravel => Surface::GRAVEL,
    }
}

impl Ground for TrackGround {
    fn sample(&self, x: f64, y: f64) -> GroundHit {
        let (height, n, patch) = self.terrain.sample(x, y);
        GroundHit {
            height,
            normal: DVec3::new(n[0], n[1], n[2]),
            surface: track_surface(patch),
        }
    }

    fn sample_at(&self, x: f64, y: f64, z: f64) -> GroundHit {
        let (height, n, patch) = self.terrain.sample_at(x, y, z);
        GroundHit {
            height,
            normal: DVec3::new(n[0], n[1], n[2]),
            surface: track_surface(patch),
        }
    }

    fn height_at(&self, x: f64, y: f64, z: f64) -> f64 {
        self.terrain.height_at(x, y, z)
    }

    fn height_normal_at(&self, x: f64, y: f64, z: f64) -> (f64, DVec3) {
        let (height, n) = self.terrain.height_normal_at(x, y, z);
        (height, DVec3::new(n[0], n[1], n[2]))
    }

    fn flat_height(&self) -> Option<f64> {
        (!self.terrain.is_hilly()).then_some(0.0)
    }

    fn max_on_road_grade(&self) -> Option<f64> {
        Some(self.max_grade)
    }

    fn wall(&self, x: f64, y: f64, z: f64) -> Option<(f64, DVec3)> {
        self.terrain
            .wall(x, y, z)
            .map(|(d, n)| (d, DVec3::new(n[0], n[1], 0.0)))
    }
}

impl Surface {
    /// Loose sand off the road in the desert. Estimated: between gravel's grip and a soft surface's drag.
    pub const SAND: Surface = Surface {
        grip: 0.5,
        rolling: 8.0,
    };
}

/// Ground for Endless mode: a seeded road and land generated as the car drives (see [`apex_spec::Endless`]).
/// The session extends the road ahead of the car between steps through [`EndlessGround::road`].
pub struct EndlessGround {
    road: std::sync::Arc<std::sync::RwLock<apex_spec::Endless>>,
    /// City buildings by road chunk and tunnels by stretch of road, worked out once each (slow to find).
    walls: std::sync::Mutex<WallCache>,
}

#[derive(Default)]
struct WallCache {
    lots: std::collections::HashMap<u64, Vec<apex_spec::city::Lot>>,
    tunnels: std::collections::HashMap<i64, Vec<(f64, f64)>>,
}

impl WallCache {
    fn tunnels(&mut self, e: &apex_spec::Endless, s: f64) -> &[(f64, f64)] {
        let c = (s / TUNNEL_STRETCH).floor() as i64;
        if self.tunnels.len() > 32 {
            self.tunnels.retain(|&k, _| (k - c).abs() < 8);
        }
        self.tunnels
            .entry(c)
            .or_insert_with(|| {
                let a = c as f64 * TUNNEL_STRETCH;
                apex_spec::tunnel::tunnels(e, a - 20.0, a + TUNNEL_STRETCH + 20.0)
            })
            .as_slice()
    }

    fn lots(&mut self, e: &apex_spec::Endless, k: u64) -> &[apex_spec::city::Lot] {
        if self.lots.len() > 24 {
            self.lots.retain(|&j, _| j.abs_diff(k) < 6);
        }
        match self.lots.entry(k) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut().as_slice(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                // Only once the chunk (and the road past it, where its places are decided) is generated.
                let Some(pts) = apex_spec::city::chunk_points(e, k) else {
                    return &[];
                };
                let l = apex_spec::city::endless_lots(e, k, &pts);
                entry.insert(l).as_slice()
            }
        }
    }
}

/// Stretch of road whose tunnels are looked up together, m.
const TUNNEL_STRETCH: f64 = 500.0;

impl EndlessGround {
    pub fn new(road: std::sync::Arc<std::sync::RwLock<apex_spec::Endless>>) -> Self {
        Self {
            road,
            walls: Default::default(),
        }
    }

    pub fn road(&self) -> &std::sync::Arc<std::sync::RwLock<apex_spec::Endless>> {
        &self.road
    }
}

impl Ground for EndlessGround {
    fn sample(&self, x: f64, y: f64) -> GroundHit {
        let e = self.road.read().unwrap_or_else(|p| p.into_inner());
        let (height, n, patch, kind) = e.sample(x, y);
        let surface = match patch {
            apex_spec::Patch::Asphalt => match kind {
                apex_spec::RoadKind::Gravel => Surface::GRAVEL_ROAD,
                apex_spec::RoadKind::Cobbles => Surface::COBBLES,
                _ => Surface::ASPHALT,
            },
            apex_spec::Patch::Kerb => Surface::KERB,
            apex_spec::Patch::Grass => match e.biome(x, y) {
                apex_spec::Biome::Desert | apex_spec::Biome::Canyon | apex_spec::Biome::Dunes => {
                    Surface::SAND
                }
                // Hard salt crust grips like a kerb; lava fields are loose cinder.
                apex_spec::Biome::SaltFlat => Surface::KERB,
                apex_spec::Biome::Volcanic => Surface::GRAVEL,
                // The city's verges are paved.
                apex_spec::Biome::City => Surface::KERB,
                _ => Surface::GRASS,
            },
            apex_spec::Patch::Gravel => Surface::GRASS,
        };
        GroundHit {
            height,
            normal: DVec3::new(n[0], n[1], n[2]),
            surface,
        }
    }

    /// Under a bridge, the land beneath it (see [`apex_spec::Endless::height_normal_at`]).
    fn sample_at(&self, x: f64, y: f64, z: f64) -> GroundHit {
        let mut hit = self.sample(x, y);
        // Only something well below the surface here can be under a bridge (rare: the usual sample stands).
        if hit.height > z + apex_spec::endless::UNDER_DECK {
            let e = self.road.read().unwrap_or_else(|p| p.into_inner());
            let (height, n) = e.height_normal_at(x, y, z);
            if height < hit.height - apex_spec::endless::UNDER_DECK {
                hit.height = height;
                hit.normal = DVec3::new(n[0], n[1], n[2]);
                hit.surface = Surface::GRASS;
            }
        }
        hit
    }

    fn height_at(&self, x: f64, y: f64, z: f64) -> f64 {
        let e = self.road.read().unwrap_or_else(|p| p.into_inner());
        let h = e.height(x, y);
        if h > z + apex_spec::endless::UNDER_DECK {
            let (under_h, _) = e.height_normal_at(x, y, z);
            if under_h < h - apex_spec::endless::UNDER_DECK {
                return under_h;
            }
        }
        h
    }

    fn height_normal_at(&self, x: f64, y: f64, z: f64) -> (f64, DVec3) {
        let e = self.road.read().unwrap_or_else(|p| p.into_inner());
        let (mut height, mut n) = e.height_normal(x, y);
        if height > z + apex_spec::endless::UNDER_DECK {
            let (under_h, under_n) = e.height_normal_at(x, y, z);
            if under_h < height - apex_spec::endless::UNDER_DECK {
                height = under_h;
                n = under_n;
            }
        }
        (height, DVec3::new(n[0], n[1], n[2]))
    }

    fn max_on_road_grade(&self) -> Option<f64> {
        Some(apex_spec::endless::MAX_GRADE)
    }

    /// The rivers and lakes the renderer draws, with the current their waves run with.
    fn water(&self, x: f64, y: f64) -> Option<WaterHit> {
        let e = self.road.read().unwrap_or_else(|p| p.into_inner());
        let level = e.water(x, y)?;
        let [fx, fy] = e.water_flow(x, y);
        Some(WaterHit {
            level,
            flow: DVec3::new(fx, fy, 0.0),
        })
    }

    /// The city's buildings and the tunnels' walkways (the same ones the renderer draws).
    fn wall(&self, x: f64, y: f64, z: f64) -> Option<(f64, DVec3)> {
        let e = self.road.read().unwrap_or_else(|p| p.into_inner());
        let mut near = |s: f64, f: apex_spec::city::TunnelVisitor<'_>| {
            let mut cache = self.walls.lock().unwrap_or_else(|p| p.into_inner());
            f(cache.tunnels(&e, s));
        };
        let mut lots = |k: u64, f: apex_spec::city::LotVisitor<'_>| {
            let mut cache = self.walls.lock().unwrap_or_else(|p| p.into_inner());
            f(cache.lots(&e, k));
        };
        apex_spec::city::wall(&e, x, y, z, &mut near, &mut lots)
            .map(|(d, n)| (d, DVec3::new(n[0], n[1], 0.0)))
    }

    fn wall_deepest(&self, points: &[(f64, f64)], z: f64) -> Option<(usize, f64, DVec3)> {
        let e = self.road.read().unwrap_or_else(|p| p.into_inner());
        let mut cache: Option<std::sync::MutexGuard<'_, WallCache>> = None;
        let mut deepest: Option<(usize, f64, DVec3)> = None;
        // Only near a junction's island is it worth asking about one.
        let gores = e
            .gores()
            .any(|g| points.iter().any(|&(x, y)| g.near(x, y, 2.0)));
        e.locate_many_on(points, 45.0, |idx, s, line| {
            let (x, y) = points[idx];
            let Some(p) = e.line_at(line, s) else {
                return;
            };
            // Tunnels and buildings stand only by the road being driven (as in `apex_spec::city::wall_at`).
            let main = line == 0;
            let left = [-p.dir[1], p.dir[0]];
            let d = (x - p.pos[0]) * left[0] + (y - p.pos[1]) * left[1];
            let tunnel_hit = apex_spec::tunnel::wall_depth(d).filter(|_| main);
            let check_lots =
                main && d.abs() > apex_spec::endless::ROAD_WIDTH / 2.0 + apex_spec::city::PAVE;
            let mut best: Option<(f64, [f64; 2])> = if gores {
                apex_spec::city::gore_wall(&e, x, y, z)
            } else {
                None
            };
            if let Some((depth, side)) = tunnel_hit {
                let cache = cache
                    .get_or_insert_with(|| self.walls.lock().unwrap_or_else(|p| p.into_inner()));
                if apex_spec::tunnel::inside(cache.tunnels(&e, s), s, 0.0) {
                    best = Some((depth, [-left[0] * side, -left[1] * side]));
                }
            }
            // A bridge's parapets (drawn at EDGE + 0.3, 0.35 m thick), so the car cannot drive off into the river.
            // They stand on the deck: a car down in the river below meets none (they used to shove it in under the
            // deck).
            let inner = apex_spec::endless::EDGE + 0.15;
            let at_deck = z < p.z + 1.5 && z > p.z - apex_spec::endless::UNDER_DECK;
            if d.abs() > inner && d.abs() < inner + 2.0 && at_deck && e.bridge(&p) {
                let depth = d.abs() - inner;
                let side = d.signum();
                if best.is_none_or(|(b, _)| depth > b) {
                    best = Some((depth, [-left[0] * side, -left[1] * side]));
                }
            }
            if check_lots {
                let cache = cache
                    .get_or_insert_with(|| self.walls.lock().unwrap_or_else(|p| p.into_inner()));
                let k = (s / apex_spec::endless::STEP) as u64 / apex_spec::city::CHUNK as u64;
                for kk in k.saturating_sub(1)..=k + 1 {
                    for l in cache.lots(&e, kk) {
                        if let Some((depth, n)) = l.inside(x, y, z) {
                            if best.is_none_or(|(b, _)| depth > b) {
                                best = Some((depth, n));
                            }
                        }
                    }
                }
            }
            if let Some((depth, n)) = best {
                if deepest.is_none_or(|(_, bd, _)| depth > bd) {
                    deepest = Some((idx, depth, DVec3::new(n[0], n[1], 0.0)));
                }
            }
        });
        deepest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct CountingAlloc;

    thread_local! {
        static COUNTING: Cell<bool> = const { Cell::new(false) };
        static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
    }

    unsafe impl GlobalAlloc for CountingAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            COUNTING.with(|c| {
                if c.get() {
                    ALLOC_COUNT.with(|n| n.set(n.get() + 1));
                }
            });
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            COUNTING.with(|c| {
                if c.get() {
                    ALLOC_COUNT.with(|n| n.set(n.get() + 1));
                }
            });
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }

    #[global_allocator]
    static GLOBAL: CountingAlloc = CountingAlloc;

    fn count_allocs<F: FnOnce()>(f: F) -> usize {
        ALLOC_COUNT.with(|n| n.set(0));
        COUNTING.with(|c| c.set(true));
        f();
        COUNTING.with(|c| c.set(false));
        ALLOC_COUNT.with(|n| n.get())
    }

    #[test]
    fn endless_ground_has_city_walls_beside_the_street() {
        let mut road = apex_spec::Endless::new(2024);
        road.ensure(6_000.0);
        let road = std::sync::Arc::new(std::sync::RwLock::new(road));
        let g = EndlessGround::new(road.clone());
        let e = road.read().unwrap();
        let (mut hits, mut s) = (0, 2400.0);
        while s < 4800.0 {
            let p = e.at(s).unwrap();
            let left = [-p.dir[1], p.dir[0]];
            if e.biome(p.pos[0], p.pos[1]) == apex_spec::Biome::City {
                let (x, y) = (p.pos[0] + left[0] * 13.0, p.pos[1] + left[1] * 13.0);
                if let Some((depth, n)) = g.wall(x, y, p.z + 0.5) {
                    assert!(depth > 0.0 && n.z == 0.0);
                    hits += 1;
                }
                assert!(g.wall(p.pos[0], p.pos[1], p.z + 0.5).is_none());
            }
            s += 20.0;
        }
        assert!(hits > 20, "{hits} walls");
    }

    #[test]
    fn wall_deepest_matches_individual_wall_calls() {
        let (road, tunnels) = [2024u64, 1, 2, 3]
            .into_iter()
            .find_map(|seed| {
                let mut road = apex_spec::Endless::new(seed);
                road.ensure(35_000.0);
                let tunnels = apex_spec::tunnel::tunnels(&road, 0.0, 34_000.0);
                (!tunnels.is_empty()).then_some((road, tunnels))
            })
            .expect("expected tunnels for at least one test seed");
        let road = std::sync::Arc::new(std::sync::RwLock::new(road));
        let g = EndlessGround::new(road.clone());

        let mut samples_s: Vec<f64> = Vec::new();
        // Straight meadow, city streets, tunnels, and hairpin legs.
        samples_s.extend((400..1_200).step_by(80).map(|s| s as f64));
        samples_s.extend((2_400..4_800).step_by(40).map(|s| s as f64));
        for &(a, b) in &tunnels {
            samples_s.push((a + b) * 0.5);
            samples_s.push(a + 5.0);
        }
        {
            let e = road.read().unwrap();
            for s in (5_000..19_000).step_by(20) {
                if let Some(p) = e.at(s as f64) {
                    if p.hairpin {
                        samples_s.push(s as f64);
                    }
                }
            }
        }

        let mut total_hits = 0usize;
        for s in samples_s {
            let p = road.read().unwrap().at(s).unwrap();
            let u = p.dir;
            let left = [-u[1], u[0]];
            for &lat in &[0.0, 4.8, 12.5, -5.2, -13.0] {
                let cx = p.pos[0] + left[0] * lat;
                let cy = p.pos[1] + left[1] * lat;
                let pts = [
                    (
                        cx + u[0] * 2.2 + left[0] * 0.9,
                        cy + u[1] * 2.2 + left[1] * 0.9,
                    ),
                    (
                        cx + u[0] * 2.2 - left[0] * 0.9,
                        cy + u[1] * 2.2 - left[1] * 0.9,
                    ),
                    (
                        cx - u[0] * 2.2 + left[0] * 0.9,
                        cy - u[1] * 2.2 + left[1] * 0.9,
                    ),
                    (
                        cx - u[0] * 2.2 - left[0] * 0.9,
                        cy - u[1] * 2.2 - left[1] * 0.9,
                    ),
                    (cx + u[0] * 2.2, cy + u[1] * 2.2),
                    (cx - u[0] * 2.2, cy - u[1] * 2.2),
                ];
                let z = p.z + 0.5;
                let got = g.wall_deepest(&pts, z);
                let mut expected: Option<(usize, f64, DVec3)> = None;
                for (i, &(x, y)) in pts.iter().enumerate() {
                    if let Some((depth, n)) = g.wall(x, y, z) {
                        if expected.is_none_or(|(_, d, _)| depth > d) {
                            expected = Some((i, depth, n));
                        }
                    }
                }
                if got.is_some() {
                    total_hits += 1;
                }
                match (got, expected) {
                    (Some((gi, gd, gn)), Some((ei, ed, en))) => {
                        assert_eq!(gi, ei, "index mismatch at s={s} lat={lat}");
                        assert!((gd - ed).abs() < 1e-6, "depth mismatch at s={s} lat={lat}");
                        assert!(
                            (gn - en).length() < 1e-6,
                            "normal mismatch at s={s} lat={lat}"
                        );
                    }
                    (None, None) => {}
                    (a, b) => panic!("wall_deepest mismatch at s={s} lat={lat}: {a:?} vs {b:?}"),
                }
            }
        }
        assert!(
            total_hits > 20,
            "expected wall hits across test coordinates"
        );
    }

    #[test]
    fn zero_allocations_on_endless_sample_wall_and_substep() {
        let mut road = apex_spec::Endless::new(42);
        road.ensure(5_500.0);
        road.trim(1_500.0);
        let p = road.at(3_000.0).unwrap();
        let left = [-p.dir[1], p.dir[0]];
        let on_road = (p.pos[0], p.pos[1]);
        let off_road = (p.pos[0] + left[0] * 13.0, p.pos[1] + left[1] * 13.0);
        let z = p.z + 0.5;

        let road = std::sync::Arc::new(std::sync::RwLock::new(road));
        let ground = EndlessGround::new(road.clone());

        // Warm caches for both on-road and off-road points.
        let _ = ground.sample(on_road.0, on_road.1);
        let _ = ground.sample(off_road.0, off_road.1);
        let _ = ground.wall(on_road.0, on_road.1, z);
        let _ = ground.wall(off_road.0, off_road.1, z);

        assert_eq!(
            count_allocs(|| {
                let _ = ground.sample(on_road.0, on_road.1);
            }),
            0,
            "EndlessGround::sample on-road allocated"
        );
        assert_eq!(
            count_allocs(|| {
                let _ = ground.sample(off_road.0, off_road.1);
            }),
            0,
            "EndlessGround::sample off-road allocated"
        );
        assert_eq!(
            count_allocs(|| {
                let _ = ground.wall(on_road.0, on_road.1, z);
            }),
            0,
            "warm EndlessGround::wall on-road allocated"
        );
        assert_eq!(
            count_allocs(|| {
                let _ = ground.wall(off_road.0, off_road.1, z);
            }),
            0,
            "warm EndlessGround::wall off-road allocated"
        );

        let pts_on = [on_road; 6];
        let pts_off = [off_road; 6];
        assert_eq!(
            count_allocs(|| {
                let _ = ground.wall_deepest(&pts_on, z);
            }),
            0,
            "warm EndlessGround::wall_deepest on-road allocated"
        );
        assert_eq!(
            count_allocs(|| {
                let _ = ground.wall_deepest(&pts_off, z);
            }),
            0,
            "warm EndlessGround::wall_deepest off-road allocated"
        );

        // World::substep_once on the warm 4,000 m Endless window.
        let spec_text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../vehicles/mx5-nd2.json"
        ))
        .unwrap();
        let spec = apex_spec::parse_vehicle(&spec_text).unwrap();
        let mut world = crate::World::new(Box::new(ground), crate::Environment::default());
        let heading = p.dir[1].atan2(p.dir[0]);
        let id = world
            .add_spec(&spec, crate::Mode::Realistic, p.pos[0], p.pos[1], heading)
            .unwrap();
        world.set_controls(
            id,
            crate::Controls {
                throttle: 0.4,
                ..Default::default()
            },
        );
        // Settle and warm caches.
        for _ in 0..100 {
            world.substep_once();
        }
        assert_eq!(
            count_allocs(|| {
                for _ in 0..100 {
                    world.substep_once();
                }
            }),
            0,
            "World::substep_once allocated on warm EndlessGround"
        );
    }
}
