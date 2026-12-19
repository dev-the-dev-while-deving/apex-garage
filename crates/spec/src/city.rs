//! City blocks along a road: where each building stands, how big it is and how tall. A pure function of the seed
//! and the road, so the renderer (which dresses the buildings with windows and neon) and the physics (whose cars
//! hit them) always agree.

use crate::endless::{Biome, Endless, RoadPoint, ROAD_WIDTH, STEP};
use crate::tunnel::{hash, inside, tunnels};

/// Pavement width, m.
pub const PAVE: f64 = 5.0;
/// Road samples per endless road chunk (the renderer builds the road and its city a chunk at a time).
pub const CHUNK: usize = 64;

/// What stands on a lot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LotKind {
    /// A downtown building: lit windows, shopfronts, neon.
    Building,
    /// A stack of shipping containers on the harbour quay.
    Containers,
    /// A harbour warehouse: long, low, corrugated.
    Shed,
    /// A concrete pillar holding up an overpass.
    Pillar,
    /// A downtown tower: a podium on the street with a slimmer shaft rising from it (the podium is the
    /// footprint; the shaft stands inside it).
    Tower,
    /// A low building of two to four floors under a pitched roof, at a city's edge or in its old town.
    House,
    /// A little park: grass, trees and lamps, nothing to hit.
    Park,
}

/// Which part of an open-world city a point lies in, from its middle outwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// The middle of a big city: towers.
    Core,
    /// Around the middle: blocks of six to twelve floors, shoulder to shoulder.
    Mid,
    /// Out towards the edge: low shops and houses, small parks.
    Edge,
    /// An old town (a smaller city): narrow houses wall to wall, low, with now and then a square.
    Old,
    /// By the sea: the port.
    Harbour,
}

/// The zone of an open-world city at `(x, y)` (world m), or `None` outside the open world's cities.
pub fn zone(e: &Endless, x: f64, y: f64) -> Option<Zone> {
    let (c, o) = e.continent()?;
    let (k, d) = c
        .cities
        .iter()
        .enumerate()
        .filter(|(_, k)| k.size >= 2)
        .map(|(i, k)| (i, (k.pos[0] - o[0] - x).hypot(k.pos[1] - o[1] - y)))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let city = &c.cities[k];
    let reach = crate::network::grid_reach(city.size).max(1.0);
    let r = d / reach;
    // The port: the sea close by, off the very middle.
    if r > 0.2
        && [
            (0.0, 0.0),
            (250.0, 0.0),
            (-250.0, 0.0),
            (0.0, 250.0),
            (0.0, -250.0),
        ]
        .iter()
        .any(|&(dx, dy)| e.sea(x + dx, y + dy) > 0.5)
    {
        return Some(Zone::Harbour);
    }
    // A little wobble so the zones' edges are not circles.
    let wob = 0.08 * crate::endless::noise2(e.seed() ^ 0x20E, x / 400.0, y / 400.0);
    Some(if city.size < 3 {
        if r + wob < 0.8 {
            Zone::Old
        } else {
            Zone::Edge
        }
    } else if r + wob < 0.3 {
        Zone::Core
    } else if r + wob < 0.7 {
        Zone::Mid
    } else {
        Zone::Edge
    })
}

/// The two kinds of city street.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum District {
    Downtown,
    /// Container stacks, warehouses and cranes under sodium light.
    Harbour,
}

/// Districts change in stretches of this length along the road, m.
pub const DISTRICT: f64 = 768.0;

/// The district at distance `s` along a city road (the first stretch of every city is downtown).
pub fn district(e: &Endless, s: f64) -> District {
    let c = (s / DISTRICT).floor() as u64;
    let prev = e.at((c as f64 - 0.5) * DISTRICT);
    let city_before = prev.is_some_and(|p| e.biome(p.pos[0], p.pos[1]) == Biome::City);
    if city_before && crate::tunnel::unit(hash(e.seed() ^ 0x4A2B, c), 0) < 0.45 {
        District::Harbour
    } else {
        District::Downtown
    }
}

/// Whether endless road chunk `k` carries an overpass knot: decks crossing over the road and each other on
/// pillars, the buildings kept back to make room.
pub fn knot(e: &Endless, k: u64) -> bool {
    crate::tunnel::unit(hash(e.seed() ^ 0x0E7A, k), 0) < 0.16
}

