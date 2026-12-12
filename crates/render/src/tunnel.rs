//! Tunnels on the endless road: concrete tubes with portals, a walkway each side, dashed strips of sodium light
//! along the ceiling (they strobe past at speed) and green exit signs. Where they are comes from
//! [`apex_spec::tunnel`], which the physics shares, so cars hit the walls drawn here.

use glam::{Quat, Vec3};

use apex_spec::endless::{RoadPoint, STEP};

use crate::mesh::MeshData;
use crate::street::{StreetLamp, SODIUM};

pub use apex_spec::tunnel::{inside, tunnels, MAX_LEN};
use apex_spec::tunnel::{HALF, ROAD_HALF, ROOF};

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
