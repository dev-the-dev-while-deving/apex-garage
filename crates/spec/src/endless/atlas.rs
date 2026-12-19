//! The open world: the endless world's land and roads, laid out by a [`Continent`] instead of grown along one road.
//!
//! In this mode the roads are fixed: the continent's highways and the region's lanes ([`crate::network`]), each
//! given a height profile that is a pure function of the road and the place (the land's broad shape smoothed along
//! it, lifted over water, and eased at each end onto whatever it meets). The roads within [`LOAD_R`] of the car are
//! loaded, refreshed whenever the car crosses into another [`LOAD_CELL`] square, so any copy of the world given the
//! same car position holds the same roads. The road being driven ([`Endless::road`] and its distance numbering) is
//! the one nearest the car; every other loaded road is listed with the town streets ([`Endless::streets`]). The
//! lands come from the continent's map: its biome under each region site, and a city round each of its cities.
//!
//! World coordinates put the first city (where a drive starts) at the origin.

use std::collections::HashMap;

use super::*;
use crate::continent::{Continent, Ground};
use crate::network::{End, Network, Road, RoadId};

/// Roads are loaded for squares of this side, m.
pub const LOAD_CELL: f64 = 2000.0;
/// Every road within this of the middle of the car's square is loaded, m.
pub const LOAD_R: f64 = 6500.0;
/// Heights along a road are worked out every this many metres and smoothed over [`SMOOTH`] either side.
const GRID: f64 = 10.0;
const SMOOTH: i64 = 16;
/// Over this far from each end a road eases onto the height of what it meets, m.
const EASE: f64 = 260.0;
/// A city's lands reach this far from its middle, m (plus a kilometre for the largest).
const CITY_R: f64 = 3200.0;
/// The sea's surface, world m (the land's broad shape sits round 0).
pub(super) const SEA_Z: f64 = -1.0;
/// How far the sea floor lies under the sea's surface well out from the shore, m.
const SEA_DEPTH: f64 = 9.0;
/// The shore is where the continent's height crosses 0; the beach from land to open sea is this wide, m.
const SHORE: f64 = 160.0;
/// How far the coast is bent from the continent's own, at most, m.
const WARP: f64 = 1400.0;

pub(super) struct Atlas {
    pub continent: Continent,
    net: Network,
    /// Continent position of the world's origin.
    pub origin: [f64; 2],
    /// The square whose roads are loaded.
    cell: Option<(i64, i64)>,
    /// Lanes whole, by id, once profiled (highways are cut to the loaded square each time).
    lanes: HashMap<RoadId, Line>,
    /// Which road is being driven, and where the car was when that was decided.
    pub main: Option<RoadId>,
    last: [f64; 2],
}

/// The street number a road is listed under (negative, clear of the town streets' and junctions' numbers).
pub fn street_id(id: RoadId) -> i64 {
    match id {
        RoadId::Highway(k) => -(1 + k as i64),
        RoadId::Lane(i, j) => -(1_000_000 + i as i64 * 1000 + j as i64),
        RoadId::Street(k, n) => -(100_000_000 + k as i64 * 10_000 + n as i64),
    }
}

impl Endless {
    /// The open world: the designed island (the same for every seed; the seed still varies traffic and the small
    /// things), its roads and lands, the drive starting in its first city.
    pub fn world(seed: u64) -> Self {
        let continent = Continent::island();
        let origin = crate::region::home(&continent);
        let mut e = Self::new_bare(seed);
        e.atlas = Some(Box::new(Atlas {
            continent,
            net: Network::new(),
            origin,
            cell: None,
            lanes: HashMap::new(),
            main: None,
            last: [f64::MAX; 2],
        }));
        let start = e.start_heading();
        e.aim(start.0[0], start.0[1]);
        e
    }

    /// Whether this is the open world (else the classic endless road).
    pub fn is_world(&self) -> bool {
        self.atlas.is_some()
    }

    /// The street number of the road being driven, in the open world.
    pub fn main_id(&self) -> Option<i64> {
        self.atlas.as_ref()?.main.map(street_id)
    }

    /// The continent under the open world, and where its origin lies on it.
    pub fn continent(&self) -> Option<(&Continent, [f64; 2])> {
        self.atlas.as_ref().map(|a| (&a.continent, a.origin))
    }