/// The pillars of a knot stand this far out from the road's centreline, m.
pub const KNOT_OUT: f64 = ROAD_WIDTH / 2.0 + PAVE + 2.5;
/// A knot's decks: where each crosses the road (m along it from the knot's middle), its angle off square across
/// the road (degrees) and its height above the road (m).
pub const KNOT_DECKS: [(f64, f64, f64); 3] =
    [(-30.0, -22.0, 8.5), (0.0, 4.0, 14.5), (28.0, 18.0, 20.5)];
/// Along the road either side of a knot's middle, no building stands, m.
pub const KNOT_CLEAR: f64 = 65.0;

/// One footprint: a box standing by the road.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lot {
    pub kind: LotKind,
    /// Middle of the footprint on the ground, m.
    pub centre: [f64; 2],
    /// Unit direction along the road (the building's width runs this way).
    pub along: [f64; 2],
    /// Unit direction from the road towards the building (its depth runs this way).
    pub out: [f64; 2],
    pub width: f64,
    pub depth: f64,
    /// Height above the road beside it, m.
    pub tall: f64,
    /// The road's height beside it, m (the building stands on that level and reaches 4 m below it).
    pub base: f64,
    /// The road sample it stands by, and the side (1 left, -1 right).
    pub index: usize,
    pub side: f64,
    /// Distance from the road's centreline to its front wall, m.
    pub front: f64,
}

impl Lot {
    /// How far a point at height `z` is inside this building, m, and the horizontal unit direction back out
    /// through the nearest wall.
    pub fn inside(&self, x: f64, y: f64, z: f64) -> Option<(f64, [f64; 2])> {
        if self.kind == LotKind::Park || z > self.base + self.tall || z < self.base - 4.0 {
            return None;
        }
        let (dx, dy) = (x - self.centre[0], y - self.centre[1]);
        let u = dx * self.along[0] + dy * self.along[1];
        let v = dx * self.out[0] + dy * self.out[1];
        let (hu, hv) = (self.width * 0.5, self.depth * 0.5);
        if u.abs() >= hu || v.abs() >= hv {
            return None;
        }
        // Out through the front (the road side: cars come from the road, so never out the back) or a side wall.
        let (du, dv) = (hu - u.abs(), hv + v);
        Some(if dv <= du {
            (dv, [-self.out[0], -self.out[1]])
        } else {
            let s = u.signum();
            (du, [self.along[0] * s, self.along[1] * s])
        })
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f64) / (1u64 << 24) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

/// Whether a building's footprint is free: centre, unit along the road, unit away from it towards the building,
/// width along, depth away, and the index of the road point it stands by.
pub type Clear<'a> = dyn Fn([f64; 2], [f64; 2], [f64; 2], f64, f64, usize) -> bool + 'a;

/// The buildings along a road given as points `(x, y, z, heading x, heading y)` every `step` m, `half_width` m from
/// the middle to the kerb: both sides, one after another, each 0.5 m back from the pavement. The same seed always
/// gives the same buildings.
pub fn lots(points: &[[f64; 5]], step: f64, half_width: f64, seed: u64, clear: &Clear) -> Vec<Lot> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let n = points.len();
    let mut out: Vec<Lot> = Vec::new();
    if n == 0 {
        return out;
    }
    let front = half_width + PAVE + 0.5;
    for side in [-1.0f64, 1.0] {
        let mut s = 0.0;
        let total = n as f64 * step;
        while s < total {
            let width = rng.range(10.0, 26.0);
            let i = (((s + width * 0.5) / step) as usize).min(n - 1);
            s += width + rng.range(0.0, 3.0);
            if s > total {
                break;
            }
            let p = points[i];
            let len = p[3].hypot(p[4]).max(1e-9);
            let f = [p[3] / len, p[4] / len];
            let o = [-f[1] * side, f[0] * side];
            let depth = rng.range(14.0, 26.0);
            let tall = if rng.next() < 0.18 {
                rng.range(45.0, 90.0)
            } else {
                rng.range(10.0, 32.0)
            };
            let c = [
                p[0] + o[0] * (front + depth * 0.5),
                p[1] + o[1] * (front + depth * 0.5),
            ];
            let r = width.max(depth) * 0.5;
            // A bend's inside would pile buildings into each other.
            let crowded = out.iter().any(|l| {
                let lr = l.width.max(l.depth) * 0.5;
                (l.centre[0] - c[0]).hypot(l.centre[1] - c[1]) < (lr + r) * 0.8
            });
            if crowded || !clear(c, f, o, width, depth, i) {
                continue;
            }
            out.push(Lot {
                kind: LotKind::Building,
                centre: c,
                along: f,
                out: o,
                width,
                depth,
                tall,
                base: p[2],
                index: i,
                side,
                front,
            });
        }
    }
    out
}

