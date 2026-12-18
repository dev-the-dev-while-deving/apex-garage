//! The procedural landmark kit: hamlets of houses built from parts, wind farms and radio masts, so the country
//! between the signature landmarks never repeats.
//!
//! A house is a body, a roof, a chimney or not, a porch or not and a row of windows, some of them lit. How a land
//! builds its houses (walls, roof shape and colour, storeys, how warm the windows glow) is drawn per world from
//! the seed, so the farmhouses of one world's meadows differ from the next world's. Scenery only: kept clear of the
//! road, like the other landmarks.

use apex_spec::endless::{Biome, Endless, RoadPoint, EDGE};
use glam::{Quat, Vec3};

use crate::landmarks::{hash, unit, Kit, DARK, STONE, TIMBER, WHITE};
use crate::mesh::MeshData;
use crate::props::Prop;

#[derive(Clone, Copy, PartialEq)]
enum Roof {
    /// A pitched (hipped) roof of the given height per metre of width.
    Pitched(f32),
    /// A flat roof behind a low parapet.
    Flat,
}

/// How one land builds its houses in one world.
#[derive(Clone, Copy)]
struct Style {
    wall: [f32; 3],
    roof_col: [f32; 3],
    roof: Roof,
    storeys: u32,
    window: [f32; 3],
    /// Chance of each window being lit.
    lit: f32,
    stilts: bool,
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The house style of land `b` in world `seed`.
fn style(seed: u64, b: Biome) -> Style {
    let h = hash(seed ^ 0x57_1E, b as u64);
    let pick = |n: u64, k: u32| ((h >> (k * 5)) % n) as usize;
    let walls: &[[f32; 3]] = match b {
        Biome::Desert | Biome::Canyon | Biome::Dunes => {
            &[[0.86, 0.70, 0.50], [0.92, 0.88, 0.80], [0.78, 0.52, 0.36]]
        }
        Biome::Ghat => &[[0.95, 0.78, 0.40], [0.55, 0.78, 0.80], [0.92, 0.62, 0.66]],
        Biome::Forest | Biome::Alpine | Biome::Marsh => &[TIMBER, [0.55, 0.40, 0.26], WHITE],
        Biome::Tundra => &[[0.70, 0.16, 0.12], [0.22, 0.30, 0.42], [0.90, 0.80, 0.30]],
        Biome::Pass | Biome::Volcanic => &[STONE, [0.30, 0.28, 0.27], [0.62, 0.58, 0.52]],
        Biome::SaltFlat => &[[0.72, 0.74, 0.78], WHITE, [0.55, 0.58, 0.62]],
        Biome::Vineyard => &[[0.90, 0.78, 0.55], [0.85, 0.66, 0.42], [0.94, 0.90, 0.82]],
        Biome::Meadow | Biome::City => &[WHITE, [0.86, 0.80, 0.66], [0.66, 0.20, 0.15]],
    };
    let roofs: &[[f32; 3]] = &[
        [0.62, 0.24, 0.16],
        [0.25, 0.26, 0.28],
        [0.40, 0.30, 0.22],
        [0.28, 0.40, 0.30],
    ];
    let flat = matches!(
        b,
        Biome::Desert | Biome::Canyon | Biome::Dunes | Biome::Ghat | Biome::SaltFlat
    );
    let steep = matches!(
        b,
        Biome::Alpine | Biome::Forest | Biome::Tundra | Biome::Marsh
    );
    let roof = if flat && pick(4, 1) != 0 {
        Roof::Flat
    } else if steep {
        Roof::Pitched(0.55 + 0.1 * pick(3, 2) as f32)
    } else {
        Roof::Pitched(0.28 + 0.08 * pick(3, 2) as f32)
    };
    Style {
        wall: walls[pick(walls.len() as u64, 0)],
        roof_col: if b == Biome::Vineyard {
            [0.70, 0.32, 0.18]
        } else {
            roofs[pick(4, 3)]
        },
        roof,
        storeys: 1 + pick(2, 4) as u32,
        window: mix([1.0, 0.72, 0.38], [0.85, 0.9, 1.0], pick(4, 5) as f32 / 6.0),
        lit: 0.35 + 0.15 * pick(4, 6) as f32,
        stilts: b == Biome::Marsh,
    }
}

/// One house in its own frame (front towards the road, -y), its lit windows into `g`.
fn house(k: &mut Kit, g: &mut Kit, st: &Style, h: u64) {
    let w = 6.0 + 4.0 * unit(h, 10);
    let d = 5.0 + 2.5 * unit(h, 11);
    let floor = 2.8;
    let tall = floor * st.storeys as f32;
    let base = if st.stilts {
        for (x, y) in [
            (-w / 2.0 + 0.4, -d / 2.0 + 0.4),
            (w / 2.0 - 0.4, -d / 2.0 + 0.4),
        ]
        .into_iter()
        .chain([
            (-w / 2.0 + 0.4, d / 2.0 - 0.4),
            (w / 2.0 - 0.4, d / 2.0 - 0.4),
        ]) {
            k.block([0.3, 0.3, 1.8], [x, y, -1.0], DARK);
        }
        k.block([w + 1.6, 1.4, 0.15], [0.0, -d / 2.0 - 0.7, 0.8], TIMBER);
        0.8
    } else {
        0.0
    };
    k.block([w, d, tall], [0.0, 0.0, base], st.wall);
    match st.roof {
        Roof::Pitched(pitch) => {
            k.spire(
                4,
                [w + 0.6, d + 0.6],
                d * pitch + 0.8,
                [0.0, 0.0, base + tall],
                st.roof_col,
            );
        }
        Roof::Flat => {
            k.block(
                [w + 0.2, d + 0.2, 0.35],
                [0.0, 0.0, base + tall],
                st.roof_col,
            );
            k.block(
                [w * 0.3, d * 0.3, 1.2],
                [w * 0.2, d * 0.1, base + tall],
                st.wall,
            );
        }
    }
    if unit(h, 12) < 0.6 {
        k.block(
            [0.7, 0.7, 2.6],
            [w * 0.3, d * 0.2, base + tall + 0.4],
            STONE,
        );
    }
    // The door, and a porch roof over it on some.
    k.block([1.0, 0.12, 2.0], [-w * 0.2, -d / 2.0 - 0.06, base], DARK);
    if unit(h, 13) < 0.4 {
        k.block(
            [2.4, 1.4, 0.15],
            [-w * 0.2, -d / 2.0 - 0.7, base + 2.3],
            st.roof_col,
        );
    }
    // Windows across the front, floor by floor: lit ones glow, the rest are dark glass.
    let n = (w / 2.2) as i32;
    for f in 0..st.storeys {
        for i in 0..n {
            let x = -w / 2.0 + (i as f32 + 0.5) * w / n as f32;
            if f == 0 && (x + w * 0.2).abs() < 1.0 {
                continue;
            }
            let at = [x, -d / 2.0 - 0.05, base + 0.9 + f as f32 * floor];
            if unit(h, 20 + f as u64 * 8 + i as u64) < st.lit {
                g.block([1.1, 0.12, 1.3], at, st.window);
            } else {
                k.block([0.9, 0.1, 1.0], at, [0.08, 0.09, 0.12]);
            }
        }
    }
}

/// Whether a footprint of `r` m round `(x, y)` is clear of every road and dry.
fn clear(e: &Endless, x: f64, y: f64, r: f64) -> bool {
    (-1..=1)
        .flat_map(|i| (-1..=1).map(move |j| (i as f64 * r, j as f64 * r)))
        .all(|(dx, dy)| {
            e.distance_to_road(x + dx, y + dy, EDGE + 4.0).is_none()
                && e.water(x + dx, y + dy).is_none()
        })
}

/// The lowest ground under a footprint of `r` m round `(x, y)`, so no corner floats.
fn lowest(e: &Endless, x: f64, y: f64, r: f64) -> f64 {
    (-1..=1)
        .flat_map(|i| (-1..=1).map(move |j| (i as f64 * r, j as f64 * r)))
        .map(|(dx, dy)| e.height(x + dx, y + dy))
        .fold(f64::MAX, f64::min)
}

/// The yaw that turns a landmark's frame (+y away from the road) to face the road from direction `left`.
fn facing(left: [f64; 2]) -> Quat {
    Quat::from_rotation_z(left[1].atan2(left[0]) as f32 - std::f32::consts::FRAC_PI_2)
}

/// A hamlet of one to five houses beside `mid`, on one side of the road.
pub fn hamlet(e: &Endless, mid: &RoadPoint, h: u64, m: &mut MeshData, glow: &mut MeshData) {
    let b = e.biome(mid.pos[0], mid.pos[1]);
    let st = style(e.seed(), b);
    let side = if h & 2 == 0 { 1.0 } else { -1.0 };
    let left = [-mid.dir[1] * side, mid.dir[0] * side];
    let n = 1 + (h >> 8) % 5;
    let away0 = 22.0 + 12.0 * unit(h, 30) as f64;
    for i in 0..n {
        let hi = hash(h, i + 1);
        let along = (i as f64 - (n - 1) as f64 / 2.0) * 15.0 + (unit(hi, 1) as f64 - 0.5) * 5.0;
        let away = away0 + unit(hi, 2) as f64 * 14.0 + if i % 2 == 1 { 10.0 } else { 0.0 };
        let (x, y) = (
            mid.pos[0] + mid.dir[0] * along + left[0] * away,
            mid.pos[1] + mid.dir[1] * along + left[1] * away,
        );
        if !clear(e, x, y, 6.0) {
            continue;
        }
        let ground = lowest(e, x, y, 4.0);
        if (ground - mid.z).abs() > 6.0 {
            continue;
        }
        let yaw = facing(left) * Quat::from_rotation_z((unit(hi, 3) - 0.5) * 0.5);
        let origin = Vec3::new(x as f32, y as f32, ground as f32 - 0.3);
        let mut k = Kit {
            m: &mut *m,
            origin,
            yaw,
            cube: MeshData::unit_box(),
        };
        let mut g = Kit {
            m: &mut *glow,
            origin,
            yaw,
            cube: MeshData::unit_box(),
        };
        house(&mut k, &mut g, &st, hi);
    }
    // Farm country: a barn and sometimes a silo or water tank out behind the houses.
    if matches!(
        b,
        Biome::Meadow | Biome::Vineyard | Biome::Marsh | Biome::Forest
    ) && unit(h, 31) < 0.6
    {
        let along = (unit(h, 32) as f64 - 0.5) * 30.0;
        let away = away0 + 38.0;
        let (x, y) = (
            mid.pos[0] + mid.dir[0] * along + left[0] * away,
            mid.pos[1] + mid.dir[1] * along + left[1] * away,
        );
        if clear(e, x, y, 8.0) {
            let ground = lowest(e, x, y, 5.0);
            if (ground - mid.z).abs() < 8.0 {
                let yaw = facing(left) * Quat::from_rotation_z((unit(h, 33) - 0.5) * 0.6);
                let at = Vec3::new(x as f32, y as f32, ground as f32 - 0.2);
                Prop::Barn.put(m, at, yaw.to_euler(glam::EulerRot::ZYX).0, 1.0, [1.0; 3]);
                let extra = [Prop::Silo, Prop::WaterTower, Prop::Windmill][(h >> 20) as usize % 3];
                let side = yaw * Vec3::X * 10.5;
                if unit(h, 34) < 0.6 && clear(e, x + side.x as f64, y + side.y as f64, 4.0) {
                    extra.put(m, at + side, unit(h, 35) * 6.0, 1.0, [1.0; 3]);
                }
            }
        }
    }
}

/// A row of wind turbines well off the road, a red light on each nacelle; or, in hill country, a radio mast.
pub fn tall_things(e: &Endless, mid: &RoadPoint, h: u64, m: &mut MeshData, glow: &mut MeshData) {
    let b = e.biome(mid.pos[0], mid.pos[1]);
    let side = if h & 4 == 0 { 1.0 } else { -1.0 };
    let left = [-mid.dir[1] * side, mid.dir[0] * side];
    let windy = matches!(
        b,
        Biome::Meadow
            | Biome::SaltFlat
            | Biome::Tundra
            | Biome::Vineyard
            | Biome::Marsh
            | Biome::Desert
            | Biome::Dunes
    );
    let red = [1.0, 0.12, 0.08];
    if windy {
        let n = 3 + (h >> 12) % 4;
        let away = 110.0 + 120.0 * unit(h, 40) as f64;
        for i in 0..n {
            let along = (i as f64 - (n - 1) as f64 / 2.0) * 75.0;
            let (x, y) = (
                mid.pos[0] + mid.dir[0] * along + left[0] * away,
                mid.pos[1] + mid.dir[1] * along + left[1] * away,
            );
            if e.distance_to_road(x, y, 45.0).is_some() || e.water(x, y).is_some() {
                continue;
            }
            let ground = lowest(e, x, y, 2.0) as f32 - 0.5;
            let origin = Vec3::new(x as f32, y as f32, ground);
            let yaw = facing(left);
            let mut k = Kit {
                m: &mut *m,
                origin,
                yaw,
                cube: MeshData::unit_box(),
            };
            let tower = 58.0;
            k.block([2.6, 2.6, tower * 0.5], [0.0, 0.0, 0.0], WHITE);
            k.block([1.8, 1.8, tower * 0.5], [0.0, 0.0, tower * 0.5], WHITE);
            k.block([2.4, 6.0, 2.4], [0.0, 1.0, tower], WHITE);
            let hub = Vec3::new(0.0, -2.2, tower + 1.2);
            let phase = unit(hash(h, i + 77), 0) * std::f32::consts::TAU;
            for blade in 0..3 {
                let a = phase + blade as f32 * std::f32::consts::TAU / 3.0;
                let rot = Quat::from_rotation_y(a);
                k.piece(
                    Vec3::new(1.4, 0.35, 24.0),
                    hub + rot * Vec3::Z * 12.5,
                    rot,
                    WHITE,
                );
            }
            let mut g = Kit {
                m: &mut *glow,
                origin,
                yaw,
                cube: MeshData::unit_box(),
            };
            g.block([0.8, 0.8, 0.6], [0.0, 2.0, tower + 2.4], red);
        }
    } else {
        let away = 60.0 + 80.0 * unit(h, 41) as f64;
        let (x, y) = (mid.pos[0] + left[0] * away, mid.pos[1] + left[1] * away);
        if e.distance_to_road(x, y, 30.0).is_some() || e.water(x, y).is_some() {
            return;
        }
        let ground = lowest(e, x, y, 2.0) as f32 - 0.5;
        let origin = Vec3::new(x as f32, y as f32, ground);
        let mut k = Kit {
            m: &mut *m,
            origin,
            yaw: facing(left),
            cube: MeshData::unit_box(),
        };
        let tall = 70.0;
        for (i, w) in [2.0f32, 1.4, 0.9].iter().enumerate() {
            let z = i as f32 * tall / 3.0;
            k.block([*w, *w, tall / 3.0], [0.0, 0.0, z], [0.75, 0.25, 0.2]);
        }
        k.block([4.0, 3.0, 2.6], [5.0, 0.0, 0.0], [0.6, 0.6, 0.62]);
        let mut g = Kit {
            m: &mut *glow,
            origin,
            yaw: facing(left),
            cube: MeshData::unit_box(),
        };
        for z in [tall * 0.5, tall] {
            g.block([1.2, 1.2, 0.8], [0.0, 0.0, z], red);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worlds_build_their_houses_differently() {
        let looks: std::collections::HashSet<String> = (0..12u64)
            .map(|seed| {
                let s = style(seed, Biome::Meadow);
                format!("{:?} {:?} {}", s.wall, s.roof_col, s.storeys)
            })
            .collect();
        assert!(looks.len() >= 5, "only {} looks in 12 worlds", looks.len());
    }

    #[test]
    fn a_house_has_a_body_a_roof_and_windows() {
        let st = style(3, Biome::Alpine);
        let (mut m, mut glow) = (MeshData::default(), MeshData::default());
        for h in 0..20 {
            let mut k = Kit {
                m: &mut m,
                origin: Vec3::ZERO,
                yaw: Quat::IDENTITY,
                cube: MeshData::unit_box(),
            };
            let mut g = Kit {
                m: &mut glow,
                origin: Vec3::ZERO,
                yaw: Quat::IDENTITY,
                cube: MeshData::unit_box(),
            };
            house(&mut k, &mut g, &st, hash(9, h));
        }
        assert!(m.vertices.len() > 20 * 3 * 24);
        assert!(!glow.vertices.is_empty(), "some windows are lit");
    }
}
