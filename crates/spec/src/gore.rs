//! The divider where a junction's two legs part, as on real Y-junctions: past the split the road is one wide
//! surface; where the legs' inner edges come apart a painted gore (chevron hatching) fills the V between them;
//! once they are [`NOSE_GAP`] apart a raised island starts, with an impact cushion and a chevron board at its nose
//! and a low concrete barrier along each side, until the legs are well apart.
//!
//! A pure function of the two legs, so the renderer (which draws it) and the physics (whose cars hit the barriers)
//! always agree.

use crate::endless::{Junction, Line, ROAD_WIDTH, STEP};

/// Gap between the legs' inner edges at the island's nose, m.
pub const NOSE_GAP: f64 = 2.4;
/// The island's barriers run until the inner edges are this far apart, m, or [`ISLAND_MAX`] past the nose.
pub const ISLAND_GAP: f64 = 16.0;
pub const ISLAND_MAX: f64 = 160.0;
/// How far past the split the legs are looked at, m (the island always ends before this).
pub const SPAN: f64 = 420.0;
/// The barriers' road faces stand this far in from the asphalt's edge, m; they are this wide and tall.
pub const BARRIER_IN: f64 = 0.3;
pub const BARRIER_W: f64 = 0.45;
pub const BARRIER_H: f64 = 0.8;
/// The impact cushion at the nose: its length back along the island, m.
pub const CUSHION_LEN: f64 = 3.0;

/// One cut across the two legs, a sample `s` m along: each leg's inner edge, the road height there, and the gap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub s: f64,
    /// The inner edges (on the side facing the other leg) of the leg the road took (`a`) and the other (`b`).
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub za: f64,
    pub zb: f64,
    /// Distance between the inner edges, m (negative while the two surfaces still overlap).
    pub gap: f64,
    /// Unit direction of travel, halfway between the legs.
    pub dir: [f64; 2],
}

impl Section {
    /// The point `t` of the way from `a` to `b`, and the height there.
    pub fn lerp(&self, t: f64) -> ([f64; 2], f64) {
        (
            [
                self.a[0] + (self.b[0] - self.a[0]) * t,
                self.a[1] + (self.b[1] - self.a[1]) * t,
            ],
            self.za + (self.zb - self.za) * t,
        )
    }
}

/// A junction's divider.
#[derive(Clone, Debug, PartialEq)]
pub struct Gore {
    pub junction: Junction,
    /// Where the inner edges meet (the painted gore starts), the island's nose, and the island's end, m along.
    pub touch: f64,
    pub nose: f64,
    pub end: f64,
    /// Cuts every [`STEP`] from the split to past the end.
    pub sections: Vec<Section>,
    /// Bounding box of the island, `[min x, min y, max x, max y]`.
    pub bounds: [f64; 4],
}

/// The first `s` (between samples) where `gap` reaches `want`.
fn crossing(sections: &[Section], want: f64) -> Option<f64> {
    sections.windows(2).find_map(|w| {
        (w[0].gap < want && w[1].gap >= want)
            .then(|| w[0].s + (w[1].s - w[0].s) * (want - w[0].gap) / (w[1].gap - w[0].gap))
    })
}

impl Gore {
    /// The divider of junction `j` between the leg the road took (`taken`) and the other leg. None until both
    /// legs are generated [`SPAN`] m past the split, or if they never part far enough for an island.
    pub fn build(j: Junction, taken: &Line, other: &Line) -> Option<Gore> {
        if taken.end_s() < j.s + SPAN || other.end_s() < j.s + SPAN {
            return None;
        }
        let pair = |s: f64| Some((taken.at(s)?, other.at(s)?));
        // Which side each leg's inner edge is on, from where they are well apart.
        let (side_a, side_b) = {
            let mut s = j.s + STEP;
            loop {
                let (a, b) = pair(s)?;
                let (dx, dy) = (b.pos[0] - a.pos[0], b.pos[1] - a.pos[1]);
                if dx.hypot(dy) > 4.0 {
                    let la = [-a.dir[1], a.dir[0]];
                    let lb = [-b.dir[1], b.dir[0]];
                    break (
                        (dx * la[0] + dy * la[1]).signum(),
                        -(dx * lb[0] + dy * lb[1]).signum(),
                    );
                }
                s += STEP;
                if s > j.s + SPAN {
                    return None;
                }
            }
        };
        let hw = ROAD_WIDTH / 2.0;
        let mut sections = Vec::new();
        let mut s = j.s;
        while s <= j.s + SPAN {
            let (pa, pb) = pair(s)?;
            let la = [-pa.dir[1] * side_a, pa.dir[0] * side_a];
            let lb = [-pb.dir[1] * side_b, pb.dir[0] * side_b];
            let a = [pa.pos[0] + la[0] * hw, pa.pos[1] + la[1] * hw];
            let b = [pb.pos[0] + lb[0] * hw, pb.pos[1] + lb[1] * hw];
            let gap = (b[0] - a[0]) * la[0] + (b[1] - a[1]) * la[1];
            let (dx, dy) = (pa.dir[0] + pb.dir[0], pa.dir[1] + pb.dir[1]);
            let n = dx.hypot(dy).max(1e-9);
            sections.push(Section {
                s,
                a,
                b,
                za: pa.z,
                zb: pb.z,
                gap,
                dir: [dx / n, dy / n],
            });
            s += STEP;
        }
        let touch = crossing(&sections, 0.0)?;
        let nose = crossing(&sections, NOSE_GAP)?;
        let end = crossing(&sections, ISLAND_GAP)
            .unwrap_or(f64::MAX)
            .min(nose + ISLAND_MAX);
        let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for c in sections
            .iter()
            .filter(|c| c.s >= touch - STEP && c.s <= end + STEP)
        {
            for p in [c.a, c.b] {
                bounds = [
                    bounds[0].min(p[0]),
                    bounds[1].min(p[1]),
                    bounds[2].max(p[0]),
                    bounds[3].max(p[1]),
                ];
            }
        }
        Some(Gore {
            junction: j,
            touch,
            nose,
            end,
            sections,
            bounds,
        })
    }

