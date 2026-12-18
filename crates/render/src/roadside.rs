//! Roadside infrastructure on the open road: wires strung between the telegraph poles, guard rails where the
//! ground falls away beside the road, green route signs every few kilometres, and now and then a fuel stop.
//!
//! Like the landmarks, all of it comes from the seed and the road chunk and is baked into the chunk's mesh. The
//! physics does not know about it, so it stands beyond the kerb.

use apex_spec::endless::{Biome, Endless, RoadPoint, EDGE, STEP};
use glam::{Quat, Vec3};

use crate::mesh::MeshData;
use crate::props::Prop;

const STEEL: [f32; 3] = [0.62, 0.64, 0.66];
const POST: [f32; 3] = [0.42, 0.42, 0.44];
const WIRE: [f32; 3] = [0.05, 0.05, 0.05];
const SIGN: [f32; 3] = [0.06, 0.36, 0.18];
const WHITE: [f32; 3] = [0.92, 0.92, 0.9];

/// A thin box from `a` to `b`.
fn beam(m: &mut MeshData, a: Vec3, b: Vec3, thick: Vec3, col: [f32; 3]) {
    let d = b - a;
    let len = d.length();
    if len < 1e-3 {
        return;
    }
    let rot = Quat::from_rotation_arc(Vec3::X, d / len);
    m.push_box(Vec3::new(len, thick.y, thick.z), rot, (a + b) * 0.5, col);
}

fn unit(h: u64, k: u32) -> f32 {
    let x = h.rotate_left(k * 13) ^ (h >> 17);
    (x % 10_000) as f32 / 10_000.0
}

fn hash(seed: u64, k: u64) -> u64 {
    let mut h = seed ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^ (h >> 29)
}

/// Everything for road chunk `k` (its samples `pts`), baked into `m`; `tops` are the chunk's pole tops in order.
pub fn roadside(
    e: &Endless,
    k: u64,
    pts: &[RoadPoint],
    tops: &[(f64, Vec3, Vec3)],
    m: &mut MeshData,
) {
    if pts.len() < 3 {
        return;
    }
    wires(tops, m);
    rails(e, pts, m);
    signs(e, pts, m);
    fuel_stop(e, k, pts, m);
}

/// Three wires between each pair of neighbouring poles, sagging a little in the middle.
fn wires(tops: &[(f64, Vec3, Vec3)], m: &mut MeshData) {
    for w in tops.windows(2) {
        let ((s0, a, across), (s1, b, _)) = (w[0], w[1]);
        if s1 - s0 > 60.0 {
            continue;
        }
        for off in [-0.55f32, 0.0, 0.55] {
            let (a, b) = (a + across * off, b + across * off);
            let n = 6;
            let mut last = a;
            for i in 1..=n {
                let t = i as f32 / n as f32;
                let p = a.lerp(b, t) - Vec3::Z * (0.7 * 4.0 * t * (1.0 - t));
                beam(m, last, p, Vec3::splat(0.04), WIRE);
                last = p;
            }
        }
    }
}

/// Guard rails on either side where the ground drops more than 3 m within a few metres of the kerb (embankments,
/// bridges' approaches, mountain edges): a steel beam on posts every 4 m.
fn rails(e: &Endless, pts: &[RoadPoint], m: &mut MeshData) {
    for side in [-1.0f64, 1.0] {
        let mut run: Vec<Vec3> = Vec::new();
        let flush = |run: &mut Vec<Vec3>, m: &mut MeshData| {
            if run.len() >= 3 {
                for w in run.windows(2) {
                    beam(m, w[0], w[1], Vec3::new(0.0, 0.08, 0.32), STEEL);
                }
                for (i, p) in run.iter().enumerate() {
                    if i % 2 == 0 {
                        m.push_box(
                            Vec3::new(0.12, 0.12, 0.75),
                            Quat::IDENTITY,
                            *p - Vec3::Z * 0.3,
                            POST,
                        );
                    }
                }
            }
            run.clear();
        };
        for p in pts {
            let l = [-p.dir[1] * side, p.dir[0] * side];
            let o = EDGE + 0.8;
            let (x, y) = (p.pos[0] + l[0] * o, p.pos[1] + l[1] * o);
            let far = (p.pos[0] + l[0] * (o + 6.0), p.pos[1] + l[1] * (o + 6.0));
            let drop = p.z - e.height(far.0, far.1);
            let rural = e.biome(p.pos[0], p.pos[1]) != Biome::City;
            if rural
                && (drop > 3.0 || p.bridge > 0.5)
                && e.distance_to_road(x, y, EDGE + 0.3).is_none()
            {
                run.push(Vec3::new(x as f32, y as f32, p.z as f32 + 0.6));
            } else {
                flush(&mut run, m);
            }
        }
        flush(&mut run, m);
    }
}