/// The buildings along a road in an open-world city (see [`lots`]), each sized for its [`Zone`]: towers on podiums
/// downtown, blocks shoulder to shoulder around them, low houses and small parks towards the edge, narrow houses
/// wall to wall in an old town. Harbour stretches are left to [`harbour_lots`].
pub fn zoned_lots(
    points: &[[f64; 5]],
    step: f64,
    half_width: f64,
    seed: u64,
    clear: &Clear,
    zone: &dyn Fn([f64; 2]) -> Zone,
) -> Vec<Lot> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let n = points.len();
    let mut out: Vec<Lot> = Vec::new();
    if n == 0 {
        return out;
    }
    let front = half_width + PAVE + 0.5;
    let total = n as f64 * step;
    for side in [-1.0f64, 1.0] {
        let mut s = rng.range(0.0, 4.0);
        while s < total {
            let i0 = ((s / step) as usize).min(n - 1);
            let z = zone([points[i0][0], points[i0][1]]);
            if z == Zone::Harbour {
                s += 20.0;
                continue;
            }
            let park = z == Zone::Edge && rng.next() < 0.12;
            let (kind, width, depth, tall, gap) = if park {
                (LotKind::Park, rng.range(30.0, 60.0), 34.0, 0.0, 1.0)
            } else {
                match z {
                    Zone::Core => {
                        if rng.next() < 0.7 {
                            (
                                LotKind::Tower,
                                rng.range(26.0, 40.0),
                                rng.range(26.0, 36.0),
                                rng.range(70.0, 190.0),
                                rng.range(2.0, 8.0),
                            )
                        } else {
                            (
                                LotKind::Building,
                                rng.range(16.0, 28.0),
                                rng.range(18.0, 28.0),
                                rng.range(30.0, 60.0),
                                rng.range(0.0, 2.0),
                            )
                        }
                    }
                    Zone::Mid => (
                        LotKind::Building,
                        rng.range(14.0, 30.0),
                        rng.range(16.0, 26.0),
                        rng.range(20.0, 44.0),
                        rng.range(0.0, 1.5),
                    ),
                    Zone::Old => (
                        LotKind::House,
                        rng.range(7.0, 12.0),
                        rng.range(10.0, 16.0),
                        rng.range(8.0, 15.0),
                        0.0,
                    ),
                    _ => (
                        if rng.next() < 0.55 {
                            LotKind::House
                        } else {
                            LotKind::Building
                        },
                        rng.range(10.0, 20.0),
                        rng.range(10.0, 18.0),
                        rng.range(6.0, 13.0),
                        rng.range(2.0, 8.0),
                    ),
                }
            };
            let i = (((s + width * 0.5) / step) as usize).min(n - 1);
            s += width + gap;
            if s > total {
                break;
            }
            let p = points[i];
            let len = p[3].hypot(p[4]).max(1e-9);
            let f = [p[3] / len, p[4] / len];
            let o = [-f[1] * side, f[0] * side];
            let c = [
                p[0] + o[0] * (front + depth * 0.5),
                p[1] + o[1] * (front + depth * 0.5),
            ];
            let r = width.max(depth) * 0.5;
            let crowded = out.iter().any(|l| {
                let lr = l.width.max(l.depth) * 0.5;
                (l.centre[0] - c[0]).hypot(l.centre[1] - c[1]) < (lr + r) * 0.8
            });
            if crowded || !clear(c, f, o, width, depth, i) {
                continue;
            }
            out.push(Lot {
                kind,
                centre: c,
                along: f,
                out: o,
                width,
                depth,
                tall,
                base: p[2],
                index: i,
                side,
                front,
            });
        }
    }
    out
}