    /// The cut `s` m along (between samples, interpolated).
    pub fn at(&self, s: f64) -> Option<Section> {
        let first = self.sections.first()?.s;
        let i = ((s - first) / STEP).floor();
        if i < 0.0 {
            return None;
        }
        let i = i as usize;
        let (c, d) = (self.sections.get(i)?, self.sections.get(i + 1)?);
        let t = (s - c.s) / STEP;
        let mix = |p: [f64; 2], q: [f64; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
        let dir = mix(c.dir, d.dir);
        let n = dir[0].hypot(dir[1]).max(1e-9);
        Some(Section {
            s,
            a: mix(c.a, d.a),
            b: mix(c.b, d.b),
            za: c.za + (d.za - c.za) * t,
            zb: c.zb + (d.zb - c.zb) * t,
            gap: c.gap + (d.gap - c.gap) * t,
            dir: [dir[0] / n, dir[1] / n],
        })
    }

    /// Whether `(x, y)` is within `pad` m of the island's (or the painted gore's) bounding box.
    pub fn near(&self, x: f64, y: f64, pad: f64) -> bool {
        let b = self.bounds;
        x >= b[0] - pad && x <= b[2] + pad && y >= b[1] - pad && y <= b[3] + pad
    }

    /// How far a point at height `z` is inside the island (its barriers and the cushion at the nose), m, and the
    /// horizontal unit direction back out onto the nearer leg (or back towards the traffic, at the nose).
    pub fn wall(&self, x: f64, y: f64, z: f64) -> Option<(f64, [f64; 2])> {
        if !self.near(x, y, 1.0) {
            return None;
        }
        // The strip of the island the point is beside, if any: between two cuts from the nose to the end.
        let first = self.sections.iter().position(|c| c.s >= self.nose - STEP)?;
        for w in self.sections[first..].windows(2) {
            if w[0].s > self.end {
                break;
            }
            let (c, d) = (&w[0], &w[1]);
            // Where along: project onto the strip's middle line.
            let (m0, _) = c.lerp(0.5);
            let (m1, _) = d.lerp(0.5);
            let (fx, fy) = (m1[0] - m0[0], m1[1] - m0[1]);
            let len2 = (fx * fx + fy * fy).max(1e-9);
            let t = ((x - m0[0]) * fx + (y - m0[1]) * fy) / len2;
            if !(0.0..=1.0).contains(&t) {
                continue;
            }
            let s = c.s + t * (d.s - c.s);
            if s < self.nose || s > self.end {
                continue;
            }
            let q = self.at(s)?;
            let (ax, ay) = (q.b[0] - q.a[0], q.b[1] - q.a[1]);
            let width = ax.hypot(ay).max(1e-9);
            let n = [ax / width, ay / width];
            // Across from a's edge (0) to b's (width).
            let u = (x - q.a[0]) * n[0] + (y - q.a[1]) * n[1];
            let (in_a, in_b) = (u - BARRIER_IN, width - BARRIER_IN - u);
            if in_a <= 0.0 || in_b <= 0.0 {
                return None;
            }
            let road = q.za.min(q.zb);
            if z < road - 1.0 || z > road.max(q.za.max(q.zb)) + BARRIER_H + 0.6 {
                return None;
            }
            // The nose faces the traffic: near it, out the front may be the shortest way.
            let front = s - self.nose;
            let back = [-q.dir[0], -q.dir[1]];
            let mut best = if in_a <= in_b {
                (in_a, [-n[0], -n[1]])
            } else {
                (in_b, n)
            };
            if front < best.0 {
                best = (front, back);
            }
            return Some(best);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::endless::{Endless, EDGE};

    /// A world driven `km` kilometres, taking every other junction's branch.
    fn driven(seed: u64, km: f64) -> Endless {
        let mut e = Endless::new(seed);
        e.set_auto(false);
        let mut s = 0.0;
        while s < km * 1000.0 {
            s += 100.0;
            e.ensure(s + 1500.0);
            if let Some(j) = e.junction() {
                e.take(j.id, j.id % 2 == 0);
            }
        }
        e
    }

    #[test]
    fn every_junction_gets_a_divider_with_level_legs() {
        let mut junctions = 0;
        for seed in [1u64, 3, 7, 11, 2024] {
            let e = driven(seed, 20.0);
            for (_, j, _) in e.spurs() {
                junctions += 1;
                let g = e
                    .gores()
                    .find(|g| g.junction.id == j.id)
                    .unwrap_or_else(|| panic!("seed {seed}: junction {} has no divider", j.id));
                // The edges meet within a couple of hundred metres, and the island follows soon after.
                assert!(
                    g.touch > j.s && g.touch < j.s + 200.0,
                    "touch {}",
                    g.touch - j.s
                );
                assert!(
                    g.nose > g.touch && g.nose < g.touch + 60.0,
                    "nose {}",
                    g.nose - g.touch
                );
                assert!(g.end > g.nose + 20.0);
                // Where the legs still share the road and where the island starts, they are level with each
                // other (no step in the road, no leg hidden under the other).
                for c in g.sections.iter().filter(|c| c.s <= g.nose + CUSHION_LEN) {
                    assert!(
                        (c.za - c.zb).abs() < 0.03,
                        "seed {seed}: legs {:.3} m apart in height {:.0} m past the split",
                        c.za - c.zb,
                        c.s - j.s
                    );
                }
            }
        }
        // Junctions skip twisty stretches (ghats, passes), which climate-ruled lands make longer on some seeds.
        assert!(junctions >= 10, "only {junctions} junctions");
    }

    #[test]
    fn the_island_is_solid_and_the_roads_beside_it_are_clear() {
        let e = driven(3, 8.0);
        let g = e.gores().next().expect("a junction in 8 km");
        let c = g.at(g.nose + 20.0).unwrap();
        let (mid, z) = c.lerp(0.5);
        // In the middle of the island at car height: pushed out onto one leg or the other.
        let (depth, out) =
            crate::city::gore_wall(&e, mid[0], mid[1], z + 0.4).expect("island is solid");
        assert!(depth > 0.3);
        let across = [c.b[0] - c.a[0], c.b[1] - c.a[1]];
        assert!((out[0] * across[0] + out[1] * across[1]).abs() > 0.5 * c.gap);
        // Just in front of the nose, on the painted gore, and on either leg: nothing to hit.
        let (before, zb) = g.at(g.nose - 1.0).unwrap().lerp(0.5);
        assert!(crate::city::gore_wall(&e, before[0], before[1], zb + 0.4).is_none());
        for t in [-2.0 / c.gap, 1.0 + 2.0 / c.gap] {
            let p = [
                c.a[0] + (c.b[0] - c.a[0]) * t,
                c.a[1] + (c.b[1] - c.a[1]) * t,
            ];
            assert!(crate::city::gore_wall(&e, p[0], p[1], z + 0.4).is_none());
            assert!(e.distance_to_road(p[0], p[1], EDGE).is_some());
        }
        // Driving into the nose head on pushes the car back towards the traffic.
        let (nose, zn) = g.at(g.nose + 0.2).unwrap().lerp(0.5);
        let (_, back) = crate::city::gore_wall(&e, nose[0], nose[1], zn + 0.4).unwrap();
        assert!(back[0] * c.dir[0] + back[1] * c.dir[1] < -0.9);
    }

    #[test]
    fn the_road_never_runs_under_water() {
        // Rule: where a river or lake meets the road, the road climbs onto a bridge over it (or the water gives
        // way), so no car on the road is ever in the water. Seed 1 used to run 3 m under a lake, seed 3 a metre.
        for seed in [1u64, 3, 7, 9, 2024] {
            let e = driven(seed, 25.0);
            let mut lines = vec![e.line()];
            lines.extend(e.spurs().map(|sp| sp.0));
            for line in lines {
                for p in line.points() {
                    let left = [-p.dir[1], p.dir[0]];
                    for o in [-ROAD_WIDTH / 2.0, 0.0, ROAD_WIDTH / 2.0] {
                        let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
                        if let Some(level) = e.water(x, y) {
                            panic!(
                                "seed {seed}: road {:.2} m under water at s {:.0}",
                                level - p.z,
                                p.s
                            );
                        }
                        if let Some((level, _)) = e.water_raw(x, y) {
                            assert!(
                                level < p.z - 0.4,
                                "seed {seed}: water {:.2} m from the deck",
                                level - p.z
                            );
                        }
                    }
                }
            }
        }
    }
}
