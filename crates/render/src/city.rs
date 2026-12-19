//! A night city along a road: pavements, blocks of buildings with lit windows, neon signs that also light the
//! street, overpasses and a far skyline. Everything is boxes from the renderer's unit box, so it costs no new
//! meshes; glowing parts are unlit (alpha 0) so they bloom.

use glam::{Mat4, Quat, Vec3};

use apex_spec::city::{District, Lot, LotKind};
use apex_spec::endless::{Biome, Endless, RoadPoint, ROAD_WIDTH, STEP};

use crate::mesh::MeshData;
use crate::props::Prop;
use crate::scene::{DrawItem, MeshId};
use crate::street::StreetLamp;

/// Neon colours: pink, cyan, violet, lime, amber, red.
pub const NEON: [[f32; 3]; 6] = [
    [1.0, 0.25, 0.65],
    [0.2, 0.9, 1.0],
    [0.62, 0.35, 1.0],
    [0.55, 1.0, 0.35],
    [1.0, 0.72, 0.2],
    [1.0, 0.22, 0.22],
];

/// What a city adds to a road: things to draw and lights (streetlights and neon).
#[derive(Default)]
pub struct City {
    pub items: Vec<DrawItem>,
    pub lamps: Vec<StreetLamp>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / (1u64 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

fn boxed(boxes: MeshId, at: Vec3, size: Vec3, yaw: f32, color: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh: boxes,
        model: Mat4::from_scale_rotation_translation(size, Quat::from_rotation_z(yaw), at),
        color,
    }
}

/// Pavement width, m.
const PAVE: f32 = apex_spec::city::PAVE as f32;

/// The street itself, both sides: pavements, streetlights and a row of buildings with lit windows, shopfronts,
/// neon signs (which also light the street) and beacons on the towers.
#[allow(clippy::too_many_arguments)]
fn streets(
    points: &[[f64; 5]],
    step: f64,
    half_width: f64,
    rng: &mut Rng,
    lots: &[Lot],
    put: &mut Put,
    lamps: &mut Vec<StreetLamp>,
    mut props: Option<&mut Props>,
) {
    let hw = half_width as f32;
    let pave = PAVE;
    let n = points.len();
    let at = |i: usize| {
        let p = points[i % n];
        let f = Vec3::new(p[3] as f32, p[4] as f32, 0.0).normalize_or(Vec3::X);
        (Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32), f)
    };
    // Pavements: a slab each side every 4 m.
    let every = (4.0 / step).round().max(1.0) as usize;
    for i in (0..n).step_by(every) {
        let (p, f) = at(i);
        let left = Vec3::new(-f.y, f.x, 0.0);
        let yaw = f.y.atan2(f.x);
        for side in [-1.0f32, 1.0] {
            put(
                p + left * side * (hw + pave * 0.5) + Vec3::Z * 0.06,
                Vec3::new(4.3, pave, 0.24),
                yaw,
                [0.16, 0.16, 0.18, 1.0],
            );
        }
    }

    // Streetlights.
    lamps.extend(crate::street::lamps_along(points, step, half_width + 0.4));

    // Street furniture on the pavements: bollards at the kerb, bins and benches, and cables slung across the
    // street between the buildings.
    let every = (12.0 / step).round().max(1.0) as usize;
    for (j, i) in (0..n).step_by(every).enumerate() {
        let (p, f) = at(i);
        let left = Vec3::new(-f.y, f.x, 0.0);
        let yaw = f.y.atan2(f.x);
        for side in [-1.0f32, 1.0] {
            let kerb = p + left * side * (hw + 0.45);
            for k in [-1.5f32, 0.0, 1.5] {
                put(
                    kerb + f * k + Vec3::Z * 0.6,
                    Vec3::new(0.18, 0.18, 0.8),
                    yaw,
                    [0.22, 0.22, 0.24, 1.0],
                );
            }
            if let Some(pr) = props.as_deref_mut() {
                // Model street furniture: a dumpster, a bench, a hydrant at the kerb, a crossing light.
                let back = p + left * side * (hw + pave - 1.0) + f * 4.0;
                let face = yaw
                    + if side > 0.0 {
                        0.0
                    } else {
                        std::f32::consts::PI
                    };
                match (rng.next() * 6.0) as i32 {
                    0 => pr.put(Prop::Dumpster, back, face, 0.9, [1.0; 3]),
                    1 => pr.put(Prop::Bench, back, face, 1.0, [1.0; 3]),
                    2 => pr.put(Prop::Hydrant, kerb + f * 3.0, yaw, 0.8, [1.0; 3]),
                    3 if j % 4 == 0 => {
                        pr.put(Prop::TrafficLight, kerb + f * 5.0, face, 1.0, [1.0; 3])
                    }
                    _ => {}
                }
                continue;
            }
            match (rng.next() * 4.0) as i32 {
                0 => put(
                    p + left * side * (hw + pave - 1.0) + f * 4.0 + Vec3::Z * 0.65,
                    Vec3::new(0.6, 0.6, 1.0),
                    yaw,
                    [0.12, 0.2, 0.14, 1.0],
                ),
                1 => {
                    let at = p + left * side * (hw + pave - 1.2) + f * 4.0;
                    put(
                        at + Vec3::Z * 0.6,
                        Vec3::new(1.8, 0.5, 0.08),
                        yaw,
                        [0.3, 0.2, 0.12, 1.0],
                    );
                    put(
                        at + Vec3::Z * 0.3,
                        Vec3::new(1.6, 0.4, 0.5),
                        yaw,
                        [0.1, 0.1, 0.11, 1.0],
                    );
                }
                _ => {}
            }
        }
        if j % 3 == 1 {
            let across = hw + pave + 2.0;
            put(
                p + Vec3::Z * (7.5 + rng.next()) + f * rng.range(-3.0, 3.0),
                Vec3::new(0.06, across * 2.0, 0.06),
                yaw,
                [0.05, 0.05, 0.06, 1.0],
            );
        }
    }

    // Buildings: the footprints come from `lots` (shared with the physics); the dressing is decided here.
    for lot in lots {
        match lot.kind {
            LotKind::Building => building(lot, rng, put, lamps),
            LotKind::Tower => tower(lot, rng, put, lamps),
            LotKind::House => house(lot, rng, put, lamps),
            LotKind::Park => park(lot, rng, put, lamps, props.as_deref_mut()),
            _ => dress(lot, rng, put, props.as_deref_mut()),
        }
    }
}

