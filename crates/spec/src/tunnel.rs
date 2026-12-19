//! Tunnels on the endless road: where they are, a pure function of the seed and the road, so the renderer (which
//! draws them) and the physics (whose cars hit their walls) always agree.

use crate::endless::{Biome, Endless, EDGE, ROAD_WIDTH};

/// A well-mixed hash of `a` under `seed`.
pub fn hash(seed: u64, a: u64) -> u64 {
    let mut h = seed ^ a.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^ (h >> 33)
}

/// A number in 0..1 from `h`, a different one for each `n`.
pub fn unit(h: u64, n: u64) -> f32 {
    (hash(h, n) >> 40) as f32 / (1u64 << 24) as f32
}

/// One tunnel at most in each stretch of this length, m.
const CELL: f64 = 1100.0;
/// Longest tunnel, m (the road ahead is always generated at least this far past a chunk being built).
pub const MAX_LEN: f64 = 520.0;
/// Inside half width, wall to wall, m.
pub const HALF: f32 = EDGE as f32 + 1.4;
/// Half the asphalt width, m: the walkways start at its edge.
pub const ROAD_HALF: f32 = ROAD_WIDTH as f32 / 2.0;
/// Ceiling height above the road, m.
pub const ROOF: f32 = 6.4;
/// Tightest bend a tunnel takes, 1/m of curvature.
const MAX_CURVATURE: f64 = 1.0 / 90.0;

/// Chance of a tunnel in a stretch: most often through mountains and under the city; never across open plains.
fn chance(b: Biome) -> f32 {
    match b {
        Biome::Alpine | Biome::Pass | Biome::Ghat | Biome::Canyon => 0.7,
        Biome::City => 0.5,
        Biome::Forest => 0.5,
        Biome::Meadow | Biome::Desert => 0.0,
        Biome::Volcanic | Biome::Tundra => 0.4,
        Biome::Dunes | Biome::SaltFlat => 0.0,
        Biome::Marsh => 0.0,
        Biome::Vineyard => 0.3,
    }
}

/// Whether the land rises well above the road beside `s`, so a tunnel goes into a hillside rather than standing
/// on open ground (the city's underpasses don't need it).
fn under_hill(e: &Endless, s: f64) -> bool {
    let Some(p) = e.at(s) else {
        return false;
    };
    let left = [-p.dir[1], p.dir[0]];
    let rise = |side: f64| {
        [25.0, 40.0]
            .iter()
            .map(|o| e.land(p.pos[0] + left[0] * o * side, p.pos[1] + left[1] * o * side) - p.z)
            .fold(f64::MAX, f64::min)
    };
    rise(1.0).max(rise(-1.0)) > 4.0
}

/// The tunnels overlapping `a..b` (distance along the road, m), as `(start, end)` ranges.
pub fn tunnels(e: &Endless, a: f64, b: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let c0 = ((a - MAX_LEN - 600.0) / CELL).floor().max(1.0) as u64;
    let c1 = (b / CELL).floor().max(0.0) as u64;
    for c in c0..=c1 {
        let h = hash(e.seed() ^ 0x7E11, c);
        let start = c as f64 * CELL + 100.0 + unit(h, 1) as f64 * (CELL - MAX_LEN - 200.0);
        let len = 200.0 + unit(h, 2) as f64 * (MAX_LEN - 200.0);
        let end = start + len;
        if end < a || start > b {
            continue;
        }
        let Some(p) = e.at(start) else {
            continue;
        };
        let biome = e.biome(p.pos[0], p.pos[1]);
        if unit(h, 0) > chance(biome) {
            continue;
        }
        // An open-world city's streets cross at grade: a city tunnel there would bury the streets across it.
        if biome == Biome::City
            && [0.0, 0.5, 1.0].iter().any(|t| {
                e.at(start + len * t)
                    .is_some_and(|q| crate::city::zone(e, q.pos[0], q.pos[1]).is_some())
            })
        {
            continue;
        }
        if biome != Biome::City
            && ![0.25, 0.5, 0.75]
                .iter()
                .all(|t| under_hill(e, start + len * t))
        {
            continue;
        }
        // Never over a junction, where the other leg would run out through the wall.
        if e.spurs()
            .any(|sp| sp.1.s > start - 150.0 && sp.1.s < end + 700.0)
        {
            continue;
        }
        // Only on a steady road: no hairpins or tight bends inside, or just outside the portals.
        let mut s = start - 30.0;
        let mut ok = true;
        while s <= end + 30.0 {
            if let Some(q) = e.at(s) {
                if q.hairpin || q.curvature.abs() > MAX_CURVATURE {
                    ok = false;
                    break;
                }
            }
            s += 10.0;
        }
        if ok {
            out.push((start, end));
        }
    }
    out
}

/// Whether distance `s` along the road is inside one of `tunnels`, with `margin` m to spare.
pub fn inside(tunnels: &[(f64, f64)], s: f64, margin: f64) -> bool {
    tunnels
        .iter()
        .any(|&(a, b)| s >= a - margin && s <= b + margin)
}

/// A tunnel's walls at a point: `d` is the signed distance from the road's centreline (positive to the left),
/// and the raised walkway each side starts at the asphalt edge. How far through the walkway's face the point is,
/// m, and the side it is on (1 left, -1 right), when it is through.
pub fn wall_depth(d: f64) -> Option<(f64, f64)> {
    let depth = d.abs() - ROAD_HALF as f64;
    (depth > 0.0).then_some((depth, d.signum()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::endless::STEP;

    #[test]
    fn tunnels_come_round_on_steady_road_and_never_on_open_plains() {
        let mut total = 0;
        for seed in [1u64, 2, 3, 2024] {
            let mut e = Endless::new(seed);
            e.ensure(62_000.0);
            let t = tunnels(&e, 0.0, 60_000.0);
            eprintln!(
                "seed {seed}: {} tunnels {:?}",
                t.len(),
                t.iter().map(|x| x.0 as i64).collect::<Vec<_>>()
            );
            total += t.len();
            for &(a, b) in &t {
                assert!(b - a <= MAX_LEN + 1.0);
                let p = e.at(a).unwrap();
                assert!(!matches!(
                    e.biome(p.pos[0], p.pos[1]),
                    Biome::Meadow | Biome::Desert
                ));
                let mut s = a;
                while s < b {
                    assert!(!e.at(s).unwrap().hairpin, "hairpin in a tunnel at {s}");
                    s += STEP;
                }
            }
            // Asking about part of the road finds the same tunnels.
            let some = tunnels(&e, 20_000.0, 30_000.0);
            assert!(some.iter().all(|x| t.contains(x)));
        }
        // About one every 10-12 km (how many depends on how much hill country the seeds' climates hold).
        assert!(total >= 20, "{total} tunnels in 240 km");
    }
}