/// Harbour lots along a road (see [`lots`]): container stacks in rows behind a fence line, now and then a long
/// warehouse, with gaps between for the straddle carriers.
pub fn harbour_lots(
    points: &[[f64; 5]],
    step: f64,
    half_width: f64,
    seed: u64,
    clear: &Clear,
) -> Vec<Lot> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let n = points.len();
    let mut out: Vec<Lot> = Vec::new();
    if n == 0 {
        return out;
    }
    let front = half_width + PAVE + 1.5;
    for side in [-1.0f64, 1.0] {
        let mut s = rng.range(0.0, 8.0);
        let total = n as f64 * step;
        while s < total {
            let shed = rng.next() < 0.18;
            // A 40 ft container is 12.2 m long and 2.44 m wide; stacks are a few rows deep and 1 to 4 high.
            let (width, depth, tall) = if shed {
                (
                    rng.range(30.0, 50.0),
                    rng.range(20.0, 30.0),
                    rng.range(8.0, 12.0),
                )
            } else {
                let rows = 2.0 + (rng.next() * 4.0).floor();
                let high = 1.0 + (rng.next() * 4.0).floor();
                (12.2, rows * 2.44, high * 2.59)
            };
            let i = (((s + width * 0.5) / step) as usize).min(n - 1);
            s += width + rng.range(1.5, 7.0);
            if s > total {
                break;
            }
            let p = points[i];
            let len = p[3].hypot(p[4]).max(1e-9);
            let f = [p[3] / len, p[4] / len];
            let o = [-f[1] * side, f[0] * side];
            let back = if shed { 6.0 } else { rng.range(0.0, 4.0) };
            let c = [
                p[0] + o[0] * (front + back + depth * 0.5),
                p[1] + o[1] * (front + back + depth * 0.5),
            ];
            let r = width.max(depth) * 0.5;
            let crowded = out.iter().any(|l| {
                let lr = l.width.max(l.depth) * 0.5;
                (l.centre[0] - c[0]).hypot(l.centre[1] - c[1]) < (lr + r) * 0.8
            });
            if crowded || !clear(c, f, o, width, depth, i) {
                continue;
            }
            out.push(Lot {
                kind: if shed {
                    LotKind::Shed
                } else {
                    LotKind::Containers
                },
                centre: c,
                along: f,
                out: o,
                width,
                depth,
                tall,
                base: p[2],
                index: i,
                side,
                front: front + back,
            });
        }
    }
    out
}

/// The road samples of endless road chunk `k`, or `None` unless the whole chunk is generated.
pub fn chunk_points(road: &Endless, k: u64) -> Option<Vec<RoadPoint>> {
    (0..=CHUNK)
        .map(|i| road.at((k * CHUNK as u64 + i as u64) as f64 * STEP))
        .collect()
}

/// The buildings of endless road chunk `k` (its samples `pts`): none unless the chunk is in a city, and none by
/// villages, stalls and the like, in tunnels, or where they would stand on another stretch of road.
pub fn endless_lots(e: &Endless, k: u64, pts: &[RoadPoint]) -> Vec<Lot> {
    if pts.len() < 3 || e.biome(pts[pts.len() / 2].pos[0], pts[pts.len() / 2].pos[1]) != Biome::City
    {
        return Vec::new();
    }
    let points: Vec<[f64; 5]> = pts
        .iter()
        .map(|p| [p.pos[0], p.pos[1], p.z, p.dir[0], p.dir[1]])
        .collect();
    let mut busy = busy(e, pts);
    let mid = pts[pts.len() / 2];
    let knotted = knot_site(e, k, pts).is_some();
    if knotted {
        // Room for the knot's decks and pillars.
        busy.push((mid.s - KNOT_CLEAR, mid.s + KNOT_CLEAR));
    }
    let free = |s: f64| !busy.iter().any(|&(a, b)| s >= a && s <= b);
    let kerb = ROAD_WIDTH / 2.0 + PAVE;
    let clear = |c: [f64; 2], f: [f64; 2], o: [f64; 2], w: f64, d: f64, i: usize| {
        free(pts[i.min(pts.len() - 1)].s)
            && [
                (-0.5, -0.5),
                (0.5, -0.5),
                (-0.5, 0.5),
                (0.5, 0.5),
                (0.0, 0.0),
            ]
            .iter()
            .all(|&(a, b)| {
                let q = [
                    c[0] + f[0] * a * w + o[0] * b * d,
                    c[1] + f[1] * a * w + o[1] * b * d,
                ];
                e.distance_to_road(q[0], q[1], kerb).is_none()
            })
    };
    let seed = hash(e.seed() ^ 0xB10C, k);
    let here = zone(e, mid.pos[0], mid.pos[1]);
    let mut out = match here {
        Some(Zone::Harbour) => harbour_lots(&points, STEP, ROAD_WIDTH / 2.0, seed, &clear),
        Some(_) => zoned_lots(&points, STEP, ROAD_WIDTH / 2.0, seed, &clear, &|p| {
            zone(e, p[0], p[1]).unwrap_or(Zone::Edge)
        }),
        None => match district(e, mid.s) {
            District::Downtown => lots(&points, STEP, ROAD_WIDTH / 2.0, seed, &clear),
            District::Harbour => harbour_lots(&points, STEP, ROAD_WIDTH / 2.0, seed, &clear),
        },
    };
    if knotted {
        out.extend(knot_pillars(&mid));
    }
    out
}