/// A block of flats or offices: lit windows on its street face, ledges and sills, roof clutter, and often a shop
/// with an awning and a neon sign.
fn building(lot: &Lot, rng: &mut Rng, put: &mut Put, lamps: &mut Vec<StreetLamp>) {
    let v2 = |a: [f64; 2]| Vec3::new(a[0] as f32, a[1] as f32, 0.0);
    let (f, out) = (v2(lot.along), v2(lot.out));
    let (width, depth, tall) = (lot.width as f32, lot.depth as f32, lot.tall as f32);
    let (left, side) = (out, 1.0f32);
    let yaw = f.y.atan2(f.x);
    let front = lot.front as f32;
    let centre = v2(lot.centre);
    // Heights below are added to the road's own.
    let ground = centre - out * (front + depth * 0.5);
    let p = Vec3::new(ground.x, ground.y, lot.base as f32);
    let shade = rng.range(0.06, 0.13);
    let tint = [
        shade,
        shade * rng.range(0.95, 1.1),
        shade * rng.range(1.05, 1.35),
        1.0,
    ];
    put(
        centre + Vec3::Z * (p.z + tall * 0.5 - 2.0),
        Vec3::new(width, depth, tall + 4.0),
        yaw,
        tint,
    );
    // The road-facing wall and its windows: a grid, some lit warm, some cool, most dark.
    let face = ground + left * side * (front - 0.06);
    // Facade detail: a ledge at every floor, pilasters at the corners and a parapet on the roof.
    let trim = [tint[0] * 1.9, tint[1] * 1.9, tint[2] * 1.9, 1.0];
    let floors = ((tall - 4.0) / 3.6) as i32;
    for row in 0..=floors.max(0) {
        put(
            face + Vec3::Z * (p.z + 3.9 + row as f32 * 3.6) - left * side * 0.12,
            Vec3::new(width, 0.3, 0.16),
            yaw,
            trim,
        );
    }
    for end in [-0.5f32, 0.5] {
        put(
            face + f * (end * (width - 0.5)) + Vec3::Z * (p.z + tall * 0.5) - left * side * 0.15,
            Vec3::new(0.5, 0.36, tall),
            yaw,
            trim,
        );
    }
    put(
        centre + Vec3::Z * (p.z + tall + 0.45),
        Vec3::new(width + 0.3, depth + 0.3, 0.9),
        yaw,
        trim,
    );
    let warm = rng.next() < 0.6;
    let lit_share = rng.range(0.15, 0.5);
    let (cols, rows) = (((width - 2.0) / 3.0) as i32, ((tall - 4.0) / 3.6) as i32);
    for row in 0..rows.max(0) {
        for col in 0..cols.max(0) {
            if rng.next() > lit_share {
                continue;
            }
            let along = -width * 0.5 + 2.0 + col as f32 * 3.0;
            let up = 4.5 + row as f32 * 3.6;
            let glow = rng.range(0.28, 0.8);
            let c = if warm == (rng.next() < 0.8) {
                [1.0 * glow, 0.78 * glow, 0.45 * glow]
            } else {
                [0.55 * glow, 0.8 * glow, 1.0 * glow]
            };
            // Two panes with a dark mullion between, so a window reads as a window, not a lit tile.
            for pane in [-0.39f32, 0.39] {
                put(
                    face + f * (along + pane) + Vec3::Z * (p.z + up),
                    Vec3::new(0.66, 0.12, 1.5),
                    yaw,
                    [c[0], c[1], c[2], 0.0],
                );
            }
        }
    }
    // Every window, lit or dark, gets a sill, so the facade has a rhythm even where nobody is home.
    let toward = -left * side;
    for row in 0..rows.clamp(0, 14) {
        for col in 0..cols.max(0) {
            let along = -width * 0.5 + 2.0 + col as f32 * 3.0;
            let up = 4.5 + row as f32 * 3.6;
            put(
                face + f * along + Vec3::Z * (p.z + up - 0.82) + toward * 0.1,
                Vec3::new(1.7, 0.24, 0.1),
                yaw,
                trim,
            );
        }
    }
    // Some blocks are flats: balconies with railings on alternate bays.
    if rng.next() < 0.3 && cols > 1 {
        for row in 0..rows.clamp(0, 12) {
            for col in (0..cols).step_by(2) {
                let along = -width * 0.5 + 2.0 + col as f32 * 3.0;
                let up = 4.5 + row as f32 * 3.6 - 1.2;
                let at = face + f * along + Vec3::Z * (p.z + up) + toward * 0.6;
                put(at, Vec3::new(2.6, 1.2, 0.14), yaw, trim);
                put(
                    at + toward * 0.55 + Vec3::Z * 0.55,
                    Vec3::new(2.6, 0.06, 1.0),
                    yaw,
                    [tint[0] * 0.7, tint[1] * 0.7, tint[2] * 0.7, 1.0],
                );
            }
        }
    }
    // Roof clutter: air-conditioning boxes, a water tank, a mast.
    let roof = p.z + tall + 0.9;
    for _ in 0..(2 + (rng.next() * 4.0) as i32) {
        let at = centre
            + f * rng.range(-width * 0.35, width * 0.35)
            + left * rng.range(-depth * 0.3, depth * 0.3)
            + Vec3::Z * (roof + 0.4);
        put(at, Vec3::new(1.3, 0.9, 0.8), yaw, trim);
    }
    if rng.next() < 0.5 {
        let at = centre + f * rng.range(-width * 0.3, width * 0.3) + Vec3::Z * roof;
        put(at + Vec3::Z * 1.0, Vec3::new(0.15, 0.15, 2.0), yaw, trim);
        put(
            at + Vec3::Z * 2.6,
            Vec3::new(2.2, 2.2, 1.8),
            yaw,
            [tint[0] * 1.4, tint[1] * 1.3, tint[2] * 1.2, 1.0],
        );
    }
    if rng.next() < 0.4 {
        let at = centre + f * rng.range(-width * 0.3, width * 0.3) + Vec3::Z * (roof + 3.0);
        put(at, Vec3::new(0.12, 0.12, 6.0), yaw, trim);
    }
    // Shopfront: a lit strip at street level, often with a neon sign above.
    if rng.next() < 0.7 {
        let neon = NEON[(rng.next() * NEON.len() as f32) as usize % NEON.len()];
        // Shop windows: a row of lit panes at street level.
        let panes = ((width - 2.0) / 3.2).max(1.0) as i32;
        // Dimmer than the neon above, so the shop glows and the sign reads.
        let shop = if rng.next() < 0.5 {
            [0.52, 0.43, 0.29]
        } else {
            [0.33, 0.42, 0.49]
        };
        for k in 0..panes {
            let along = -width * 0.5 + 1.6 + (k as f32 + 0.5) * (width - 3.2) / panes as f32;
            put(
                face + f * along + Vec3::Z * (p.z + 1.7) - left * side * 0.05,
                Vec3::new((width - 3.2) / panes as f32 - 0.6, 0.1, 2.0),
                yaw,
                [shop[0], shop[1], shop[2], 0.0],
            );
        }
        // An awning over the shop, now and then.
        if rng.next() < 0.5 {
            let col = AWNINGS[(rng.next() * AWNINGS.len() as f32) as usize % AWNINGS.len()];
            let at = face + toward * 1.0 + Vec3::Z * (p.z + 3.3);
            put(at, Vec3::new(width - 2.0, 2.0, 0.12), yaw, col);
            put(
                at + toward * 1.0 - Vec3::Z * 0.25,
                Vec3::new(width - 2.0, 0.06, 0.5),
                yaw,
                col,
            );
        }
        let sign_up = rng.range(4.5, 8.0);
        let vertical = rng.next() < 0.45;
        let (size, offset) = if vertical {
            (Vec3::new(0.5, 1.6, rng.range(4.0, 9.0)), left * side * -1.0)
        } else {
            (
                Vec3::new(width * rng.range(0.4, 0.7), 0.25, 1.3),
                left * side * -0.2,
            )
        };
        let sign_at = face
            + offset
            + f * rng.range(-width * 0.3, width * 0.3)
            + Vec3::Z * (p.z + sign_up + size.z * 0.5);
        // A dark board, with the sign's lettering and border in thin glowing tubes on it: shapes, not a
        // lit block that blooms into a blob.
        put(sign_at, size, yaw, [0.05, 0.05, 0.06, 1.0]);
        let toward = -left * side;
        if vertical {
            // Letters stacked down both faces, read from up and down the street.
            let u = toward;
            for face_n in [f, -f] {
                let front = sign_at + face_n * (size.x * 0.5 + 0.05);
                neon_frame(put, front, u, size.y, size.z, neon);
                let count = ((size.z - 0.6) / 1.25).max(1.0) as usize;
                let top = sign_at.z + size.z * 0.5 - 0.35;
                for g in 0..count {
                    let origin =
                        Vec3::new(front.x, front.y, top - (g as f32 + 1.0) * 1.25 + 0.1) - u * 0.4;
                    neon_glyph(put, rng, origin, u, 0.8, 1.0, neon);
                }
            }
        } else {
            let front = sign_at + toward * (size.y * 0.5 + 0.05);
            neon_frame(put, front, f, size.x, size.z, neon);
            let gw = 0.62;
            let count = ((size.x - 0.5) / (gw + 0.28)).max(1.0) as usize;
            let span = count as f32 * (gw + 0.28) - 0.28;
            for g in 0..count {
                let origin = front + f * (-span * 0.5 + g as f32 * (gw + 0.28)) - Vec3::Z * 0.42;
                neon_glyph(put, rng, origin, f, gw, 0.84, neon);
            }
        }
        lamps.push(StreetLamp {
            foot: sign_at,
            head: sign_at,
            color: [neon[0] * 0.8, neon[1] * 0.8, neon[2] * 0.8],
            reach: 11.0,
        });
    }
    // Rooftop beacon on the towers.
    if tall > 40.0 {
        put(
            centre + Vec3::Z * (p.z + tall + 0.5),
            Vec3::splat(0.9),
            yaw,
            [1.0, 0.15, 0.12, 0.0],
        );
    }
}

