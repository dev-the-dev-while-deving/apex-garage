//! The hidden wonders of the endless world ([`apex_spec::endless::Wonder`]): one big set piece in most regions,
//! off the road, each with a tall glowing beacon so it can be spotted from a junction and steered for.
//!
//! Built from the seed alone, like the landmarks: the same world always has the same wonders in the same places.
//! Scenery only: the physics does not know about them, and they are never built near a road.

use apex_spec::endless::{Discovery, Endless, Wonder};
use glam::{Quat, Vec3};

use crate::landmarks::{Kit, DARK, STONE, WHITE};
use crate::mesh::MeshData;

const ICE: [f32; 3] = [0.70, 0.85, 1.0];
const RED_ROCK: [f32; 3] = [0.62, 0.30, 0.20];
const BARK: [f32; 3] = [0.30, 0.20, 0.13];
const NEEDLES: [f32; 3] = [0.10, 0.30, 0.16];
const LAVA: [f32; 3] = [1.0, 0.42, 0.08];

/// How tall a wonder's beacon stands, m.
pub const BEACON: f32 = 140.0;

/// The colour of a wonder's beacon.
pub fn beacon_colour(w: Wonder) -> [f32; 3] {
    match w {
        Wonder::LavaFountain | Wonder::Meteorite => [1.0, 0.55, 0.2],
        Wonder::IceFall | Wonder::WhaleBones | Wonder::Mirror => [0.6, 0.85, 1.0],
        Wonder::GiantTree | Wonder::Waterfall => [0.45, 1.0, 0.6],
        _ => [1.0, 0.85, 0.5],
    }
}

/// The meshes of wonder `d`: solid (lit) and glowing (unlit) parts.
pub fn wonder(e: &Endless, d: &Discovery) -> (MeshData, MeshData) {
    let mut lit = MeshData::default();
    let mut glow = MeshData::default();
    let z = e.height(d.pos[0], d.pos[1]) as f32;
    let origin = Vec3::new(d.pos[0] as f32, d.pos[1] as f32, z);
    let spin =
        ((d.region.0 * 31 + d.region.1 * 17).rem_euclid(360)) as f32 * std::f32::consts::PI / 180.0;
    let yaw = Quat::from_rotation_z(spin);
    {
        let mut k = Kit {
            m: &mut lit,
            origin,
            yaw,
            cube: MeshData::unit_box(),
        };
        let mut g = Kit {
            m: &mut glow,
            origin,
            yaw,
            cube: MeshData::unit_box(),
        };
        build(d.wonder, &mut k, &mut g);
        // The beacon: a thin shaft of light, brightest at its foot.
        let c = beacon_colour(d.wonder);
        g.block([2.4, 2.4, BEACON * 0.4], [0.0, 0.0, 0.0], c);
        g.block(
            [1.5, 1.5, BEACON * 0.6],
            [0.0, 0.0, BEACON * 0.4],
            c.map(|v| v * 0.8),
        );
    }
    (lit, glow)
}

/// Every piece is sunk 3 m so it stands on a slope without a gap beneath.
const SINK: f32 = -3.0;

