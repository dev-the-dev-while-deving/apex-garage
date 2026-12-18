//! Placement rules for the endless world, and a checker that scans what the world builder actually built.
//!
//! The rules every seed must keep:
//! 1. Nothing stands on a road: no prop, building, tree, sign or wall rises out of any road's asphalt (the
//!    road being driven or a branch) below the clearance a car needs. Things overhead (gantries, overpass
//!    decks, tunnel roofs) are above [`CLEARANCE`].
//! 2. Water never lies on a road: no river, lake or pool surface over the asphalt at or above the road's
//!    height. Where water crosses, the road is a bridge over it (or the water gives way).
//! 3. Buildings keep off every road and its pavement.
//! 4. Water never stands above dry land: every corner of a water sheet is either in the water or tucked
//!    under the bank there, so no sheet floats over a slope or a hilltop.
//! 5. Every junction has a divider where its two legs part: a painted gore, then a kerbed island with a
//!    chevron board at its nose.
//!
//! [`scan`] builds a stretch of a seed's world the way the game does and lists every break of these rules.

use crate::endless::{Built, Job, TILE, WATER_CODE};
use crate::mesh::MeshData;
use apex_spec::endless::{Endless, EDGE, ROAD_WIDTH};

/// Headroom a car needs over the road, m: anything lower than this over the asphalt is in the way.
pub const CLEARANCE: f64 = 3.8;
/// How far in from the asphalt's edge a thing counts as on the road, m (lets a kerb or a post's corner graze it).
const INSET: f64 = 0.25;

/// One rule broken: which rule, where, and what was built there.
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    pub rule: Rule,
    pub pos: [f64; 3],
    /// The job whose mesh broke it (None for rules checked on the generator itself).
    pub job: Option<Job>,
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    PropOnRoad,
    WaterOnRoad,
    BuildingOnRoad,
    NoDivider,
    WaterOverLand,
}

/// Points spread over a triangle: its corners, edge middles, middle and, for big triangles, a finer grid.
fn samples(a: [f64; 3], b: [f64; 3], c: [f64; 3], out: &mut Vec<[f64; 3]>) {
    let len = |p: [f64; 3], q: [f64; 3]| (p[0] - q[0]).hypot(p[1] - q[1]);
    let longest = len(a, b).max(len(b, c)).max(len(c, a));
    let n = ((longest / 1.5).ceil() as usize).clamp(2, 40);
    for i in 0..=n {
        for j in 0..=(n - i) {
            let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
            let w = 1.0 - u - v;
            out.push([
                a[0] * w + b[0] * u + c[0] * v,
                a[1] * w + b[1] * u + c[1] * v,
                a[2] * w + b[2] * u + c[2] * v,
            ]);
        }
    }
}

/// Every point of `m` that stands on a road's asphalt between just above it and [`CLEARANCE`] over it.
pub fn props_on_road(e: &Endless, m: &MeshData, job: Job, out: &mut Vec<Violation>) {
    let mut pts = Vec::new();
    for t in m.indices.chunks(3) {
        let v = |i: u32| {
            let p = m.vertices[i as usize].pos;
            [p[0] as f64, p[1] as f64, p[2] as f64]
        };
        pts.clear();
        samples(v(t[0]), v(t[1]), v(t[2]), &mut pts);
        for &p in &pts {
            if let Some((_, z)) = e.road_near(p[0], p[1], ROAD_WIDTH / 2.0 - INSET) {
                let h = p[2] - z;
                if h > 0.06 && h < CLEARANCE {
                    out.push(Violation {
                        rule: Rule::PropOnRoad,
                        pos: p,
                        job: Some(job),
                        note: format!(
                            "{h:.2} m above the road, colour {:.2?}",
                            m.vertices[t[0] as usize].color
                        ),
                    });
                    break;
                }
            }
        }
    }
}

/// Every water surface in `glow` (a land tile's glowing mesh) that lies on a road at or above its height.
pub fn water_on_road(e: &Endless, glow: &MeshData, job: Job, out: &mut Vec<Violation>) {
    let mut pts = Vec::new();
    for t in glow.indices.chunks(3) {
        let water = t.iter().all(|&i| {
            let c = glow.vertices[i as usize].color[0];
            (c - WATER_CODE).abs() <= 4.01
        });
        if !water {
            continue;
        }
        let v = |i: u32| {
            let p = glow.vertices[i as usize].pos;
            [p[0] as f64, p[1] as f64, p[2] as f64]
        };
        pts.clear();
        samples(v(t[0]), v(t[1]), v(t[2]), &mut pts);
        for &p in &pts {
            if let Some((_, z)) = e.road_near(p[0], p[1], EDGE) {
                if p[2] > z - 0.3 {
                    out.push(Violation {
                        rule: Rule::WaterOnRoad,
                        pos: p,
                        job: Some(job),
                        note: format!("water {:.2} m against the road", p[2] - z),
                    });
                    break;
                }
            }
        }
    }
}