/// Awning colours (faded, as night shows them).
const AWNINGS: [[f32; 4]; 4] = [
    [0.32, 0.08, 0.08, 1.0],
    [0.08, 0.2, 0.14, 1.0],
    [0.1, 0.13, 0.28, 1.0],
    [0.3, 0.22, 0.08, 1.0],
];

/// Shipping container colours: rust red, blue, green, white, orange, grey (faded, as night shows them).
const CONTAINERS: [[f32; 3]; 6] = [
    [0.58, 0.18, 0.12],
    [0.14, 0.28, 0.5],
    [0.17, 0.42, 0.25],
    [0.78, 0.78, 0.75],
    [0.8, 0.38, 0.1],
    [0.42, 0.43, 0.46],
];

/// A harbour lot or an overpass pillar: container stacks (each box with its ribs and doors), a warehouse with a
/// lit loading door, or a concrete column.
fn dress(lot: &Lot, rng: &mut Rng, put: &mut Put, props: Option<&mut Props>) {
    let v2 = |a: [f64; 2]| Vec3::new(a[0] as f32, a[1] as f32, 0.0);
    let (f, out, c) = (v2(lot.along), v2(lot.out), v2(lot.centre));
    let yaw = f.y.atan2(f.x);
    let (w, d, tall, z) = (
        lot.width as f32,
        lot.depth as f32,
        lot.tall as f32,
        lot.base as f32,
    );
    match lot.kind {
        LotKind::Containers if props.is_some() => {
            // Model containers, two 20 ft boxes to each 40 ft slot, in stacks that step down at the row ends.
            let pr = props.unwrap();
            let rows = (d / 2.44).round().max(1.0) as i32;
            let high = (tall / 2.59).round().max(1.0) as i32;
            let kinds = [Prop::ContainerA, Prop::ContainerB, Prop::ContainerC];
            for r in 0..rows {
                let row = c + out * (-d * 0.5 + 1.22 + r as f32 * 2.44);
                let top = (high - (rng.next() * 2.0) as i32).max(1);
                for h in 0..top {
                    for half in [-3.03f32, 3.03] {
                        let kind = kinds[(rng.next() * 3.0) as usize % 3];
                        let col = CONTAINERS[(rng.next() * 6.0) as usize % 6];
                        let tint = [0.5 + col[0] * 0.7, 0.5 + col[1] * 0.7, 0.5 + col[2] * 0.7];
                        pr.put(
                            kind,
                            row + f * half + Vec3::Z * (z + h as f32 * 2.42),
                            yaw,
                            0.99,
                            tint,
                        );
                    }
                }
            }
        }
        LotKind::Containers => {
            let rows = (d / 2.44).round().max(1.0) as i32;
            let high = (tall / 2.59).round().max(1.0) as i32;
            for r in 0..rows {
                let row = c + out * (-d * 0.5 + 1.22 + r as f32 * 2.44);
                // Stacks step down at the ends of a row now and then.
                let top = (high - (rng.next() * 2.0) as i32).max(1);
                for h in 0..top {
                    let col = CONTAINERS[(rng.next() * 6.0) as usize % 6];
                    let at = row + Vec3::Z * (z + 1.3 + h as f32 * 2.59);
                    put(
                        at,
                        Vec3::new(12.1, 2.38, 2.5),
                        yaw,
                        [col[0], col[1], col[2], 1.0],
                    );
                    // Darker ribs along the side that faces the road.
                    for k in 0..5 {
                        let along = -4.8 + k as f32 * 2.4;
                        put(
                            at + f * along - out * 1.2,
                            Vec3::new(0.18, 0.06, 2.4),
                            yaw,
                            [col[0] * 0.6, col[1] * 0.6, col[2] * 0.6, 1.0],
                        );
                    }
                }
            }
        }
        LotKind::Shed => {
            put(
                c + Vec3::Z * (z + tall * 0.5 - 2.0),
                Vec3::new(w, d, tall + 4.0),
                yaw,
                [0.16, 0.17, 0.19, 1.0],
            );
            // Corrugation: pale vertical strips along the front.
            let face = c - out * (d * 0.5 + 0.05);
            for k in 0..(w / 1.6) as i32 {
                put(
                    face + f * (-w * 0.5 + 0.8 + k as f32 * 1.6) + Vec3::Z * (z + tall * 0.5),
                    Vec3::new(0.25, 0.08, tall),
                    yaw,
                    [0.21, 0.22, 0.24, 1.0],
                );
            }
            // A lit loading door and a sodium lamp over it.
            let door = face + f * rng.range(-w * 0.3, w * 0.3);
            put(
                door + Vec3::Z * (z + 2.5),
                Vec3::new(5.0, 0.1, 4.6),
                yaw,
                [0.55, 0.42, 0.24, 0.0],
            );
            put(
                door + Vec3::Z * (z + 6.0) - out * 0.4,
                Vec3::new(0.8, 0.5, 0.3),
                yaw,
                [1.0, 0.66, 0.3, 0.0],
            );
        }
        LotKind::Pillar => {
            put(
                c + Vec3::Z * (z + tall * 0.5 - 2.0),
                Vec3::new(w, d, tall + 4.0),
                yaw,
                [0.22, 0.22, 0.24, 1.0],
            );
        }
        LotKind::Building | LotKind::Tower | LotKind::House | LotKind::Park => {}
    }
}

/// Lit floor bands on all four faces of a box `w` along `f` by `d` along `out`, from `z0` to `z1`: each floor a
/// run of glowing glass broken where offices are dark, so a tower reads as lit floors at night.
#[allow(clippy::too_many_arguments)]
fn floor_bands(
    put: &mut Put,
    rng: &mut Rng,
    c: Vec3,
    f: Vec3,
    out: Vec3,
    w: f32,
    d: f32,
    z0: f32,
    z1: f32,
    lit: f32,
    warm: bool,
) {
    let yaw = f.y.atan2(f.x);
    let floors = ((z1 - z0) / 3.8) as i32;
    for (axis, span, normal, depth) in [(f, w, out, d), (out, d, f, w)] {
        let ayaw = axis.y.atan2(axis.x);
        for face in [-1.0f32, 1.0] {
            let at = c + normal * face * (depth * 0.5 + 0.06);
            for k in 0..floors {
                let up = z0 + 1.9 + k as f32 * 3.8;
                // A floor is lit in runs: two to four stretches, some long, some short.
                let mut t = -span * 0.5 + 0.8;
                while t < span * 0.5 - 0.8 {
                    let run = rng
                        .range(1.5, (span * 0.3).clamp(2.0, 7.0))
                        .min(span * 0.5 - 0.8 - t);
                    if rng.next() < lit && run > 1.0 {
                        let g = rng.range(0.35, 0.85);
                        let col = if warm == (rng.next() < 0.75) {
                            [1.0 * g, 0.8 * g, 0.5 * g, 0.0]
                        } else {
                            [0.55 * g, 0.82 * g, 1.0 * g, 0.0]
                        };
                        put(
                            at + axis * (t + run * 0.5) + Vec3::Z * up,
                            Vec3::new(run, 0.1, 1.5),
                            ayaw,
                            col,
                        );
                    }
                    t += run + rng.range(0.6, 3.0);
                }
            }
        }
    }
    let _ = yaw;
}