fn build(w: Wonder, k: &mut Kit, g: &mut Kit) {
    match w {
        Wonder::StoneCircle => {
            for i in 0..12 {
                let a = i as f32 / 12.0 * std::f32::consts::TAU;
                let (x, y) = (a.cos() * 16.0, a.sin() * 16.0);
                k.block([1.6, 2.4, 8.0], [x, y, SINK], STONE);
                if i % 2 == 0 {
                    let b = (i as f32 + 1.0) / 12.0 * std::f32::consts::TAU;
                    let (mx, my) = ((a.cos() + b.cos()) * 8.0, (a.sin() + b.sin()) * 8.0);
                    k.block([3.2, 2.6, 1.0], [mx, my, 5.0], STONE);
                }
            }
            k.block([3.0, 1.6, 4.0], [0.0, 0.0, SINK], STONE);
        }
        Wonder::GiantTree => {
            k.block([5.0, 5.0, 34.0], [0.0, 0.0, SINK], BARK);
            for (i, (w, h)) in [(36.0, 22.0), (28.0, 18.0), (18.0, 16.0)]
                .iter()
                .enumerate()
            {
                k.spire(8, [*w, *w], *h, [0.0, 0.0, 14.0 + i as f32 * 11.0], NEEDLES);
            }
            for i in 0..6 {
                let a = i as f32 / 6.0 * std::f32::consts::TAU;
                k.block(
                    [9.0, 1.4, 1.4],
                    [a.cos() * 4.0, a.sin() * 4.0, SINK + 2.6],
                    BARK,
                );
            }
        }
        Wonder::Meteorite => {
            for i in 0..16 {
                let a = i as f32 / 16.0 * std::f32::consts::TAU;
                k.block(
                    [7.0, 5.0, 5.0],
                    [a.cos() * 26.0, a.sin() * 26.0, SINK],
                    RED_ROCK,
                );
            }
            k.block([9.0, 8.0, 9.0], [0.0, 0.0, SINK], DARK);
            for i in 0..5 {
                let a = i as f32 * 1.3;
                g.block(
                    [0.5, 3.0, 0.5],
                    [a.cos() * 3.0, a.sin() * 3.0, 3.0 + i as f32],
                    LAVA,
                );
            }
        }
        Wonder::IceFall => {
            k.block([46.0, 14.0, 44.0], [0.0, 12.0, SINK], STONE);
            for i in 0..9 {
                let x = -16.0 + i as f32 * 4.0;
                let h = 18.0 + (i * 7 % 5) as f32 * 5.0;
                k.block([3.0, 2.0, h], [x, 4.0, 40.0 - h], ICE);
                k.block([1.2, 1.0, 5.0], [x, 4.0, 35.0 - h], ICE);
            }
        }
        Wonder::Waterfall => {
            k.block([40.0, 14.0, 48.0], [0.0, 14.0, SINK], DARK);
            g.block([7.0, 1.0, 46.0], [0.0, 6.6, 0.0], [0.55, 0.65, 0.75]);
            k.block(
                [16.0, 12.0, 1.5],
                [0.0, -2.0, SINK + 2.6],
                [0.15, 0.25, 0.35],
            );
            k.block([5.0, 5.0, 5.0], [-14.0, -6.0, SINK], WHITE);
            k.spire(4, [5.5, 5.5], 4.0, [-14.0, -6.0, 2.0], RED_ROCK);
        }
        Wonder::Monastery => {
            k.block([30.0, 24.0, 22.0], [0.0, 0.0, SINK], STONE);
            for (i, (w, h)) in [(20.0, 8.0), (14.0, 7.0), (8.0, 6.0)].iter().enumerate() {
                let base = 19.0 + i as f32 * 8.0;
                k.block([*w, *w * 0.7, *h], [0.0, 0.0, base], WHITE);
                k.block(
                    [*w + 2.0, *w * 0.7 + 2.0, 0.8],
                    [0.0, 0.0, base + h],
                    RED_ROCK,
                );
                for x in [-0.3, 0.0, 0.3] {
                    g.block(
                        [1.0, 0.2, 1.4],
                        [x * w, -w * 0.35 - 0.1, base + 3.0],
                        [1.0, 0.75, 0.35],
                    );
                }
            }
            k.spire(8, [3.0, 3.0], 6.0, [0.0, 0.0, 43.0], [0.9, 0.7, 0.2]);
        }
        Wonder::Arch => {
            k.block([9.0, 7.0, 30.0], [-17.0, 0.0, SINK], RED_ROCK);
            k.block([9.0, 7.0, 30.0], [17.0, 0.0, SINK], RED_ROCK);
            k.block([44.0, 7.0, 8.0], [0.0, 0.0, 25.0], RED_ROCK);
            k.block([30.0, 6.0, 3.0], [0.0, 0.0, 22.5], RED_ROCK);
        }
        Wonder::BuriedShip => {
            let wood = [0.35, 0.24, 0.16];
            for i in 0..8 {
                let x = -21.0 + i as f32 * 6.0;
                let h = 6.0 + (4.0 - (i as f32 - 3.5).abs()) * 1.5;
                k.block([6.2, 9.0 - (i as f32 - 3.5).abs(), h], [x, 0.0, SINK], wood);
            }
            k.block([1.0, 1.0, 24.0], [-6.0, 0.0, 4.0], wood);
            k.block([1.0, 1.0, 18.0], [8.0, 0.0, 4.0], wood);
            k.block([0.5, 12.0, 0.5], [-6.0, 0.0, 20.0], wood);
            k.block([0.2, 9.0, 7.0], [-5.6, 0.0, 12.0], [0.75, 0.70, 0.60]);
        }
        Wonder::Mirror => {
            k.block([2.0, 2.0, 1.0], [0.0, 0.0, SINK + 2.6], DARK);
            g.block([22.0, 0.6, 30.0], [0.0, 0.0, 0.6], [0.35, 0.42, 0.55]);
            k.block([23.0, 0.8, 1.0], [0.0, 0.3, 30.6], DARK);
        }
        Wonder::LavaFountain => {
            k.spire(8, [50.0, 50.0], 26.0, [0.0, 0.0, SINK], DARK);
            g.block([4.0, 4.0, 30.0], [0.0, 0.0, 20.0], LAVA);
            for i in 0..6 {
                let a = i as f32 / 6.0 * std::f32::consts::TAU;
                g.block(
                    [2.0, 2.0, 2.0],
                    [a.cos() * 6.0, a.sin() * 6.0, 44.0 + (i % 3) as f32 * 3.0],
                    LAVA,
                );
                g.block(
                    [1.5, 9.0, 0.4],
                    [a.cos() * 12.0, a.sin() * 12.0, 14.0 - i as f32],
                    LAVA.map(|v| v * 0.7),
                );
            }
        }
        Wonder::SunkenChurch => {
            // A stone church drowned to its windows: nave and tower standing out of a pool, a lamp still lit.
            k.block([30.0, 30.0, 0.4], [0.0, 0.0, -0.6], [0.05, 0.08, 0.12]);
            k.block([10.0, 22.0, 9.0], [0.0, 0.0, SINK], STONE);
            k.spire(4, [6.0, 12.0], 6.0, [0.0, 0.0, 6.0], DARK);
            k.block([6.0, 6.0, 24.0], [0.0, -14.0, SINK], STONE);
            k.spire(4, [6.0, 6.0], 12.0, [0.0, -14.0, 21.0], DARK);
            g.block([1.2, 6.2, 2.0], [0.0, -14.0, 15.0], [1.0, 0.8, 0.45]);
            for y in [-5.0f32, 0.0, 5.0] {
                g.block([10.2, 1.0, 1.6], [0.0, y, 2.0], [0.9, 0.7, 0.4]);
            }
        }
        Wonder::CastleRuin => {
            // A broken curtain wall on a crest, four towers of uneven height, the keep's windows lit.
            for (i, (x, y)) in [
                (-18.0f32, -18.0f32),
                (18.0, -18.0),
                (18.0, 18.0),
                (-18.0, 18.0),
            ]
            .into_iter()
            .enumerate()
            {
                let tall = [22.0, 14.0, 18.0, 9.0][i];
                k.block([7.0, 7.0, tall], [x, y, SINK], STONE);
                for c in [-2.5f32, 0.0, 2.5] {
                    k.block([1.4, 7.0, 1.6], [x + c, y, SINK + tall], STONE);
                }
            }
            for (a, b, len, along_x) in [
                (0.0f32, -18.0f32, 30.0f32, true),
                (18.0, 0.0, 30.0, false),
                (0.0, 18.0, 18.0, true),
                (-18.0, 0.0, 30.0, false),
            ] {
                let size = if along_x {
                    [len, 2.4, 9.0]
                } else {
                    [2.4, len, 9.0]
                };
                k.block(size, [a, b, SINK], [0.5, 0.48, 0.45]);
            }
            k.block([12.0, 12.0, 26.0], [0.0, 0.0, SINK], [0.52, 0.5, 0.47]);
            for z in [8.0f32, 14.0] {
                g.block([1.0, 12.2, 1.4], [0.0, 0.0, z], [1.0, 0.75, 0.4]);
            }
        }
        Wonder::WhaleBones => {
            for i in 0..9 {
                let x = -20.0 + i as f32 * 5.0;
                let r = 9.0 - (i as f32 - 4.0).abs() * 0.8;
                for s in [-1.0f32, 1.0] {
                    k.block([0.9, 0.9, r * 1.4], [x, s * r * 0.5, SINK], WHITE);
                    k.block(
                        [0.9, r * 0.6, 0.9],
                        [x, s * r * 0.25, SINK + r * 1.4],
                        WHITE,
                    );
                }
            }
            k.block([44.0, 1.4, 1.4], [0.0, 0.0, SINK + 2.8], WHITE);
            k.block([7.0, 6.0, 4.0], [24.0, 0.0, SINK], WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wonder_has_a_body_and_a_beacon() {
        let e = Endless::new(5);
        for (n, w) in Wonder::ALL.into_iter().enumerate() {
            let d = Discovery {
                region: (n as i64, 3),
                pos: [n as f64 * 300.0, 2000.0],
                wonder: w,
            };
            let (lit, glow) = wonder(&e, &d);
            assert!(lit.vertices.len() > 20, "{w:?} has no body");
            let top = glow
                .vertices
                .iter()
                .map(|v| v.pos[2])
                .fold(f32::MIN, f32::max);
            assert!(
                top > e.height(d.pos[0], d.pos[1]) as f32 + BEACON * 0.9,
                "{w:?} beacon"
            );
        }
    }
}