/// Every corner of a water sheet in `glow` that floats above dry land (no water there, the sheet above the
/// ground).
pub fn water_over_land(e: &Endless, glow: &MeshData, job: Job, out: &mut Vec<Violation>) {
    for v in &glow.vertices {
        if (v.color[0] - WATER_CODE).abs() > 4.01 {
            continue;
        }
        let [x, y, z] = v.pos.map(|c| c as f64);
        if e.water_raw(x, y).is_none() && z > e.height(x, y) + 0.3 {
            out.push(Violation {
                rule: Rule::WaterOverLand,
                pos: [x, y, z],
                job: Some(job),
                note: format!("water {:.2} m above dry ground", z - e.height(x, y)),
            });
        }
    }
}

/// Every road sample (of every road) where the generator itself says there is water over the road: a car there
/// would be driving in it.
pub fn road_in_water(e: &Endless, out: &mut Vec<Violation>) {
    let mut lines: Vec<&apex_spec::endless::Line> = vec![e.line()];
    lines.extend(e.spurs().map(|sp| sp.0));
    lines.extend(e.streets().map(|st| st.1));
    for line in lines {
        for p in line.points().iter().step_by(2) {
            let left = [-p.dir[1], p.dir[0]];
            for o in [-ROAD_WIDTH / 2.0, 0.0, ROAD_WIDTH / 2.0] {
                let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
                if let Some(level) = e.water(x, y) {
                    out.push(Violation {
                        rule: Rule::WaterOnRoad,
                        pos: [x, y, p.z],
                        job: None,
                        note: format!("road {:.2} m under water at s {:.0}", level - p.z, p.s),
                    });
                    break;
                }
            }
        }
    }
}

/// Every city building (as the physics knows them) whose footprint reaches a road or its pavement.
pub fn buildings_on_road(e: &Endless, k: u64, out: &mut Vec<Violation>) {
    let Some(pts) = apex_spec::city::chunk_points(e, k) else {
        return;
    };
    for lot in apex_spec::city::endless_lots(e, k, &pts) {
        // Pillars of an overpass knot stand beside the road on purpose.
        let keep = if lot.kind == apex_spec::city::LotKind::Pillar {
            EDGE
        } else {
            ROAD_WIDTH / 2.0 + apex_spec::city::PAVE * 0.5
        };
        let n = 6;
        'lot: for i in 0..=n {
            for j in 0..=n {
                let (a, b) = (i as f64 / n as f64 - 0.5, j as f64 / n as f64 - 0.5);
                let x = lot.centre[0] + lot.along[0] * a * lot.width + lot.out[0] * b * lot.depth;
                let y = lot.centre[1] + lot.along[1] * a * lot.width + lot.out[1] * b * lot.depth;
                if let Some(d) = e.distance_to_road(x, y, keep) {
                    out.push(Violation {
                        rule: Rule::BuildingOnRoad,
                        pos: [x, y, lot.base],
                        job: Some(Job::Chunk(k)),
                        note: format!("{:?} {d:.1} m from a road's middle", lot.kind),
                    });
                    break 'lot;
                }
            }
        }
    }
}

/// Every check above on one built job.
pub fn check_built(e: &Endless, b: &Built, out: &mut Vec<Violation>) {
    props_on_road(e, &b.mesh, b.job, out);
    match b.job {
        Job::Tile { .. } => {
            water_on_road(e, &b.glow, b.job, out);
            water_over_land(e, &b.glow, b.job, out);
        }
        _ => props_on_road(e, &b.glow, b.job, out),
    }
}

/// The land tiles along every road (the one being driven from `s0` to `s1`, and the branches), every `step` m,
/// each once.
pub fn tiles_along(e: &Endless, s0: f64, s1: f64, step: f64) -> Vec<(i32, i32)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut add = |p: &apex_spec::endless::RoadPoint| {
        let t = (
            (p.pos[0] / TILE).floor() as i32,
            (p.pos[1] / TILE).floor() as i32,
        );
        if seen.insert(t) {
            out.push(t);
        }
    };
    let every = (step / apex_spec::endless::STEP).max(1.0) as usize;
    for p in e.line().points().iter().step_by(every) {
        if p.s >= s0 && p.s <= s1 {
            add(p);
        }
    }
    for (line, _, _) in e.spurs() {
        for p in line.points().iter().step_by(every) {
            add(p);
        }
    }
    for (_, line, _) in e.streets() {
        for p in line.points().iter().step_by(every) {
            add(p);
        }
    }
    out
}

/// Every junction without a divider between its legs (once they are generated far enough to have one).
pub fn junctions_without_divider(e: &Endless, out: &mut Vec<Violation>) {
    for (line, j, _) in e.spurs() {
        let laid = line.end_s() >= j.s + apex_spec::gore::SPAN
            && e.line().end_s() >= j.s + apex_spec::gore::SPAN;
        let has = e
            .gores()
            .any(|g| g.junction.id == j.id && g.nose - j.s < 200.0 && g.end > g.nose + 20.0);
        if laid && !has {
            out.push(Violation {
                rule: Rule::NoDivider,
                pos: [j.pos[0], j.pos[1], 0.0],
                job: None,
                note: format!("junction {} at s {:.0}", j.id, j.s),
            });
        }
    }
}

/// Builds a seed's world for `length` m the way the game does (taking each junction's branch when `pick` says
/// so) and returns every rule it breaks.
pub fn scan(seed: u64, length: f64, pick: impl Fn(i64) -> bool) -> Vec<Violation> {
    crate::endless::scan_world(seed, length, pick)
}