/// A downtown tower: the podium is a block like any other on the street (shops, signs), and above it a slimmer
/// shaft of lit floors, set back, with a lit crown and a red beacon on top.
fn tower(lot: &Lot, rng: &mut Rng, put: &mut Put, lamps: &mut Vec<StreetLamp>) {
    let podium_h = rng.range(10.0, 18.0) as f64;
    let podium = Lot {
        kind: LotKind::Building,
        tall: podium_h,
        ..*lot
    };
    building(&podium, rng, put, lamps);
    let v2 = |a: [f64; 2]| Vec3::new(a[0] as f32, a[1] as f32, 0.0);
    let (f, out, c) = (v2(lot.along), v2(lot.out), v2(lot.centre));
    let yaw = f.y.atan2(f.x);
    let base = lot.base as f32 + podium_h as f32 + 0.9;
    let top = lot.base as f32 + lot.tall as f32;
    // The shaft stands back from the street, in one or two steps.
    let (mut w, mut d) = (
        lot.width as f32 * rng.range(0.55, 0.8),
        lot.depth as f32 * rng.range(0.55, 0.8),
    );
    let mid = c + out * (lot.depth as f32 * 0.5 - d * 0.5 - 1.0) * rng.range(0.0, 1.0);
    let shade = rng.range(0.05, 0.1);
    let glass = [shade * 0.8, shade * 0.95, shade * 1.4, 1.0];
    let warm = rng.next() < 0.45;
    let lit = rng.range(0.3, 0.65);
    let steps = if lot.tall > 120.0 && rng.next() < 0.6 {
        2
    } else {
        1
    };
    let mut z = base;
    for step in 0..steps {
        let z1 = if step + 1 == steps {
            top
        } else {
            z + (top - z) * rng.range(0.55, 0.7)
        };
        put(
            mid + Vec3::Z * ((z + z1) * 0.5),
            Vec3::new(w, d, z1 - z),
            yaw,
            glass,
        );
        // Corner fins catch the light from below.
        let trim = [glass[0] * 2.0, glass[1] * 2.0, glass[2] * 1.8, 1.0];
        for (a, b) in [(-0.5f32, -0.5f32), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)] {
            put(
                mid + f * (a * w) + out * (b * d) + Vec3::Z * ((z + z1) * 0.5),
                Vec3::new(0.5, 0.5, z1 - z),
                yaw,
                trim,
            );
        }
        floor_bands(put, rng, mid, f, out, w, d, z, z1, lit, warm);
        // A setback terrace with a lit edge.
        put(
            mid + Vec3::Z * (z1 + 0.3),
            Vec3::new(w + 0.4, d + 0.4, 0.6),
            yaw,
            trim,
        );
        z = z1 + 0.6;
        w *= rng.range(0.6, 0.8);
        d *= rng.range(0.6, 0.8);
    }
    // The crown: a glowing band round the top (each tower its own colour), a mast and a beacon.
    let crown = if rng.next() < 0.5 {
        [0.95, 0.95, 1.0]
    } else {
        NEON[(rng.next() * NEON.len() as f32) as usize % NEON.len()]
    };
    let (cw, cd) = (w / rng.range(0.6, 0.8), d / rng.range(0.6, 0.8));
    for (axis, span, normal, depth) in [(f, cw, out, cd), (out, cd, f, cw)] {
        for face in [-1.0f32, 1.0] {
            put(
                mid + normal * face * (depth * 0.5 + 0.08) + Vec3::Z * (top - 1.6),
                Vec3::new(span, 0.12, 0.5),
                axis.y.atan2(axis.x),
                [crown[0] * 0.8, crown[1] * 0.8, crown[2] * 0.8, 0.0],
            );
        }
    }
    let mast = rng.range(6.0, 20.0);
    put(
        mid + Vec3::Z * (z + mast * 0.5),
        Vec3::new(0.3, 0.3, mast),
        yaw,
        [0.12, 0.12, 0.14, 1.0],
    );
    put(
        mid + Vec3::Z * (z + mast + 0.4),
        Vec3::splat(1.0),
        yaw,
        [1.0, 0.15, 0.12, 0.0],
    );
}

/// A low house at a city's edge or in its old town: plastered walls, a stepped pitched roof (pixel-art gables),
/// warm windows, a lit door and now and then a little shop sign.
fn house(lot: &Lot, rng: &mut Rng, put: &mut Put, lamps: &mut Vec<StreetLamp>) {
    let v2 = |a: [f64; 2]| Vec3::new(a[0] as f32, a[1] as f32, 0.0);
    let (f, out, c) = (v2(lot.along), v2(lot.out), v2(lot.centre));
    let yaw = f.y.atan2(f.x);
    let (w, d, tall, z) = (
        lot.width as f32,
        lot.depth as f32,
        lot.tall as f32,
        lot.base as f32,
    );
    // Plaster in muted night tones: ochre, rose, grey-blue, cream.
    const WALLS: [[f32; 3]; 5] = [
        [0.2, 0.16, 0.11],
        [0.2, 0.12, 0.12],
        [0.12, 0.14, 0.18],
        [0.21, 0.19, 0.16],
        [0.14, 0.13, 0.12],
    ];
    let wall = WALLS[(rng.next() * 5.0) as usize % 5];
    put(
        c + Vec3::Z * (z + tall * 0.5 - 2.0),
        Vec3::new(w, d, tall + 4.0),
        yaw,
        [wall[0], wall[1], wall[2], 1.0],
    );
    // The roof: tiles stepping up to a ridge along the street, dark terracotta or slate.
    let roof = if rng.next() < 0.6 {
        [0.2, 0.08, 0.06, 1.0]
    } else {
        [0.08, 0.09, 0.11, 1.0]
    };
    let rise = (d * 0.35).min(5.0);
    let steps = 4;
    for k in 0..steps {
        let t = k as f32 / steps as f32;
        put(
            c + Vec3::Z * (z + tall + rise * t + rise / steps as f32 * 0.5),
            Vec3::new(w + 0.6, (d + 0.8) * (1.0 - t), rise / steps as f32),
            yaw,
            roof,
        );
    }
    if rng.next() < 0.4 {
        // A chimney.
        put(
            c + f * rng.range(-w * 0.3, w * 0.3) + out * (d * 0.15) + Vec3::Z * (z + tall + rise),
            Vec3::new(0.8, 0.8, 2.0),
            yaw,
            [wall[0] * 0.8, wall[1] * 0.8, wall[2] * 0.8, 1.0],
        );
    }
    // Windows on the street face, warm where someone is up; shutters on the rest.
    let face = c - out * (d * 0.5 + 0.06);
    let floors = (tall / 3.2) as i32;
    let cols = ((w - 1.5) / 2.6).max(1.0) as i32;
    for row in 0..floors {
        for col in 0..cols {
            let along = -w * 0.5 + (col as f32 + 0.5) * w / cols as f32;
            let up = z + 1.9 + row as f32 * 3.2;
            if row == 0 && col == cols / 2 {
                // The door, lit.
                put(
                    face + f * along + Vec3::Z * (z + 1.1),
                    Vec3::new(1.1, 0.1, 2.2),
                    yaw,
                    [0.55, 0.38, 0.2, 0.0],
                );
                continue;
            }
            let col4 = if rng.next() < 0.45 {
                let g = rng.range(0.4, 0.8);
                [1.0 * g, 0.72 * g, 0.4 * g, 0.0]
            } else {
                [wall[0] * 0.5, wall[1] * 0.5, wall[2] * 0.5, 1.0]
            };
            put(
                face + f * along + Vec3::Z * up,
                Vec3::new(1.0, 0.1, 1.4),
                yaw,
                col4,
            );
        }
    }
    // Now and then a corner shop: a small neon sign over the door and its glow on the street.
    if rng.next() < 0.25 {
        let neon = NEON[(rng.next() * NEON.len() as f32) as usize % NEON.len()];
        let at = face - out * 0.2 + Vec3::Z * (z + 3.0);
        put(
            at,
            Vec3::new(w * 0.6, 0.15, 0.7),
            yaw,
            [0.05, 0.05, 0.06, 1.0],
        );
        neon_frame(put, at - out * 0.1, f, w * 0.6, 0.7, neon);
        lamps.push(StreetLamp {
            foot: at,
            head: at,
            color: [neon[0] * 0.7, neon[1] * 0.7, neon[2] * 0.7],
            reach: 9.0,
        });
    }
}

