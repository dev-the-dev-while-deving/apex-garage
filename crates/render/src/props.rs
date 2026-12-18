//! Props from free (CC0) model packs, baked into `assets/props.bin` by the `asset_shots` example (`bake` mode):
//! countryside trees, rocks and farm buildings, city cars and street furniture, harbour containers and ships.
//! Sources and licences: `assets/free/CREDITS.md` and `assets/free/LIBRARY.md`.
//!
//! Each prop is a vertex-coloured mesh in metres, centred on its footprint with its base at z = 0; long things
//! (cars, containers, ships, benches) run along +x. They are baked into land and city meshes, so they cost no
//! draw calls of their own.

use std::sync::OnceLock;

use glam::{Mat4, Quat, Vec3};

use crate::mesh::{MeshData, Vertex};

/// Every prop, in the order they are baked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prop {
    Pine,
    PineTall,
    PineSnowy,
    Broadleaf,
    BroadleafLarge,
    Tropical,
    Palm,
    DeadTree,
    Cactus,
    Bush,
    BushDry,
    Rock,
    RockLarge,
    RockSnowy,
    Reeds,
    Sandstone,
    Pole,
    Farmhouse,
    FarmhouseBlue,
    Barn,
    WoodenHouse,
    Silo,
    WaterTower,
    Windmill,
    CarHatch,
    CarSedan,
    CarWagon,
    CarTaxi,
    Dumpster,
    Hydrant,
    Bench,
    TrafficLight,
    ContainerA,
    ContainerB,
    ContainerC,
    ShipCargo,
    ShipCargoB,
    Tug,
    Buoy,
    CarSuv,
    Van,
    Lorry,
    Bus,
    Locomotive,
    Wagon,
    FuelStation,
}

/// The names the bake gives each prop, in [`Prop`] order.
const NAMES: [&str; 46] = [
    "pine",
    "pine-tall",
    "pine-snowy",
    "broadleaf",
    "broadleaf-large",
    "tropical",
    "palm",
    "dead-tree",
    "cactus",
    "bush",
    "bush-dry",
    "rock",
    "rock-large",
    "rock-snowy",
    "reeds",
    "sandstone",
    "pole",
    "farmhouse",
    "farmhouse-blue",
    "barn",
    "wooden-house",
    "silo",
    "water-tower",
    "windmill",
    "car-hatch",
    "car-sedan",
    "car-wagon",
    "car-taxi",
    "dumpster",
    "hydrant",
    "bench",
    "traffic-light",
    "container-a",
    "container-b",
    "container-c",
    "ship-cargo",
    "ship-cargo-b",
    "tug",
    "buoy",
    "car-suv",
    "van",
    "lorry",
    "bus",
    "locomotive",
    "wagon",
    "fuel-station",
];

static BAKED: &[u8] = include_bytes!("../assets/props.bin");

fn all() -> &'static [MeshData] {
    static MESHES: OnceLock<Vec<MeshData>> = OnceLock::new();
    MESHES.get_or_init(|| decode(BAKED))
}

fn decode(b: &[u8]) -> Vec<MeshData> {
    let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
    let count = u32_at(0);
    let mut o = 4;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let len = b[o] as usize;
        let name = std::str::from_utf8(&b[o + 1..o + 1 + len]).unwrap_or("");
        debug_assert_eq!(NAMES.get(k), Some(&name), "props.bin out of step with Prop");
        o += 1 + len;
        let (nv, ni) = (u32_at(o), u32_at(o + 4));
        o += 8;
        let mut m = MeshData {
            vertices: Vec::with_capacity(nv),
            indices: Vec::with_capacity(ni),
        };
        for _ in 0..nv {
            let p = |a: usize| i16::from_le_bytes([b[o + 2 * a], b[o + 2 * a + 1]]) as f32 / 100.0;
            let n = |a: usize| b[o + 6 + a] as i8 as f32 / 127.0;
            let c = |a: usize| {
                let s = b[o + 9 + a] as f32 / 255.0;
                s * s * 2.0
            };
            m.vertices.push(Vertex {
                pos: [p(0), p(1), p(2)],
                normal: Vec3::new(n(0), n(1), n(2)).normalize_or_zero().to_array(),
                color: [c(0), c(1), c(2)],
            });
            o += 12;
        }
        for _ in 0..ni {
            m.indices.push(u16::from_le_bytes([b[o], b[o + 1]]) as u32);
            o += 2;
        }
        out.push(m);
    }
    out
}

impl Prop {
    /// The prop's mesh (decoded on first use).
    pub fn mesh(self) -> &'static MeshData {
        &all()[self as usize]
    }

    /// Footprint length (x) and width (y), and height, m.
    pub fn size(self) -> Vec3 {
        static SIZES: OnceLock<Vec<Vec3>> = OnceLock::new();
        SIZES.get_or_init(|| {
            all()
                .iter()
                .map(|m| {
                    let (lo, hi) = m.vertices.iter().fold(
                        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
                        |(lo, hi), v| (lo.min(Vec3::from(v.pos)), hi.max(Vec3::from(v.pos))),
                    );
                    hi - lo
                })
                .collect()
        })[self as usize]
    }

    /// Add the prop to `m`, standing at `at` (its base), turned by `yaw`, scaled by `scale`, colours times `tint`.
    pub fn put(self, m: &mut MeshData, at: Vec3, yaw: f32, scale: f32, tint: [f32; 3]) {
        let t = Mat4::from_scale_rotation_translation(
            Vec3::splat(scale),
            Quat::from_rotation_z(yaw),
            at,
        );
        if tint == [1.0; 3] {
            m.append(self.mesh(), t);
        } else {
            m.append_tinted(self.mesh(), t, tint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_prop_decodes_and_stands_on_the_ground() {
        assert_eq!(all().len(), NAMES.len());
        for (k, m) in all().iter().enumerate() {
            assert!(!m.indices.is_empty(), "{} is empty", NAMES[k]);
            assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
            let low = m.vertices.iter().map(|v| v.pos[2]).fold(f32::MAX, f32::min);
            assert!(low.abs() < 0.02, "{} floats or sinks: {low}", NAMES[k]);
        }
        assert!(Prop::Buoy.size().z > 1.0);
        assert!((Prop::CarSedan.size().x - 4.5).abs() < 0.3);
    }
}