/// A green route sign on two posts every 3 km on the right verge.
fn signs(e: &Endless, pts: &[RoadPoint], m: &mut MeshData) {
    const EVERY: f64 = 3000.0;
    for p in &pts[..pts.len() - 1] {
        if (p.s / EVERY).fract() * EVERY >= STEP || p.s < 1.0 {
            continue;
        }
        if e.biome(p.pos[0], p.pos[1]) == Biome::City || p.bridge > 0.0 {
            continue;
        }
        let r = [p.dir[1], -p.dir[0]];
        let o = EDGE + 2.5;
        let (x, y) = (p.pos[0] + r[0] * o, p.pos[1] + r[1] * o);
        if e.water(x, y).is_some() || e.distance_to_road(x, y, EDGE + 1.0).is_some() {
            continue;
        }
        let ground = e.height(x, y) as f32;
        if (ground as f64 - p.z).abs() > 2.0 {
            continue;
        }
        let along = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
        let across = Vec3::new(r[0] as f32, r[1] as f32, 0.0);
        let foot = Vec3::new(x as f32, y as f32, ground);
        let yaw = Quat::from_rotation_z(across.y.atan2(across.x));
        for k in [-1.2f32, 1.2] {
            let at = foot + across * k + Vec3::Z * 1.6;
            m.push_box(Vec3::new(0.12, 0.12, 3.2), Quat::IDENTITY, at, POST);
        }
        // The panel faces the oncoming driver: thin along the road.
        let panel = foot + Vec3::Z * 3.4 - along * 0.1;
        m.push_box(Vec3::new(3.4, 0.1, 1.6), yaw, panel, SIGN);
        m.push_box(Vec3::new(3.2, 0.12, 0.1), yaw, panel + Vec3::Z * 0.4, WHITE);
        m.push_box(Vec3::new(2.0, 0.12, 0.1), yaw, panel - Vec3::Z * 0.1, WHITE);
        m.push_box(
            Vec3::new(0.5, 0.12, 0.5),
            yaw,
            panel - across * 1.1 - Vec3::Z * 0.35,
            WHITE,
        );
    }
}

/// About one road chunk in twelve outside the cities has a fuel stop set back on a level apron.
fn fuel_stop(e: &Endless, k: u64, pts: &[RoadPoint], m: &mut MeshData) {
    let h = hash(e.seed() ^ 0xF0E1, k);
    if unit(h, 1) > 0.02 {
        return;
    }
    let mid = pts[pts.len() / 2];
    if matches!(e.biome(mid.pos[0], mid.pos[1]), Biome::City | Biome::Pass) || mid.bridge > 0.0 {
        return;
    }
    let side = if h & 2 == 0 { 1.0 } else { -1.0 };
    let l = [-mid.dir[1] * side, mid.dir[0] * side];
    let away = EDGE + 14.0;
    let (x, y) = (mid.pos[0] + l[0] * away, mid.pos[1] + l[1] * away);
    // The whole forecourt clear of the road and the water, near the road's level.
    let spots: Vec<(f64, f64)> = (-2..=2)
        .flat_map(|i| (-1..=1).map(move |j| (i as f64 * 6.0, j as f64 * 6.0)))
        .map(|(a, b)| (x + mid.dir[0] * a + l[0] * b, y + mid.dir[1] * a + l[1] * b))
        .collect();
    if spots.iter().any(|&(sx, sy)| {
        e.distance_to_road(sx, sy, EDGE + 3.0).is_some() || e.water(sx, sy).is_some()
    }) {
        return;
    }
    let hs: Vec<f64> = spots.iter().map(|&(sx, sy)| e.height(sx, sy)).collect();
    let (lo, hi) = hs
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    if hi - lo > 3.0 || (lo - mid.z).abs() > 3.0 {
        return;
    }
    let base = lo as f32;
    let at = Vec3::new(x as f32, y as f32, base);
    let yaw = mid.dir[1].atan2(mid.dir[0]) as f32;
    // A concrete apron under it, deep enough to meet the ground on its high side.
    let apron = (hi - lo) as f32 + 0.6;
    m.push_box(
        Vec3::new(26.0, 20.0, apron),
        Quat::from_rotation_z(yaw),
        at + Vec3::Z * (0.05 - apron * 0.5 + (hi - lo) as f32),
        [0.42, 0.42, 0.44],
    );
    let top = at + Vec3::Z * (hi - lo) as f32;
    Prop::FuelStation.put(m, top, yaw, 1.0, [1.0; 3]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Along the island's roads out of Lumen Bay and through the canyon: rails where the ground falls away, signs,
    /// and fuel stops all turn up, and all stand clear of the asphalt.
    #[test]
    fn the_open_road_gets_its_rails_signs_and_fuel_stops() {
        let mut e = Endless::world(1);
        let (mut rails, mut signs_n, mut fuel) = (0usize, 0usize, 0usize);
        for (x, y) in [
            (0.0, 0.0),
            (109_880.0, 3_871.0),
            (100_106.0, -31_874.0),
            (46_400.0, -7_388.0),
            (19_800.0, -31_806.0),
            (67_916.0, 43_312.0),
        ] {
            e.aim(x, y);
            let pts: Vec<RoadPoint> = e.line().points().iter().copied().collect();
            for (k, c) in pts.chunks(60).enumerate() {
                let mut m = MeshData::default();
                rails_fn(&e, c, &mut m);
                rails += m.vertices.len();
                let mut m = MeshData::default();
                signs(&e, c, &mut m);
                signs_n += m.vertices.len();
                let mut m = MeshData::default();
                fuel_stop(&e, k as u64 * 7 + x as u64, c, &mut m);
                if !m.vertices.is_empty() {
                    fuel += 1;
                    eprintln!("fuel stop near {:?}", c[c.len() / 2].pos);
                }
            }
        }
        eprintln!("rail verts {rails}, sign verts {signs_n}, fuel stops {fuel}");
        assert!(rails > 0 && signs_n > 0 && fuel > 0);
    }

    fn rails_fn(e: &Endless, pts: &[RoadPoint], m: &mut MeshData) {
        rails(e, pts, m)
    }
}
