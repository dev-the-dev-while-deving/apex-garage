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
        let (height, n) = self.terrain.height_normal(x, y);
        GroundHit {
            height,
            normal: DVec3::new(n[0], n[1], n[2]),
            surface: track_surface(self.terrain.patch(x, y)),
        }
    }

    fn sample_at(&self, x: f64, y: f64, z: f64) -> GroundHit {
        let (height, n) = self.terrain.height_normal_at(x, y, z);
        GroundHit {
            height,
            normal: DVec3::new(n[0], n[1], n[2]),
            surface: track_surface(self.terrain.patch_at(x, y, z)),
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
        let (patch, kind) = e.surface(x, y);
        let surface = match patch {
            apex_spec::Patch::Asphalt => match kind {
                apex_spec::RoadKind::Gravel => Surface::GRAVEL_ROAD,
                apex_spec::RoadKind::Cobbles => Surface::COBBLES,
                _ => Surface::ASPHALT,
            },
            apex_spec::Patch::Kerb => Surface::KERB,
            apex_spec::Patch::Grass
                if matches!(
                    e.biome(x, y),
                    apex_spec::Biome::Desert | apex_spec::Biome::Canyon | apex_spec::Biome::Dunes
                ) =>
            {
                Surface::SAND
            }
            // Hard salt crust grips like a kerb; lava fields are loose cinder.
            apex_spec::Patch::Grass if e.biome(x, y) == apex_spec::Biome::SaltFlat => Surface::KERB,
            apex_spec::Patch::Grass if e.biome(x, y) == apex_spec::Biome::Volcanic => {
                Surface::GRAVEL
            }
            // The city's verges are paved.
            apex_spec::Patch::Grass if e.biome(x, y) == apex_spec::Biome::City => Surface::KERB,
            apex_spec::Patch::Grass | apex_spec::Patch::Gravel => Surface::GRASS,
        };
        let (height, n) = e.height_normal(x, y);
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
        let mut cache = self.walls.lock().unwrap_or_else(|p| p.into_inner());
        let cache = &mut *cache;
        let tunnels = std::cell::RefCell::new(&mut cache.tunnels);
        let near = |s: f64| {
            let c = (s / TUNNEL_STRETCH).floor() as i64;
            let mut t = tunnels.borrow_mut();
            if t.len() > 32 {
                t.retain(|&k, _| (k - c).abs() < 8);
            }
            t.entry(c)
                .or_insert_with(|| {
                    let a = c as f64 * TUNNEL_STRETCH;
                    apex_spec::tunnel::tunnels(&e, a - 20.0, a + TUNNEL_STRETCH + 20.0)
                })
                .clone()
        };
        let lots_cache = &mut cache.lots;
        let mut lots = |k: u64| {
            if lots_cache.len() > 24 {
                lots_cache.retain(|&j, _| j.abs_diff(k) < 6);
            }
            if let Some(l) = lots_cache.get(&k) {
                return l.clone();
            }
            // Only once the chunk (and the road past it, where its places are decided) is generated.
            match apex_spec::city::chunk_points(&e, k) {
                Some(pts) => {
                    let l = apex_spec::city::endless_lots(&e, k, &pts);
                    lots_cache.insert(k, l.clone());
                    l
                }
                None => Vec::new(),
            }
        };
        apex_spec::city::wall(&e, x, y, z, &near, &mut lots)
            .map(|(d, n)| (d, DVec3::new(n[0], n[1], 0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