    /// Where a drive starts and which way it faces: just out of the first city on its first highway (the classic
    /// road: 20 m along).
    pub fn start(&self) -> Option<(RoadPoint, f64)> {
        if self.atlas.is_none() {
            let p = self.at(20.0)?;
            return Some((p, p.dir[1].atan2(p.dir[0])));
        }
        let (pos, heading) = self.start_heading();
        Some((self.nearest(pos[0], pos[1], 30.0)?.1, heading))
    }

    fn start_heading(&self) -> ([f64; 2], f64) {
        let a = self.atlas.as_ref().unwrap();
        let c = &a.continent;
        let home = c.cities.first().map(|_| 0usize);
        let hw = c
            .highways
            .iter()
            .position(|h| Some(h.a) == home || Some(h.b) == home);
        let Some(k) = hw else {
            return ([0.0, 0.0], 0.0);
        };
        let road = crate::network::highway(c, k);
        let out = c.highways[k].a == 0;
        // 60 m out of the middle, facing away from it.
        let n = road.pts.len();
        let i = if out {
            30.min(n - 1)
        } else {
            n - 1 - 30.min(n - 1)
        };
        let p = road.pts[i];
        let mut h = p.dir[1].atan2(p.dir[0]);
        if !out {
            h += std::f64::consts::PI;
        }
        ([p.pos[0] - a.origin[0], p.pos[1] - a.origin[1]], h)
    }

    /// Bring the open world up to date for a car at `(x, y)`: load the roads round it when it has moved into
    /// another square, and drive the road nearest it. Does nothing on the classic road.
    pub fn aim(&mut self, x: f64, y: f64) {
        let Some(a) = self.atlas.as_ref() else {
            return;
        };
        let cell = (
            (x / LOAD_CELL).round() as i64,
            (y / LOAD_CELL).round() as i64,
        );
        if a.cell != Some(cell) {
            self.load(cell);
        }
        let a = self.atlas.as_ref().unwrap();
        if (a.last[0] - x).hypot(a.last[1] - y) < 4.0 {
            return;
        }
        self.atlas.as_mut().unwrap().last = [x, y];
        self.drive_nearest(x, y);
    }

    /// Make road `id` (a street number) the one driven, whatever the car is doing: for working out a road's
    /// roadside as if it were driven. Give the old one back afterwards to leave the world as it was. False when no
    /// such road is loaded.
    pub fn swap_main(&mut self, id: i64) -> bool {
        if self.atlas.is_none() {
            return false;
        }
        if self.main_id() == Some(id) {
            return true;
        }
        let Some(i) = self.streets.iter().position(|st| st.id == id) else {
            return false;
        };
        let st = self.streets.remove(i);
        let a = self.atlas.as_mut().unwrap();
        let old = std::mem::replace(&mut self.main.line, st.line);
        if let Some(prev) = a.main.replace(decode(st.id)) {
            self.streets.push(Street {
                id: street_id(prev),
                line: old,
                cross: false,
            });
            self.streets.sort_by_key(|s| std::cmp::Reverse(s.id));
        }
        true
    }

    /// The road nearest `(x, y)` becomes the one driven.
    fn drive_nearest(&mut self, x: f64, y: f64) {
        let mut best: Option<Near> = None;
        for reach in [40.0, 400.0, LOAD_R * 2.0] {
            self.for_each_near(x, y, reach, |n| {
                if best.is_none_or(|b| n.d.total_cmp(&b.d).is_lt()) {
                    best = Some(n);
                }
            });
            if best.is_some() {
                break;
            }
        }
        let Some(n) = best else { return };
        if n.line == 0 {
            return;
        }
        let id = self.streets[n.line - 1 - self.spurs.len()].id;
        self.swap_main(id);
    }