/// Stretches of the road along chunk samples `pts` where no building stands: by its places (villages, stalls and
/// the like) and in and around tunnels.
fn busy(e: &Endless, pts: &[RoadPoint]) -> Vec<(f64, f64)> {
    let (s0, s1) = (pts[0].s, pts[pts.len() - 1].s);
    let mut busy: Vec<(f64, f64)> = e
        .places(s0 - 150.0, s1 + 150.0)
        .iter()
        .map(|p| (p.s - p.len / 2.0 - 30.0, p.s + p.len / 2.0 + 30.0))
        .collect();
    let tunnels = tunnels(e, s0 - 200.0, s1 + 200.0);
    busy.extend(tunnels.iter().map(|&(a, b)| (a - 20.0, b + 20.0)));
    busy
}

/// The middle of chunk `k`'s overpass knot (its samples `pts`), if it has one: only in the city, on a gentle
/// stretch, away from places and tunnels.
pub fn knot_site(e: &Endless, k: u64, pts: &[RoadPoint]) -> Option<RoadPoint> {
    if pts.len() < 3 || !knot(e, k) {
        return None;
    }
    let mid = pts[pts.len() / 2];
    // An open-world city's streets cross at grade; its blocks leave no room for a knot's decks.
    (e.biome(mid.pos[0], mid.pos[1]) == Biome::City
        && zone(e, mid.pos[0], mid.pos[1]).is_none()
        && mid.curvature.abs() < 1.0 / 300.0
        && !inside(&busy(e, pts), mid.s, KNOT_CLEAR))
    .then_some(mid)
}

/// The pillars of an overpass knot centred on road sample `mid`: a pair each side for every deck.
pub fn knot_pillars(mid: &RoadPoint) -> Vec<Lot> {
    let f = [mid.dir[0], mid.dir[1]];
    let mut out = Vec::new();
    for (at, angle, _) in KNOT_DECKS {
        for side in [-1.0f64, 1.0] {
            // Where the deck's line crosses the pillars' line out from the road.
            let along = at + side * KNOT_OUT * angle.to_radians().tan();
            let o = [-f[1] * side, f[0] * side];
            let c = [
                mid.pos[0] + f[0] * along + o[0] * KNOT_OUT,
                mid.pos[1] + f[1] * along + o[1] * KNOT_OUT,
            ];
            out.push(Lot {
                kind: LotKind::Pillar,
                centre: c,
                along: f,
                out: o,
                width: 2.2,
                depth: 2.2,
                tall: 24.0,
                base: mid.z,
                index: 0,
                side,
                front: KNOT_OUT - 1.1,
            });
        }
    }
    out
}

/// Callback receiving the `(start, end)` tunnel ranges near a road distance `s`.
pub type TunnelVisitor<'a> = &'a mut dyn FnMut(&[(f64, f64)]);
/// Callback receiving the city [`Lot`]s for a road chunk.
pub type LotVisitor<'a> = &'a mut dyn FnMut(&[Lot]);

/// What a car meets at `(x, y)` and height `z` beside the endless road: a tunnel's walkway and wall, or a city
/// building. How far through it the point is, m, and the horizontal unit direction back out. `lots` gives the
/// buildings of a chunk (callers cache it: working them out is far slower than this test).
pub fn wall(
    e: &Endless,
    x: f64,
    y: f64,
    z: f64,
    tunnels_near: &mut dyn FnMut(f64, TunnelVisitor<'_>),
    lots: &mut dyn FnMut(u64, LotVisitor<'_>),
) -> Option<(f64, [f64; 2])> {
    let (line, p) = e.nearest(x, y, 45.0)?;
    wall_at(e, line, p.s, x, y, z, tunnels_near, lots)
}

/// The deepest of two hits.
fn deeper(a: Option<(f64, [f64; 2])>, b: Option<(f64, [f64; 2])>) -> Option<(f64, [f64; 2])> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.0 > x.0 { y } else { x }),
        (x, None) => x,
        (None, y) => y,
    }
}