/// A little park: a lawn behind a low wall, trees, a bench and a lamp or two.
fn park(
    lot: &Lot,
    rng: &mut Rng,
    put: &mut Put,
    lamps: &mut Vec<StreetLamp>,
    props: Option<&mut Props>,
) {
    let v2 = |a: [f64; 2]| Vec3::new(a[0] as f32, a[1] as f32, 0.0);
    let (f, out, c) = (v2(lot.along), v2(lot.out), v2(lot.centre));
    let yaw = f.y.atan2(f.x);
    let (w, d, z) = (lot.width as f32, lot.depth as f32, lot.base as f32);
    put(
        c + Vec3::Z * (z + 0.05),
        Vec3::new(w, d, 0.3),
        yaw,
        [0.05, 0.1, 0.05, 1.0],
    );
    put(
        c - out * (d * 0.5) + Vec3::Z * (z + 0.4),
        Vec3::new(w, 0.4, 0.8),
        yaw,
        [0.2, 0.2, 0.21, 1.0],
    );
    if let Some(pr) = props {
        let n = (w * d / 160.0) as i32;
        for _ in 0..n.max(2) {
            let at = c + f * rng.range(-w * 0.4, w * 0.4) + out * rng.range(-d * 0.3, d * 0.4);
            let kind = if rng.next() < 0.7 {
                Prop::Broadleaf
            } else {
                Prop::BroadleafLarge
            };
            pr.put(
                kind,
                at + Vec3::Z * z,
                rng.range(0.0, std::f32::consts::TAU),
                rng.range(0.8, 1.2),
                [0.7, 0.85, 0.7],
            );
        }
        pr.put(
            Prop::Bench,
            c - out * (d * 0.3) + Vec3::Z * z,
            yaw,
            1.0,
            [1.0; 3],
        );
    }
    for k in [-0.3f32, 0.3] {
        let foot = c + f * (w * k) - out * (d * 0.2) + Vec3::Z * z;
        lamps.push(StreetLamp {
            foot,
            head: foot + Vec3::Z * 4.0,
            color: [1.0, 0.85, 0.6],
            reach: 12.0,
        });
        put(
            foot + Vec3::Z * 2.0,
            Vec3::new(0.15, 0.15, 4.0),
            yaw,
            [0.1, 0.1, 0.11, 1.0],
        );
        put(
            foot + Vec3::Z * 4.1,
            Vec3::new(0.5, 0.5, 0.3),
            yaw,
            [1.0, 0.85, 0.6, 0.0],
        );
    }
}

/// Where a box goes: centre, size, heading (radians about z) and colour (alpha 0 glows).
type Put<'a> = dyn FnMut(Vec3, Vec3, f32, [f32; 4]) + 'a;

/// Letter shapes for neon signs, as the segments of a seven-segment glyph (a top, b top right, c bottom right,
/// d bottom, e bottom left, f top left, g middle).
const GLYPHS: [&str; 16] = [
    "abcefg", "cdefg", "adef", "bcdeg", "adefg", "aefg", "bcefg", "def", "cdeg", "abefg", "ceg",
    "acdfg", "defg", "bcdef", "bcdfg", "abcdef",
];
/// Neon tube thickness, m.
const TUBE: f32 = 0.1;

/// One neon letter `w` wide and `h` tall, its bottom-left corner at `origin`, reading along `u` (yaw `uyaw`).
fn neon_glyph(put: &mut Put, rng: &mut Rng, origin: Vec3, u: Vec3, w: f32, h: f32, c: [f32; 3]) {
    let uyaw = u.y.atan2(u.x);
    let glyph = GLYPHS[(rng.next() * GLYPHS.len() as f32) as usize % GLYPHS.len()];
    for seg in glyph.chars() {
        // Segment from (x0, y0) to (x1, y1) in the glyph's 0..1 box.
        let (x0, y0, x1, y1) = match seg {
            'a' => (0.0, 1.0, 1.0, 1.0),
            'b' => (1.0, 0.5, 1.0, 1.0),
            'c' => (1.0, 0.0, 1.0, 0.5),
            'd' => (0.0, 0.0, 1.0, 0.0),
            'e' => (0.0, 0.0, 0.0, 0.5),
            'f' => (0.0, 0.5, 0.0, 1.0),
            _ => (0.0, 0.5, 1.0, 0.5),
        };
        let mid = origin + u * ((x0 + x1) * 0.5 * w) + Vec3::Z * ((y0 + y1) * 0.5 * h);
        let size = Vec3::new((x1 - x0) * w + TUBE, TUBE, (y1 - y0) * h + TUBE);
        put(mid, size, uyaw, [c[0], c[1], c[2], 0.0]);
    }
}

/// A neon tube round the edge of a sign's face (`w` along `u`, `h` tall, centred on `centre`).
fn neon_frame(put: &mut Put, centre: Vec3, u: Vec3, w: f32, h: f32, c: [f32; 3]) {
    let uyaw = u.y.atan2(u.x);
    let (iw, ih) = (w - 0.16, h - 0.16);
    let col = [c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, 0.0];
    for s in [-0.5f32, 0.5] {
        put(
            centre + Vec3::Z * (s * ih),
            Vec3::new(iw + TUBE, TUBE * 0.8, TUBE * 0.8),
            uyaw,
            col,
        );
        put(
            centre + u * (s * iw),
            Vec3::new(TUBE * 0.8, TUBE * 0.8, ih),
            uyaw,
            col,
        );
    }
}

