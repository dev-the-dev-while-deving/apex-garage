//! Tunnels on the endless road: concrete tubes with portals, a walkway each side, dashed strips of sodium light
//! along the ceiling (they strobe past at speed) and green exit signs. Only scenery: the physics does not know
//! about them. Where they are is a pure function of the seed and the road, so every build of a chunk agrees.

use glam::{Quat, Vec3};

use apex_spec::endless::{Biome, Endless, RoadPoint, EDGE, ROAD_WIDTH, STEP};

use crate::landmarks::{hash, unit};
use crate::mesh::MeshData;
use crate::street::{StreetLamp, SODIUM};

/// One tunnel at most in each stretch of this length, m.
const CELL: f64 = 1100.0;
/// Longest tunnel, m (the road ahead is always generated at least this far past a chunk being built).
pub const MAX_LEN: f64 = 520.0;
/// Inside half width, wall to wall, m.
const HALF: f32 = EDGE as f32 + 1.4;
/// Half the asphalt width, m: the walkways start at its edge.
const ROAD_HALF: f32 = ROAD_WIDTH as f32 / 2.0;
/// Ceiling height above the road, m.
const ROOF: f32 = 6.4;
/// Tightest bend a tunnel takes, 1/m of curvature.
const MAX_CURVATURE: f64 = 1.0 / 90.0;

/// Chance of a tunnel in a stretch: most often through mountains and under the city; never across open plains.
fn chance(b: Biome) -> f32 {
    match b {
        Biome::Alpine | Biome::Pass | Biome::Ghat | Biome::Canyon => 0.7,
        Biome::City => 0.5,
        Biome::Forest => 0.5,
        Biome::Meadow | Biome::Desert => 0.0,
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
        let biome = e.biome(p.pos[0]);
        if unit(h, 0) > chance(biome) {
            continue;
        }
        if biome != Biome::City
            && ![0.25, 0.5, 0.75]
                .iter()
                .all(|t| under_hill(e, start + len * t))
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

/// The tunnel parts along chunk samples `pts`: solid parts into `lit`, light strips and signs into `glow`, and
/// the ceiling lamps into `lamps`.
pub fn build(
    pts: &[RoadPoint],
    tunnels: &[(f64, f64)],
    lit: &mut MeshData,
    glow: &mut MeshData,
    lamps: &mut Vec<StreetLamp>,
) {
    const WALL: [f32; 3] = [0.30, 0.30, 0.32];
    const DADO: [f32; 3] = [0.55, 0.54, 0.50];
    const ROOF_C: [f32; 3] = [0.17, 0.17, 0.19];
    const PORTAL: [f32; 3] = [0.38, 0.37, 0.35];
    for w in pts.windows(2) {
        let (p, q) = (w[0], w[1]);
        let s = (p.s + q.s) * 0.5;
        if !inside(tunnels, s, 0.0) {
            continue;
        }
        let a = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32);
        let b = Vec3::new(q.pos[0] as f32, q.pos[1] as f32, q.z as f32);
        let mid = (a + b) * 0.5;
        let along = b - a;
        let len = along.length() + 0.08;
        let f = along.normalize_or(Vec3::X);
        let left = Vec3::new(-f.y, f.x, 0.0);
        let rot = Quat::from_rotation_arc(Vec3::X, f);
        let k = (s / STEP).floor() as i64;
        for side in [-1.0f32, 1.0] {
            let o = left * side;
            // Wall, a pale band along its foot, and a raised walkway.
            lit.push_box(
                Vec3::new(len, 0.8, ROOF + 2.0),
                rot,
                mid + o * (HALF + 0.4) + Vec3::Z * (ROOF * 0.5 - 1.0),
                WALL,
            );
            lit.push_box(
                Vec3::new(len, 0.1, 1.3),
                rot,
                mid + o * (HALF - 0.02) + Vec3::Z * 0.95,
                DADO,
            );
            lit.push_box(
                Vec3::new(len, HALF - ROAD_HALF + 0.1, 0.8),
                rot,
                mid + o * ((HALF + ROAD_HALF) * 0.5) + Vec3::Z * 0.0,
                [0.34, 0.31, 0.28],
            );
            // Light strips high on each side of the ceiling: two segments lit, one dark.
            if k.rem_euclid(3) != 0 {
                glow.push_box(
                    Vec3::new(len, 0.4, 0.12),
                    rot,
                    mid + o * (HALF - 1.2) + Vec3::Z * (ROOF - 0.12),
                    [1.0, 0.64, 0.3],
                );
            }
        }
        lit.push_box(
            Vec3::new(len, HALF * 2.0 + 1.6, 0.7),
            rot,
            mid + Vec3::Z * (ROOF + 0.35),
            ROOF_C,
        );
        // Wall panel joints every 4 m, dark lines down the tiles.
        let at = |every: f64| (p.s / every).floor() != (q.s / every).floor();
        if at(4.0) {
            for side in [-1.0f32, 1.0] {
                lit.push_box(
                    Vec3::new(0.12, 0.06, ROOF - 0.6),
                    rot,
                    b + left * side * (HALF - 0.01) + Vec3::Z * (ROOF * 0.5 + 0.1),
                    [0.16, 0.16, 0.18],
                );
            }
        }
        // Ceiling lamps every 12 m, alternating sides; a green exit sign every 60 m.
        if at(12.0) {
            let side = if (q.s / 12.0).floor() as i64 % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            let head = b + left * side * (HALF - 1.2) + Vec3::Z * (ROOF - 0.4);
            lamps.push(StreetLamp {
                foot: head,
                head,
                color: SODIUM,
                reach: 13.0,
            });
        }
        if at(60.0) {
            for side in [-1.0f32, 1.0] {
                glow.push_box(
                    Vec3::new(1.2, 0.12, 0.5),
                    rot,
                    b + left * side * (HALF - 0.05) + Vec3::Z * 2.6,
                    [0.2, 1.0, 0.45],
                );
            }
        }
    }
    // Portals: a concrete face round each mouth.
    for &(a, b) in tunnels {
        for at in [a, b] {
            let Some(p) = pts
                .windows(2)
                .find(|w| w[0].s <= at && w[1].s > at)
                .map(|w| w[0])
            else {
                continue;
            };
            let c = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32);
            let f = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
            let left = Vec3::new(-f.y, f.x, 0.0);
            let rot = Quat::from_rotation_arc(Vec3::X, f);
            for side in [-1.0f32, 1.0] {
                lit.push_box(
                    Vec3::new(1.6, 16.0, 18.0),
                    rot,
                    c + left * side * (HALF + 0.8 + 8.0) + Vec3::Z * 5.0,
                    PORTAL,
                );
            }
            lit.push_box(
                Vec3::new(1.6, HALF * 2.0 + 2.0, 9.0),
                rot,
                c + Vec3::Z * (ROOF + 4.5),
                PORTAL,
            );
            // A lit band over the mouth.
            glow.push_box(
                Vec3::new(1.7, HALF * 1.2, 0.3),
                rot,
                c + Vec3::Z * (ROOF + 0.9),
                [1.0, 0.8, 0.45],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                assert!(!matches!(e.biome(p.pos[0]), Biome::Meadow | Biome::Desert));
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
        // About one every 10 km or better.
        assert!(total >= 24, "{total} tunnels in 240 km");
    }
}