    /// Load the roads round square `cell`.
    fn load(&mut self, cell: (i64, i64)) {
        let mid = [cell.0 as f64 * LOAD_CELL, cell.1 as f64 * LOAD_CELL];
        let a = self.atlas.as_mut().unwrap();
        let at = [a.origin[0] + mid[0], a.origin[1] + mid[1]];
        let ids = a.net.near(&a.continent, at, LOAD_R);
        a.net.forget_far(at, LOAD_R + 40_000.0);
        a.lanes.retain(|id, _| ids.contains(id));
        let main = a.main;
        let mut lines: Vec<(RoadId, Line)> = Vec::new();
        for id in ids {
            let line = match id {
                RoadId::Highway(_) => self.profile(id, Some((at, LOAD_R + 3000.0))),
                RoadId::Lane(..) | RoadId::Street(..) => {
                    let a = self.atlas.as_ref().unwrap();
                    match a.lanes.get(&id) {
                        Some(l) => l.clone(),
                        None => self.profile(id, None),
                    }
                }
            };
            if let RoadId::Lane(..) | RoadId::Street(..) = id {
                self.atlas.as_mut().unwrap().lanes.insert(id, line.clone());
            }
            if !line.pts.is_empty() {
                lines.push((id, line));
            }
        }
        let a = self.atlas.as_mut().unwrap();
        a.cell = Some(cell);
        a.last = [f64::MAX; 2];
        let keep = main.filter(|m| lines.iter().any(|(id, _)| id == m));
        a.main = None;
        self.streets.clear();
        self.main.line = Line::default();
        for (id, line) in lines {
            if keep == Some(id) || (keep.is_none() && self.atlas.as_ref().unwrap().main.is_none()) {
                self.main.line = line;
                self.atlas.as_mut().unwrap().main = Some(id);
            } else {
                self.streets.push(Street {
                    id: street_id(id),
                    line,
                    cross: false,
                });
            }
        }
        self.streets.sort_by_key(|s| std::cmp::Reverse(s.id));
        // The loaded roads shape the land: copies of the world that loaded different squares must not mix.
        self.version = (cell.0 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (cell.1 as u64) << 1;
    }

    /// The broad height the road heads for at a world point: the land's shape, lifted to clear water.
    fn raw_height(&self, x: f64, y: f64) -> (f64, f64) {
        let z = self.road_target(x, y);
        let deck = match self.water_free(x, y) {
            Some((level, wet)) if wet > 0.2 => level + DECK_CLEAR,
            _ => f64::MIN,
        };
        (z, deck)
    }

    /// The height of a place where roads meet (a city's or settlement's middle), world m: the land round it.
    fn node_height(&self, p: [f64; 2]) -> f64 {
        let mut sum = self.raw_height(p[0], p[1]).0;
        for k in 0..6 {
            let t = k as f64 * std::f64::consts::TAU / 6.0;
            sum += self
                .raw_height(p[0] + 60.0 * t.cos(), p[1] + 60.0 * t.sin())
                .0;
        }
        sum / 7.0
    }

    /// The smoothed height along `road` at the grid points `m0..=m1` (each [`GRID`] m), before easing at the ends.
    fn smoothed(&self, road: &Road, m0: i64, m1: i64) -> Vec<f64> {
        let a = self.atlas.as_ref().unwrap();
        let n = road.pts.len();
        let last = ((n - 1) as f64 * STEP / GRID).floor() as i64;
        let at = |m: i64| {
            let k = ((m.clamp(0, last) as f64 * GRID / STEP).round() as usize).min(n - 1);
            let p = road.pts[k].pos;
            self.raw_height(p[0] - a.origin[0], p[1] - a.origin[1])
        };
        // Lifted to clear water a little way either side of it first, so the road ramps up onto a bridge.
        const LIFT: i64 = 12;
        let raw: Vec<(f64, f64)> = (m0 - SMOOTH - LIFT..=m1 + SMOOTH + LIFT).map(at).collect();
        let lifted: Vec<f64> = (LIFT as usize..raw.len() - LIFT as usize)
            .map(|i| {
                let deck = raw[i - LIFT as usize..=i + LIFT as usize]
                    .iter()
                    .map(|r| r.1)
                    .fold(f64::MIN, f64::max);
                raw[i].0.max(deck)
            })
            .collect();
        (0..=(m1 - m0) as usize)
            .map(|i| {
                let (mut sum, mut wsum) = (0.0, 0.0);
                for d in -SMOOTH..=SMOOTH {
                    let w = (SMOOTH + 1 - d.abs()) as f64;
                    sum += w * lifted[(i as i64 + d + SMOOTH) as usize];
                    wsum += w;
                }
                let deck = raw[i + (SMOOTH + LIFT) as usize].1;
                (sum / wsum).max(deck)
            })
            .collect()
    }

    /// The height of `road` at `s` m along, with its ends eased onto what they meet.
    fn road_height_at(&self, road: &Road, s: f64) -> f64 {
        let m = (s / GRID).floor() as i64;
        let z = self.smoothed(road, m, m + 1);
        let t = s / GRID - m as f64;
        let base = z[0] + (z[1] - z[0]) * t;
        base + ease(road, &self.end_fix(road), s)
    }

    /// How far each end of `road` must move to meet what it meets, m.
    fn end_fix(&self, road: &Road) -> [f64; 2] {
        let len = (road.pts.len() - 1) as f64 * STEP;
        let mut out = [0.0; 2];
        for (k, (end, from)) in road.ends.iter().zip([0.0, len]).enumerate() {
            let m = (from / GRID).floor() as i64;
            let z = self.smoothed(road, m, m + 1);
            let t = from / GRID - m as f64;
            let own = z[0] + (z[1] - z[0]) * t;
            out[k] = self
                .end_height(*end, road.id)
                .map_or(0.0, |want| want - own);
        }
        out
    }

    /// The height of what a road's end meets.
    fn end_height(&self, end: End, own: RoadId) -> Option<f64> {
        let a = self.atlas.as_ref().unwrap();
        match end {
            End::Node(p) => Some(self.node_height([p[0] - a.origin[0], p[1] - a.origin[1]])),
            End::On(id, s) if id != own => {
                let road = a.net.road(id)?;
                Some(self.road_height_at(road, s))
            }
            End::On(..) => None,
        }
    }

    /// Road `id` as a drivable line, its samples within `window` (a continent point and reach) or all of it.
    fn profile(&self, id: RoadId, window: Option<([f64; 2], f64)>) -> Line {
        let a = self.atlas.as_ref().unwrap();
        let Some(road) = a.net.road(id) else {
            return Line::default();
        };
        let n = road.pts.len();
        let (lo, hi) = match window {
            Some((p, r)) => {
                let inside: Vec<usize> = (0..n)
                    .step_by(5)
                    .filter(|&k| {
                        let q = road.pts[k].pos;
                        (q[0] - p[0]).hypot(q[1] - p[1]) < r
                    })
                    .collect();
                match (inside.first(), inside.last()) {
                    (Some(&lo), Some(&hi)) => (lo.saturating_sub(5), (hi + 5).min(n - 1)),
                    _ => return Line::default(),
                }
            }
            None => (0, n - 1),
        };
        let (s0, s1) = (lo as f64 * STEP, hi as f64 * STEP);
        let (m0, m1) = ((s0 / GRID).floor() as i64, (s1 / GRID).ceil() as i64);
        let z = self.smoothed(road, m0, m1);
        let fix = self.end_fix(road);
        let highway = matches!(id, RoadId::Highway(_));
        let pts = (lo..=hi).map(|k| {
            let q = road.pts[k];
            let s = k as f64 * STEP;
            let f = s / GRID - m0 as f64;
            let i = (f.floor() as usize).min(z.len() - 2);
            let t = f - i as f64;
            let zz = z[i] + (z[i + 1] - z[i]) * t + ease(road, &fix, s);
            let (x, y) = (q.pos[0] - a.origin[0], q.pos[1] - a.origin[1]);
            let kind = if highway {
                RoadKind::Asphalt
            } else {
                self.road_kind(s, x, y, false)
            };
            let (fade, mix) = if highway {
                (kind, 0.0)
            } else {
                self.kind_fade(s, x, y, false, kind)
            };
            RoadPoint {
                pos: [x, y],
                dir: q.dir,
                s,
                z: zz,
                curvature: q.curvature,
                kerb: q.curvature.abs() > 1.0 / KERB_RADIUS,
                hairpin: false,
                bridge: self
                    .water_free(x, y)
                    .map_or(0.0, |(level, wet)| bridge_weight(level, wet, zz)),
                kind,
                fade,
                mix,
            }
        });
        Line::from_points(pts)
    }

    /// How much of `(x, y)` is sea, 0 to 1: 1 off the coast, easing to 0 up the beach. The coast follows the
    /// continent's smooth height where it crosses 0, wobbled a little so it is not drawn with a ruler. 0 outside
    /// the open world.
    pub fn sea(&self, x: f64, y: f64) -> f64 {
        let Some(a) = self.atlas.as_ref() else {
            return 0.0;
        };
        let (cx, cy) = (a.origin[0] + x, a.origin[1] + y);
        let c = &a.continent;
        // The continent's height is coarse (2 km cells, its shore straight along their seams), so the shore is
        // drawn on a warped copy of it, bending the coast into bays and headlands, and placed by distance rather
        // than height: the height over its own fall per metre gives how far off the shore the point lies. The warp
        // fades out round each city's middle, which stays on land.
        let fall_at = |x: f64, y: f64| {
            ((c.height_at(x + 100.0, y) - c.height_at(x - 100.0, y))
                .hypot(c.height_at(x, y + 100.0) - c.height_at(x, y - 100.0))
                / 200.0)
                .max(0.002)
        };
        let h = c.height_at(cx, cy);
        if h / fall_at(cx, cy) > WARP + SHORE {
            return 0.0;
        }
        let near_city = c
            .cities
            .iter()
            .map(|t| (t.pos[0] - cx).hypot(t.pos[1] - cy))
            .fold(f64::MAX, f64::min);
        let k = WARP * smooth((near_city - 600.0) / 2500.0);
        let warp = |s: u64| {
            noise2(self.seed ^ s, x / 3200.0, y / 3200.0)
                + 0.35 * noise2(self.seed ^ s ^ 7, x / 900.0, y / 900.0)
        };
        let (wx, wy) = (cx + k * warp(0x5EA), cy + k * warp(0x5EB));
        let off = -c.height_at(wx, wy) / fall_at(wx, wy)
            + 60.0 * noise2(self.seed ^ 0x5EC, x / 160.0, y / 160.0);
        smooth(0.5 + off / (2.0 * SHORE))
    }

    /// The land at `(x, y)` sunk under the sea by `sea` (see [`Endless::sea`]): a beach falling to the sea floor.
    pub(super) fn sea_floor(land: f64, sea: f64) -> f64 {
        land + (SEA_Z - SEA_DEPTH - land) * sea
    }

    /// The land of region `(i, j)` on the continent's map.
    pub(super) fn atlas_biome(&self, i: i64, j: i64) -> Option<Biome> {
        let a = self.atlas.as_ref()?;
        let c = &a.continent;
        let p = self.site(i, j);
        let (x, y) = (a.origin[0] + p[0], a.origin[1] + p[1]);
        // Only the island's cities and its old town are built up; the other places are towns of their own land.
        for city in c.cities.iter().filter(|c| c.size >= 2) {
            let r = CITY_R + if city.size >= 3 { 1000.0 } else { 0.0 };
            if (city.pos[0] - x).hypot(city.pos[1] - y) < r {
                return Some(Biome::City);
            }
        }
        if let Ground::Land(b) = c.ground_at(x, y) {
            return Some(b);
        }
        // Over water the region takes the nearest land's kind (the roads keep to dry land).
        for r in [2000.0, 4000.0, 8000.0] {
            for k in 0..8 {
                let t = k as f64 * std::f64::consts::TAU / 8.0;
                if let Ground::Land(b) = c.ground_at(x + r * t.cos(), y + r * t.sin()) {
                    return Some(b);
                }
            }
        }
        Some(Biome::Meadow)
    }
}

/// The easing correction at `s` m along `road`, given how far each end must move.
fn ease(road: &Road, fix: &[f64; 2], s: f64) -> f64 {
    let len = (road.pts.len() - 1) as f64 * STEP;
    let w = |d: f64| {
        if d >= EASE {
            0.0
        } else {
            smooth(1.0 - d / EASE)
        }
    };
    w(s) * fix[0] + w(len - s) * fix[1]
}

fn decode(id: i64) -> RoadId {
    if id <= -100_000_000 {
        let v = -id - 100_000_000;
        RoadId::Street((v / 10_000) as u16, (v % 10_000) as u16)
    } else if id > -1_000_000 {
        RoadId::Highway((-id - 1) as u32)
    } else {
        let v = -id - 1_000_000;
        RoadId::Lane(v.div_euclid(1000) as i32, v.rem_euclid(1000) as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_starts_on_a_highway_out_of_the_first_city() {
        let e = Endless::world(1);
        let (p, heading) = e.start().expect("a start");
        assert!(p.pos[0].hypot(p.pos[1]) < 200.0, "start at {:?}", p.pos);
        assert!(e.streets().count() >= 3, "few roads loaded");
        let (c, _) = e.continent().unwrap();
        assert!(!c.cities.is_empty());
        assert!(heading.is_finite());
    }

    #[test]
    fn world_roads_are_continuous_and_gentle() {
        let e = Endless::world(2);
        let lines = std::iter::once(e.line()).chain(e.streets().map(|s| s.1));
        let mut n = 0;
        for l in lines {
            let pts = l.points();
            for w in pts.iter().collect::<Vec<_>>().windows(2) {
                let dz = (w[1].z - w[0].z).abs();
                assert!(dz / STEP < 0.15, "grade {} at {:?}", dz / STEP, w[0].pos);
            }
            n += 1;
        }
        assert!(n >= 3);
    }

    #[test]
    fn city_streets_cross_the_other_roads_at_their_height() {
        let e = Endless::world(1);
        let lines: Vec<(i64, Vec<RoadPoint>)> = std::iter::once((0, e.line()))
            .chain(e.streets().map(|s| (s.0, s.1)))
            .map(|(id, l)| (id, l.points().iter().copied().collect()))
            .collect();
        let grid = lines
            .iter()
            .filter(|l| matches!(decode(l.0), RoadId::Street(..)))
            .count();
        assert!(grid >= 20, "{grid} city streets loaded");
        let mut crossings = 0;
        for a in 0..lines.len() {
            for b in a + 1..lines.len() {
                for q in lines[a].1.iter().step_by(3) {
                    if q.pos[0].hypot(q.pos[1]) > 2500.0 {
                        continue;
                    }
                    for r in lines[b].1.iter().step_by(3) {
                        if (q.pos[0] - r.pos[0]).abs() < 3.0 && (q.pos[1] - r.pos[1]).abs() < 3.0 {
                            assert!(
                                (q.z - r.z).abs() < 0.4,
                                "step {:.2} m at {:?}",
                                q.z - r.z,
                                q.pos
                            );
                            crossings += 1;
                        }
                    }
                }
            }
        }
        assert!(crossings > 100, "{crossings} crossings");
    }

    #[test]
    fn a_lane_meets_the_highway_at_its_height() {
        let e = Endless::world(3);
        let a = e.atlas.as_ref().unwrap();
        let mut checked = 0;
        for (id, line, _) in e.streets() {
            let RoadId::Lane(..) = decode(id) else {
                continue;
            };
            let Some(road) = a.net.road(decode(id)) else {
                continue;
            };
            let End::On(hw, s) = road.ends[1] else {
                continue;
            };
            let Some(hroad) = a.net.road(hw) else {
                continue;
            };
            let end = line.points().back().unwrap();
            if end.s < (road.pts.len() - 1) as f64 * STEP - 1.0 {
                continue;
            }
            let hz = e.road_height_at(hroad, s);
            assert!(
                (end.z - hz).abs() < 0.05,
                "{:?} ends {} m off",
                decode(id),
                end.z - hz
            );
            checked += 1;
        }
        assert!(checked > 0, "no lane met a highway");
    }

    #[test]
    fn the_same_place_gives_the_same_roads() {
        let mut a = Endless::world(4);
        let b = Endless::world(4);
        a.aim(5000.0, 0.0);
        a.aim(0.0, 0.0);
        let ids = |e: &Endless| {
            let mut v: Vec<(i64, usize)> = e.streets().map(|s| (s.0, s.1.points().len())).collect();
            v.sort();
            v
        };
        assert_eq!(a.version(), b.version());
        assert_eq!(ids(&a).len() + 1, ids(&b).len() + 1);
    }
}