/// The islands between junctions' legs: how far into one's barriers a point at height `z` is, m, and the way out.
pub fn gore_wall(e: &Endless, x: f64, y: f64, z: f64) -> Option<(f64, [f64; 2])> {
    e.gores()
        .fold(None, |best, g| deeper(best, g.wall(x, y, z)))
}

/// Like [`wall`], when the nearest road (`line`, as [`Endless::nearest`] numbers them) and the distance `s` along
/// it have already been located. Tunnels and buildings stand only by the road being driven (its chunks); bridge
/// parapets and junction islands by every road.
#[allow(clippy::too_many_arguments)]
pub fn wall_at(
    e: &Endless,
    line: usize,
    s: f64,
    x: f64,
    y: f64,
    z: f64,
    tunnels_near: &mut dyn FnMut(f64, TunnelVisitor<'_>),
    lots: &mut dyn FnMut(u64, LotVisitor<'_>),
) -> Option<(f64, [f64; 2])> {
    let p = e.line_at(line, s)?;
    let left = [-p.dir[1], p.dir[0]];
    let d = (x - p.pos[0]) * left[0] + (y - p.pos[1]) * left[1];
    let mut best: Option<(f64, [f64; 2])> = gore_wall(e, x, y, z);
    let main = line == 0;
    if let Some((depth, side)) = crate::tunnel::wall_depth(d).filter(|_| main) {
        let mut in_tunnel = false;
        tunnels_near(s, &mut |ts| {
            in_tunnel = inside(ts, s, 0.0);
        });
        if in_tunnel {
            best = Some((depth, [-left[0] * side, -left[1] * side]));
        }
    }
    // A bridge's parapets (drawn at EDGE + 0.3, 0.35 m thick), so the car cannot drive off into the river. They
    // stand on the deck: a car down in the river below meets none (they used to shove it in under the deck).
    let inner = crate::endless::EDGE + 0.15;
    let at_deck = z < p.z + 1.5 && z > p.z - crate::endless::UNDER_DECK;
    if d.abs() > inner && d.abs() < inner + 2.0 && at_deck && e.bridge(&p) {
        let depth = d.abs() - inner;
        let side = d.signum();
        if best.is_none_or(|(b, _)| depth > b) {
            best = Some((depth, [-left[0] * side, -left[1] * side]));
        }
    }
    if main && d.abs() > ROAD_WIDTH / 2.0 + PAVE {
        let k = (s / STEP) as u64 / CHUNK as u64;
        for kk in k.saturating_sub(1)..=k + 1 {
            lots(kk, &mut |chunk_lots| {
                for l in chunk_lots {
                    if let Some((depth, n)) = l.inside(x, y, z) {
                        if best.is_none_or(|(b, _)| depth > b) {
                            best = Some((depth, n));
                        }
                    }
                }
            });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_inside_a_building_is_pushed_out_through_the_nearest_wall() {
        let l = Lot {
            kind: LotKind::Building,
            centre: [0.0, 20.0],
            along: [1.0, 0.0],
            out: [0.0, 1.0],
            width: 10.0,
            depth: 20.0,
            tall: 15.0,
            base: 0.0,
            index: 0,
            side: 1.0,
            front: 10.0,
        };
        // Just behind the front wall: out towards the road.
        let (depth, n) = l.inside(1.0, 10.4, 0.5).unwrap();
        assert!((depth - 0.4).abs() < 1e-9 && n == [0.0, -1.0]);
        // Near a side wall: out sideways.
        let (_, n) = l.inside(4.8, 20.0, 0.5).unwrap();
        assert_eq!(n, [1.0, 0.0]);
        assert!(l.inside(1.0, 9.0, 0.5).is_none());
        assert!(l.inside(1.0, 20.0, 16.0).is_none(), "over the roof");
    }

    #[test]
    fn city_streets_have_walls_and_open_country_does_not() {
        let mut e = Endless::new(2024);
        e.ensure(12_000.0);
        let mut cache = std::collections::HashMap::new();
        let mut lots = |k: u64, f: LotVisitor<'_>| {
            let entry = cache.entry(k).or_insert_with(|| {
                chunk_points(&e, k).map_or(Vec::new(), |p| endless_lots(&e, k, &p))
            });
            f(entry);
        };
        let mut none = |_: f64, f: TunnelVisitor<'_>| f(&[]);
        // Seed 2024's first city is about 3.2 km in: walk its kerbs 13 m out and find buildings most of the way.
        let (mut city, mut hit) = (0, 0);
        let mut s = 2400.0;
        while s < 4800.0 {
            let p = e.at(s).unwrap();
            if e.biomes(p.pos[0], p.pos[1]).len() == 1 && e.biome(p.pos[0], p.pos[1]) == Biome::City
            {
                city += 1;
                let left = [-p.dir[1], p.dir[0]];
                let q = [p.pos[0] + left[0] * 13.0, p.pos[1] + left[1] * 13.0];
                if let Some((_, n)) = wall(&e, q[0], q[1], p.z + 0.5, &mut none, &mut lots) {
                    hit += 1;
                    // The way out never points away from the road (it is sideways near a building's corner).
                    assert!(n[0] * left[0] + n[1] * left[1] < 0.1, "{n:?}");
                }
                // The road itself is always clear.
                assert!(wall(&e, p.pos[0], p.pos[1], p.z + 0.5, &mut none, &mut lots).is_none());
            }
            s += 20.0;
        }
        assert!(city > 50, "{city} city samples");
        // Downtown blocks are nearly solid; the harbour has gaps between its stacks.
        assert!(
            hit * 5 > city * 2,
            "buildings along much of the street: {hit} of {city}"
        );
        // The first few kilometres of meadow have none.
        let p = e.at(800.0).unwrap();
        if e.biome(p.pos[0], p.pos[1]) != Biome::City {
            let left = [-p.dir[1], p.dir[0]];
            let q = [p.pos[0] + left[0] * 12.0, p.pos[1] + left[1] * 12.0];
            assert!(wall(&e, q[0], q[1], p.z, &mut none, &mut lots).is_none());
        }
    }

    #[test]
    fn bridge_parapets_keep_the_car_out_of_the_river() {
        let mut e = Endless::new(7);
        e.ensure(40_000.0);
        let p = *e
            .road()
            .iter()
            .find(|p| p.bridge > 0.5)
            .expect("a bridge in 40 km");
        let mut none = |_: f64, f: TunnelVisitor<'_>| f(&[]);
        let mut lots = |_: u64, f: LotVisitor<'_>| f(&[]);
        let left = [-p.dir[1], p.dir[0]];
        for side in [-1.0, 1.0] {
            let o = (crate::endless::EDGE + 0.6) * side;
            let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
            let (depth, n) = wall(&e, x, y, p.z + 0.4, &mut none, &mut lots).expect("parapet");
            assert!(depth > 0.3 && (n[0] * left[0] + n[1] * left[1]) * side < -0.99);
        }
        assert!(wall(&e, p.pos[0], p.pos[1], p.z + 0.4, &mut none, &mut lots).is_none());
    }

    #[test]
    fn tunnel_walkways_are_walls() {
        let mut e = Endless::new(2024);
        e.ensure(40_000.0);
        let t = tunnels(&e, 0.0, 39_000.0);
        let (a, b) = t[0];
        let mut near = |s: f64, f: TunnelVisitor<'_>| {
            let ts = tunnels(&e, s - 10.0, s + 10.0);
            f(&ts);
        };
        let mut no_lots = |_: u64, f: LotVisitor<'_>| f(&[]);
        let p = e.at((a + b) * 0.5).unwrap();
        let left = [-p.dir[1], p.dir[0]];
        let at = |d: f64| [p.pos[0] + left[0] * d, p.pos[1] + left[1] * d];
        let q = at(-5.0);
        let (depth, n) = wall(&e, q[0], q[1], p.z, &mut near, &mut no_lots).unwrap();
        assert!((depth - 0.5).abs() < 0.05, "{depth}");
        assert!(
            n[0] * left[0] + n[1] * left[1] > 0.9,
            "pushed back left, onto the road"
        );
        let q = at(3.0);
        assert!(wall(&e, q[0], q[1], p.z, &mut near, &mut no_lots).is_none());
        // Outside the tunnel the verge is open.
        let p = e.at(a - 60.0).unwrap();
        let q = [p.pos[0] - p.dir[1] * 5.5, p.pos[1] + p.dir[0] * 5.5];
        assert!(wall(&e, q[0], q[1], p.z, &mut near, &mut no_lots).is_none());
    }
}