/// Build a city along a road given as points `(x, y, z, heading x, heading y)` every `step` m, `half_width` m from
/// the middle to the kerb. The same seed always builds the same city.
pub fn build(points: &[[f64; 5]], step: f64, half_width: f64, seed: u64, boxes: MeshId) -> City {
    let mut city = City::default();
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let hw = half_width as f32;
    let pave = PAVE;
    let n = points.len();
    if n < 2 {
        return city;
    }
    let at = |i: usize| {
        let p = points[i % n];
        let f = Vec3::new(p[3] as f32, p[4] as f32, 0.0).normalize_or(Vec3::X);
        (Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32), f)
    };
    let clear_of_road = |c: [f64; 2], _: [f64; 2], _: [f64; 2], w: f64, d: f64, _: usize| {
        let r = w.max(d) * 0.5;
        points
            .iter()
            .step_by(3)
            .all(|p| (p[0] - c[0]).hypot(p[1] - c[1]) > (hw + pave) as f64 + r * 0.7)
    };
    let lots = apex_spec::city::lots(points, step, half_width, seed ^ 0xB10C, &clear_of_road);
    let mut items = Vec::new();
    let mut put = |at: Vec3, size: Vec3, yaw: f32, color: [f32; 4]| {
        items.push(boxed(boxes, at, size, yaw, color))
    };
    streets(
        points,
        step,
        half_width,
        &mut rng,
        &lots,
        &mut put,
        &mut city.lamps,
        None,
    );
    city.items = items;

    // Overpasses: a concrete deck on pillars across the road, with its own lights underneath.
    let gaps = (n as f32 * step as f32 / 380.0).max(1.0) as usize;
    for k in 0..gaps {
        let i = (k * n / gaps + n / (gaps * 2)) % n;
        let (p, f) = at(i);
        let left = Vec3::new(-f.y, f.x, 0.0);
        let yaw = left.y.atan2(left.x);
        let span = (hw + pave) * 2.0 + 16.0;
        let deck_z = p.z + 9.0;
        city.items.push(boxed(
            boxes,
            Vec3::new(p.x, p.y, deck_z),
            Vec3::new(span, 14.0, 1.6),
            yaw,
            [0.2, 0.2, 0.23, 1.0],
        ));
        for side in [-1.0f32, 1.0] {
            city.items.push(boxed(
                boxes,
                p + left * side * (hw + pave + 1.5) + Vec3::Z * (p.z + 4.5) - Vec3::Z * p.z,
                Vec3::new(1.8, 6.0, 9.0),
                yaw,
                [0.18, 0.18, 0.2, 1.0],
            ));
            // Parapet lights along both deck edges.
            city.items.push(boxed(
                boxes,
                Vec3::new(p.x, p.y, deck_z + 0.9) + f * side * 6.9,
                Vec3::new(span, 0.12, 0.12),
                yaw,
                [1.0, 0.85, 0.55, 0.0],
            ));
        }
        city.lamps.push(StreetLamp {
            foot: Vec3::new(p.x, p.y, deck_z - 1.0),
            head: Vec3::new(p.x, p.y, deck_z - 1.0),
            color: [0.75, 0.9, 1.0],
            reach: 12.0,
        });
    }

    // A far skyline: tall dark towers well back from the road, dotted with lit floors.
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in points {
        let v = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let mid = (lo + hi) * 0.5;
    let radius = (hi - lo).truncate().length() * 0.5 + 260.0;
    for k in 0..70 {
        let a = k as f32 / 70.0 * std::f32::consts::TAU + rng.range(-0.04, 0.04);
        let r = radius + rng.range(0.0, 260.0);
        let base = Vec3::new(mid.x + a.cos() * r, mid.y + a.sin() * r, lo.z);
        let (w, tall) = (rng.range(25.0, 60.0), rng.range(50.0, 190.0));
        city.items.push(boxed(
            boxes,
            base + Vec3::Z * tall * 0.5,
            Vec3::new(w, w, tall),
            a,
            [0.05, 0.05, 0.08, 1.0],
        ));
        let towards = -Vec3::new(a.cos(), a.sin(), 0.0);
        for floor in 0..(tall / 9.0) as i32 {
            if rng.next() < 0.45 {
                let c = if rng.next() < 0.7 {
                    [0.95, 0.75, 0.45]
                } else {
                    [0.5, 0.78, 1.0]
                };
                city.items.push(boxed(
                    boxes,
                    base + towards * (w * 0.5 + 0.3) + Vec3::Z * (6.0 + floor as f32 * 9.0),
                    Vec3::new(w * rng.range(0.3, 0.9), 0.5, 2.2),
                    a + std::f32::consts::FRAC_PI_2,
                    [c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, 0.0],
                ));
            }
        }
    }
    city
}

/// The night city along endless road chunk `k` (its samples `pts`), when the chunk is in the city: solid parts
/// baked into `lit`, glowing parts (windows, shopfronts, neon, beacons) into `glow`, and its lights into `lamps`.
/// Buildings keep clear of the road wherever it winds, of the road's places and of `tunnels` (distance ranges
/// along the road, m).
pub fn endless(
    e: &Endless,
    k: u64,
    pts: &[RoadPoint],
    tunnels: &[(f64, f64)],
    lit: &mut MeshData,
    glow: &mut MeshData,
    lamps: &mut Vec<StreetLamp>,
) {
    if pts.len() < 3 || e.biome(pts[pts.len() / 2].pos[0], pts[pts.len() / 2].pos[1]) != Biome::City
    {
        return;
    }
    let points: Vec<[f64; 5]> = pts
        .iter()
        .map(|p| [p.pos[0], p.pos[1], p.z, p.dir[0], p.dir[1]])
        .collect();
    // The buildings (shared with the physics, so cars hit them).
    let lots = apex_spec::city::endless_lots(e, k, pts);
    // Nothing of this street's own stands on another road (the town streets crossing it).
    let off_streets = |x: f32, y: f32, r: f64| {
        e.distance_to_road_except(0, x as f64, y as f64, ROAD_WIDTH / 2.0 + r)
            .is_none()
    };
    let mut put = |at: Vec3, size: Vec3, yaw: f32, color: [f32; 4]| {
        if !off_streets(at.x, at.y, 0.5 * size.x.max(size.y).min(6.0) as f64 + 0.3) {
            return;
        }
        let m = if color[3] == 0.0 {
            &mut *glow
        } else {
            &mut *lit
        };
        m.push_box(
            size,
            Quat::from_rotation_z(yaw),
            at,
            [color[0], color[1], color[2]],
        );
    };
    let mut rng = Rng(crate::landmarks::hash(e.seed() ^ 0xC17E, k) | 1);
    let mut street_lamps = Vec::new();
    let mut props_mesh = MeshData::default();
    let mut props = Props {
        m: &mut props_mesh,
        ok: &|x, y, r| off_streets(x, y, r),
    };
    streets(
        &points,
        STEP,
        ROAD_WIDTH / 2.0,
        &mut rng,
        &lots,
        &mut put,
        &mut street_lamps,
        Some(&mut props),
    );
    parked_cars(&points, &lots, &mut rng, &mut props);
    ships(e, pts, &mut rng, &mut props);
    // Streetlights only where the street is open (a tunnel lights itself).
    lamps.extend(street_lamps.into_iter().filter(|l| {
        off_streets(l.foot.x, l.foot.y, 0.6)
            && e.locate(l.head.x as f64, l.head.y as f64, 12.0)
                .is_none_or(|s| tunnels.iter().all(|&(a, b)| s < a - 10.0 || s > b + 10.0))
    }));

    // An overpass knot: decks crossing over the road and each other at angles, on the pillars from `lots`.
    if let Some(mid) = apex_spec::city::knot_site(e, k, pts) {
        let p = Vec3::new(mid.pos[0] as f32, mid.pos[1] as f32, mid.z as f32);
        let f = Vec3::new(mid.dir[0] as f32, mid.dir[1] as f32, 0.0);
        let left = Vec3::new(-f.y, f.x, 0.0);
        for (at, angle, up) in apex_spec::city::KNOT_DECKS {
            let axis = (left + f * (angle as f32).to_radians().tan()).normalize();
            let yaw = axis.y.atan2(axis.x);
            let centre = p + f * at as f32 + Vec3::Z * up as f32;
            let span = 150.0;
            put(
                centre,
                Vec3::new(span, 11.0, 1.4),
                yaw,
                [0.2, 0.2, 0.23, 1.0],
            );
            let across = Vec3::new(-axis.y, axis.x, 0.0);
            for side in [-1.0f32, 1.0] {
                // Parapets with a lit strip, and more pillars out beyond the street.
                put(
                    centre + across * side * 5.4 + Vec3::Z * 1.0,
                    Vec3::new(span, 0.3, 0.7),
                    yaw,
                    [0.26, 0.26, 0.28, 1.0],
                );
                put(
                    centre + across * side * 5.3 + Vec3::Z * 1.45,
                    Vec3::new(span, 0.12, 0.12),
                    yaw,
                    [1.0, 0.82, 0.5, 0.0],
                );
                for out in [38.0f32, 64.0] {
                    let foot = centre + axis * side * out;
                    let ground = e.height(foot.x as f64, foot.y as f64) as f32;
                    let h = centre.z - ground;
                    put(
                        Vec3::new(foot.x, foot.y, ground + h * 0.5 - 1.0),
                        Vec3::new(2.2, 2.2, h),
                        yaw,
                        [0.22, 0.22, 0.24, 1.0],
                    );
                }
            }
            // Light under the deck over the road.
            lamps.push(StreetLamp {
                foot: centre - Vec3::Z * 1.2,
                head: centre - Vec3::Z * 1.2,
                color: [0.75, 0.9, 1.0],
                reach: 10.0 + up as f32 * 0.5,
            });
        }
    }

    // The harbour: gantry cranes standing over the quay with red beacons, and tall sodium masts.
    let mid = pts[pts.len() / 2];
    let harbour = apex_spec::city::zone(e, mid.pos[0], mid.pos[1]).map_or_else(
        || apex_spec::city::district(e, mid.s) == District::Harbour,
        |z| z == apex_spec::city::Zone::Harbour,
    );
    if harbour {
        for side in [-1.0f32, 1.0] {
            if rng.next() < 0.45 {
                continue;
            }
            let q = pts[(rng.next() * (pts.len() - 1) as f32) as usize];
            let f = Vec3::new(q.dir[0] as f32, q.dir[1] as f32, 0.0);
            let out = Vec3::new(-f.y, f.x, 0.0) * side;
            let base =
                Vec3::new(q.pos[0] as f32, q.pos[1] as f32, 0.0) + out * rng.range(46.0, 60.0);
            if e.distance_to_road(base.x as f64, base.y as f64, 30.0)
                .is_some()
            {
                continue;
            }
            crane(e, base, f, out, &mut rng, &mut put, lamps);
        }
        // High masts: a cluster of sodium lamps on a tall pole, lighting the yard and the road.
        for (i, q) in pts.iter().enumerate().step_by(30) {
            let f = Vec3::new(q.dir[0] as f32, q.dir[1] as f32, 0.0);
            let side = if i % 60 == 0 { 1.0 } else { -1.0 };
            let foot = Vec3::new(q.pos[0] as f32, q.pos[1] as f32, q.z as f32)
                + Vec3::new(-f.y, f.x, 0.0) * side * 10.5;
            lamps.push(StreetLamp {
                foot,
                head: foot + Vec3::Z * 22.0,
                color: crate::street::SODIUM,
                reach: 34.0,
            });
            put(
                foot + Vec3::Z * 22.3,
                Vec3::new(2.4, 2.4, 0.5),
                f.y.atan2(f.x),
                [1.0, 0.7, 0.35, 0.0],
            );
        }
    }

    // The skyline: a few tall dark towers well back from the road, dotted with lit floors (an open-world city's
    // grid builds its own).
    let grid = apex_spec::city::zone(e, mid.pos[0], mid.pos[1]).is_some();
    for side in [-1.0f32, 1.0] {
        if grid {
            break;
        }
        for _ in 0..2 {
            if rng.next() < 0.35 {
                continue;
            }
            let q = pts[(rng.next() * (pts.len() - 1) as f32) as usize];
            let f = Vec3::new(q.dir[0] as f32, q.dir[1] as f32, 0.0);
            let out = Vec3::new(-f.y, f.x, 0.0) * side;
            let away = rng.range(70.0, 320.0);
            let (w, tall) = (rng.range(20.0, 45.0), rng.range(50.0, 170.0));
            let base = Vec3::new(q.pos[0] as f32, q.pos[1] as f32, 0.0) + out * away;
            if e.distance_to_road(base.x as f64, base.y as f64, (w * 0.75 + 25.0) as f64)
                .is_some()
            {
                continue;
            }
            let ground = e.height(base.x as f64, base.y as f64) as f32 - 3.0;
            let yaw = f.y.atan2(f.x);
            put(
                base + Vec3::Z * (ground + tall * 0.5),
                Vec3::new(w, w, tall),
                yaw,
                [0.05, 0.05, 0.08, 1.0],
            );
            for floor in 0..(tall / 9.0) as i32 {
                if rng.next() < 0.45 {
                    let c = if rng.next() < 0.7 {
                        [0.95, 0.75, 0.45]
                    } else {
                        [0.5, 0.78, 1.0]
                    };
                    put(
                        base - out * (w * 0.5 + 0.3)
                            + Vec3::Z * (ground + 6.0 + floor as f32 * 9.0),
                        Vec3::new(w * rng.range(0.3, 0.9), 0.5, 2.2),
                        yaw,
                        [c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, 0.0],
                    );
                }
            }
            if tall > 90.0 {
                put(
                    base + Vec3::Z * (ground + tall + 0.6),
                    Vec3::splat(1.2),
                    yaw,
                    [1.0, 0.15, 0.12, 0.0],
                );
            }
        }
    }
    lit.append(&props_mesh, Mat4::IDENTITY);
}

/// Where model props go in a city: the mesh, and a test that a spot `r` m round is clear of the other streets.
pub(crate) struct Props<'a> {
    pub m: &'a mut MeshData,
    pub ok: &'a dyn Fn(f32, f32, f64) -> bool,
}

impl Props<'_> {
    fn put(&mut self, prop: Prop, at: Vec3, yaw: f32, scale: f32, tint: [f32; 3]) {
        let r = (prop.size().x.max(prop.size().y) * scale * 0.5).min(6.0) as f64;
        if (self.ok)(at.x, at.y, r) {
            prop.put(self.m, at, yaw, scale, tint);
        }
    }
}

/// Whether `(x, y)` is inside a lot's footprint (grown by `pad` m).
fn in_lot(lots: &[Lot], x: f32, y: f32, pad: f32) -> bool {
    lots.iter().any(|l| {
        let d = Vec3::new(x - l.centre[0] as f32, y - l.centre[1] as f32, 0.0);
        let a = d.x * l.along[0] as f32 + d.y * l.along[1] as f32;
        let o = d.x * l.out[0] as f32 + d.y * l.out[1] as f32;
        a.abs() < l.width as f32 * 0.5 + pad && o.abs() < l.depth as f32 * 0.5 + pad
    })
}

/// Paint colours for parked cars (night-faded): white, black, silver, red, blue, dark green.
const PAINT: [[f32; 3]; 6] = [
    [1.0, 1.0, 1.0],
    [0.35, 0.35, 0.38],
    [0.8, 0.82, 0.86],
    [1.1, 0.5, 0.45],
    [0.55, 0.7, 1.1],
    [0.55, 0.8, 0.6],
];

/// Cars parked off the street, in the gaps between the buildings behind the pavement (never on the road, which
/// the physics keeps clear).
fn parked_cars(points: &[[f64; 5]], lots: &[Lot], rng: &mut Rng, props: &mut Props) {
    let hw = (ROAD_WIDTH / 2.0) as f32;
    let every = (7.0 / STEP).round().max(1.0) as usize;
    for i in (0..points.len()).step_by(every) {
        let q = points[i];
        let p = Vec3::new(q[0] as f32, q[1] as f32, q[2] as f32);
        let f = Vec3::new(q[3] as f32, q[4] as f32, 0.0).normalize_or(Vec3::X);
        let left = Vec3::new(-f.y, f.x, 0.0);
        for side in [-1.0f32, 1.0] {
            if rng.next() < 0.55 {
                continue;
            }
            let at = p + left * side * (hw + PAVE + 3.2);
            if in_lot(lots, at.x, at.y, 1.2) {
                continue;
            }
            let kind = match (rng.next() * 8.0) as i32 {
                0 => Prop::CarTaxi,
                1 | 2 => Prop::CarHatch,
                3 | 4 => Prop::CarWagon,
                _ => Prop::CarSedan,
            };
            let tint = if kind == Prop::CarTaxi {
                [1.0; 3]
            } else {
                PAINT[(rng.next() * 6.0) as usize % 6]
            };
            // Nose in, at a slight angle, as people park.
            let out = left * side;
            let yaw = out.y.atan2(out.x) + rng.range(-0.12, 0.12);
            props.put(kind, at - Vec3::Z * 0.05, yaw, 1.0, tint);
        }
    }
}

/// Ships off a city on the coast: a cargo ship moored out in deep water now and then, a tug, buoys.
fn ships(e: &Endless, pts: &[RoadPoint], rng: &mut Rng, props: &mut Props) {
    let sea = |x: f32, y: f32| {
        e.water(x as f64, y as f64).is_some_and(|w| w < -0.9) && e.height(x as f64, y as f64) < -4.0
    };
    for side in [-1.0f32, 1.0] {
        let q = pts[(rng.next() * (pts.len() - 1) as f32) as usize];
        let f = Vec3::new(q.dir[0] as f32, q.dir[1] as f32, 0.0);
        let out = Vec3::new(-f.y, f.x, 0.0) * side;
        let p = Vec3::new(q.pos[0] as f32, q.pos[1] as f32, 0.0);
        // The first deep water out from the road, then room for the ship beyond it.
        let Some(shore) = (4..16)
            .map(|k| k as f32 * 20.0)
            .find(|&d| sea((p + out * d).x, (p + out * d).y))
        else {
            continue;
        };
        let at = p + out * (shore + 30.0);
        let ends = [
            at + f * 30.0,
            at - f * 30.0,
            at + out * 14.0,
            at - out * 14.0,
        ];
        let yaw = f.y.atan2(f.x);
        // About one stretch of coast in five has a ship; never close to another road (a causeway).
        if rng.next() < 0.2
            && ends.iter().all(|c| sea(c.x, c.y))
            && e.distance_to_road(at.x as f64, at.y as f64, 45.0).is_none()
        {
            let kind = if rng.next() < 0.5 {
                Prop::ShipCargo
            } else {
                Prop::ShipCargoB
            };
            props.put(
                kind,
                at - Vec3::Z * 4.0,
                yaw + rng.range(-0.1, 0.1),
                1.0,
                [0.8; 3],
            );
        }
        let tug = p + out * (shore + 6.0) + f * rng.range(-60.0, 60.0);
        if sea(tug.x, tug.y) && rng.next() < 0.15 {
            props.put(
                Prop::Tug,
                tug - Vec3::Z * 2.0,
                rng.range(0.0, 6.3),
                1.0,
                [0.85; 3],
            );
        }
        for k in 0..(rng.next() * 3.0) as i32 {
            let b = p + out * (shore + 4.0) + f * (k as f32 * 45.0 - 45.0);
            if sea(b.x, b.y) {
                props.put(Prop::Buoy, b - Vec3::Z * 1.6, 0.0, 1.2, [1.0; 3]);
            }
        }
    }
}

/// A ship-to-shore gantry crane: four legs, a portal beam, a long boom reaching out over the water side, the
/// operator's cab, and red beacons on the boom's tip and the top of the frame.
fn crane(
    e: &Endless,
    base: Vec3,
    f: Vec3,
    out: Vec3,
    rng: &mut Rng,
    put: &mut Put,
    lamps: &mut Vec<StreetLamp>,
) {
    let ground = e.height(base.x as f64, base.y as f64) as f32;
    let b = Vec3::new(base.x, base.y, ground);
    let yaw = f.y.atan2(f.x);
    let steel = if rng.next() < 0.5 {
        [0.42, 0.3, 0.1, 1.0]
    } else {
        [0.32, 0.34, 0.38, 1.0]
    };
    let (gauge, span, high) = (16.0f32, 14.0f32, 40.0f32);
    for a in [-0.5f32, 0.5] {
        for o in [-0.5f32, 0.5] {
            put(
                b + f * (a * span) + out * (o * gauge) + Vec3::Z * (high * 0.5),
                Vec3::new(1.2, 1.2, high),
                yaw,
                steel,
            );
        }
        // Portal beams across the top and halfway.
        put(
            b + f * (a * span) + Vec3::Z * high,
            Vec3::new(1.4, gauge + 1.2, 1.6),
            yaw,
            steel,
        );
        put(
            b + f * (a * span) + Vec3::Z * (high * 0.45),
            Vec3::new(0.8, gauge, 0.8),
            yaw,
            steel,
        );
    }
    // The boom, out over the water side and back over the land side.
    let boom = b + out * 12.0 + Vec3::Z * (high + 2.0);
    put(
        boom,
        Vec3::new(3.0, gauge + 70.0, 2.6),
        yaw + std::f32::consts::FRAC_PI_2 * 0.0,
        steel,
    );
    let boom_axis = out;
    // (The boom runs along `out`, so give it that heading.)
    let byaw = boom_axis.y.atan2(boom_axis.x);
    put(boom, Vec3::new(gauge + 70.0, 3.0, 2.6), byaw, steel);
    put(
        b + Vec3::Z * (high + 6.0),
        Vec3::new(span * 0.6, 4.0, 10.0),
        yaw,
        steel,
    );
    // Cab under the boom, lit.
    put(
        b + out * 6.0 + Vec3::Z * (high - 1.5),
        Vec3::new(3.0, 3.0, 2.4),
        yaw,
        [0.6, 0.66, 0.7, 0.0],
    );
    for tip in [
        b + out * (12.0 + (gauge + 70.0) * 0.5) + Vec3::Z * (high + 3.6),
        b + Vec3::Z * (high + 11.5),
    ] {
        put(tip, Vec3::splat(1.0), yaw, [1.0, 0.12, 0.1, 0.0]);
        lamps.push(StreetLamp {
            foot: tip,
            head: tip,
            color: [1.0, 0.15, 0.1],
            reach: 8.0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_city_lines_the_road_without_covering_it() {
        let pts: Vec<[f64; 5]> = (0..400)
            .map(|i| [i as f64 * 2.0, 0.0, 0.0, 1.0, 0.0])
            .collect();
        let city = build(&pts, 2.0, 7.0, 3, MeshId(0));
        assert!(city.items.len() > 500);
        assert!(
            city.lamps.iter().any(|l| l.foot == l.head),
            "neon signs light the street"
        );
        // Same seed, same city.
        assert_eq!(
            build(&pts, 2.0, 7.0, 3, MeshId(0)).items.len(),
            city.items.len()
        );
    }
}
