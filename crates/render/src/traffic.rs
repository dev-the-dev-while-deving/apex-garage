//! Endless mode's road traffic, drawn: simple blocky cars, vans, painted lorries, buses and auto-rickshaws, built
//! once per kind and paint and placed each frame from the physics worker's traffic state (see `apex-web-sim`'s
//! `traffic` module: `[x, y, z, heading, kind, paint, braking, hazard]` per vehicle). Brake lights and hazards are
//! small glowing items drawn only when lit. One or two draw calls a vehicle.

use glam::{Mat4, Quat, Vec3};

use crate::mesh::MeshData;
use crate::props::Prop;
use crate::scene::{DrawItem, MeshId};
use crate::Renderer;

/// Numbers per vehicle in the traffic state.
pub const STRIDE: usize = 8;
/// Kinds of vehicle (hatch, van, truck, bus, auto-rickshaw) and paints.
/// Five vehicles, then a cow, a fallen rock, a locomotive and a wagon (Endless mode's roadside events).
const KINDS: usize = 9;
/// Kinds from here on are not vehicles: no brake lights or hazards.
const VEHICLES: usize = 5;
const PAINTS: usize = 8;

const PAINT: [[f32; 3]; PAINTS] = [
    [0.85, 0.85, 0.83],
    [0.75, 0.12, 0.10],
    [0.14, 0.27, 0.60],
    [0.12, 0.12, 0.13],
    [0.62, 0.64, 0.66],
    [0.90, 0.60, 0.12],
    [0.20, 0.45, 0.30],
    [0.55, 0.12, 0.40],
];
const GLASS: [f32; 3] = [0.16, 0.2, 0.25];
const TYRE: [f32; 3] = [0.07, 0.07, 0.07];
const LAMP: [f32; 3] = [0.95, 0.92, 0.8];

/// Half length of each kind, m (matching the physics footprint), for placing the rear lamps.
const HALF_LENGTH: [f32; KINDS] = [2.0, 2.4, 3.8, 5.5, 1.4, 1.0, 0.8, 7.0, 7.0];

fn wheels(m: &mut MeshData, xs: &[f32], half_track: f32, r: f32) {
    for &x in xs {
        for s in [-1.0, 1.0] {
            m.push_box(
                Vec3::new(r * 2.0, 0.25, r * 2.0),
                Quat::IDENTITY,
                Vec3::new(x, s * half_track, r),
                TYRE,
            );
        }
    }
}

/// The mesh for a kind in a paint, in its own frame: x forward, y left, z up, origin on the ground.
/// The library model for a kind and paint, with the width (m) it is drawn at; the length always matches the
/// physics footprint. Kinds without one (rickshaw, cow, rock) stay built from boxes.
fn model(kind: usize, paint: usize) -> Option<(Prop, f32)> {
    use Prop::*;
    Some(match kind {
        0 => (
            [
                CarHatch, CarSedan, CarWagon, CarSuv, CarHatch, CarSedan, CarTaxi, CarWagon,
            ][paint % 8],
            1.8,
        ),
        1 => (Van, 2.0),
        2 => (Lorry, 2.4),
        3 => (Bus, 2.5),
        7 => (Locomotive, 3.0),
        8 => (Wagon, 3.0),
        _ => return None,
    })
}

/// A library vehicle stretched to `length` and `width`, turned to run along +x, coloured towards `paint`.
fn model_mesh(prop: Prop, length: f32, width: f32, paint: [f32; 3]) -> MeshData {
    let size = prop.size();
    let k = width / size.y;
    // The library's vehicles face -x; traffic faces +x.
    let t = Mat4::from_rotation_z(std::f32::consts::PI)
        * Mat4::from_scale(Vec3::new(length / size.x, k, k));
    // The taxi keeps its yellow; others lean towards their paint.
    let tint = if prop == Prop::CarTaxi {
        [1.0; 3]
    } else {
        paint.map(|c| 0.55 + 0.6 * c)
    };
    let mut m = MeshData::default();
    m.append_tinted(prop.mesh(), t, tint);
    m
}

pub fn vehicle_mesh(kind: usize, paint: [f32; 3]) -> MeshData {
    let mut m = MeshData::default();
    let b = |m: &mut MeshData, size: [f32; 3], at: [f32; 3], col: [f32; 3]| {
        m.push_box(Vec3::from(size), Quat::IDENTITY, Vec3::from(at), col)
    };
    match kind {
        // Hatchback.
        0 => {
            b(&mut m, [4.0, 1.7, 0.75], [0.0, 0.0, 0.7], paint);
            b(&mut m, [2.3, 1.55, 0.6], [-0.35, 0.0, 1.35], paint);
            b(&mut m, [2.2, 1.6, 0.42], [-0.35, 0.0, 1.35], GLASS);
            b(&mut m, [0.1, 1.4, 0.18], [2.0, 0.0, 0.8], LAMP);
            wheels(&mut m, &[1.3, -1.3], 0.75, 0.32);
        }
        // Van.
        1 => {
            b(&mut m, [4.8, 1.9, 1.6], [0.0, 0.0, 1.25], paint);
            b(&mut m, [0.9, 1.92, 0.6], [1.9, 0.0, 1.55], GLASS);
            b(&mut m, [0.1, 1.6, 0.2], [2.4, 0.0, 0.85], LAMP);
            wheels(&mut m, &[1.6, -1.6], 0.85, 0.36);
        }
        // Lorry: a bright cab and a high painted cargo body, as on Indian highways.
        2 => {
            b(&mut m, [1.9, 2.3, 2.0], [2.7, 0.0, 1.75], [0.95, 0.55, 0.1]);
            b(&mut m, [0.2, 2.1, 0.7], [3.62, 0.0, 2.15], GLASS);
            b(&mut m, [5.4, 2.45, 2.3], [-0.95, 0.0, 2.15], paint);
            b(
                &mut m,
                [5.42, 2.47, 0.35],
                [-0.95, 0.0, 3.2],
                [0.85, 0.2, 0.15],
            );
            b(
                &mut m,
                [7.4, 2.2, 0.35],
                [-0.1, 0.0, 0.85],
                [0.18, 0.18, 0.18],
            );
            wheels(&mut m, &[2.6, -1.8, -2.9], 1.0, 0.5);
        }
        // Bus: a long box with a band of windows.
        3 => {
            b(&mut m, [10.8, 2.5, 2.6], [0.0, 0.0, 1.85], paint);
            b(&mut m, [10.6, 2.52, 0.8], [0.1, 0.0, 2.45], GLASS);
            b(
                &mut m,
                [10.82, 2.52, 0.25],
                [0.0, 0.0, 3.2],
                [0.92, 0.92, 0.9],
            );
            wheels(&mut m, &[3.8, -3.3], 1.05, 0.52);
        }
        // Auto-rickshaw: yellow-green body, black canopy, one front wheel.
        5 => {
            // A cow: white or brown by paint.
            let hide = if paint[0] > 0.6 && paint[1] > 0.6 {
                [0.92, 0.90, 0.86]
            } else {
                [0.50, 0.33, 0.22]
            };
            b(&mut m, [1.9, 0.7, 0.75], [0.0, 0.0, 1.02], hide);
            for (x, y) in [(-0.7, -0.25), (-0.7, 0.25), (0.7, -0.25), (0.7, 0.25)] {
                b(&mut m, [0.14, 0.14, 0.65], [x, y, 0.33], hide);
            }
            b(&mut m, [0.5, 0.4, 0.45], [1.1, 0.0, 1.27], hide);
            b(
                &mut m,
                [0.06, 0.5, 0.06],
                [1.2, 0.0, 1.53],
                [0.85, 0.8, 0.7],
            );
        }
        6 => {
            // A fallen rock, sized by paint.
            let r = 1.1 + 0.4 * (paint[2] * 2.0).min(2.0);
            let stone = [0.46, 0.43, 0.40];
            m.push_box(
                Vec3::new(r, r * 0.9, r * 0.75),
                Quat::from_rotation_z(0.4),
                Vec3::new(0.0, 0.0, r * 0.35),
                stone,
            );
            m.push_box(
                Vec3::new(r * 0.7, r * 0.8, r * 0.5),
                Quat::from_rotation_z(-0.3),
                Vec3::new(0.1, 0.1, r * 0.75),
                [0.52, 0.49, 0.45],
            );
        }
        7 => {
            // A diesel locomotive in railway blue and cream.
            b(&mut m, [13.6, 2.9, 2.6], [0.0, 0.0, 2.3], [0.16, 0.3, 0.6]);
            b(
                &mut m,
                [13.62, 2.92, 0.45],
                [0.0, 0.0, 2.1],
                [0.92, 0.86, 0.66],
            );
            b(&mut m, [1.6, 2.94, 0.8], [5.6, 0.0, 3.1], GLASS);
            b(
                &mut m,
                [13.0, 2.4, 0.9],
                [0.0, 0.0, 0.6],
                [0.12, 0.12, 0.12],
            );
            b(&mut m, [0.1, 0.6, 0.3], [6.85, 0.0, 3.3], LAMP);
        }
        8 => {
            // A covered goods wagon in rust red.
            b(
                &mut m,
                [13.6, 2.9, 2.9],
                [0.0, 0.0, 2.45],
                [0.5, 0.18, 0.12],
            );
            b(
                &mut m,
                [13.65, 2.95, 0.2],
                [0.0, 0.0, 3.95],
                [0.35, 0.35, 0.36],
            );
            b(
                &mut m,
                [13.0, 2.2, 0.8],
                [0.0, 0.0, 0.6],
                [0.12, 0.12, 0.12],
            );
        }
        4 => {
            b(&mut m, [2.6, 1.3, 0.8], [0.0, 0.0, 0.65], [0.25, 0.55, 0.2]);
            b(&mut m, [0.5, 1.2, 0.9], [1.05, 0.0, 1.2], [0.95, 0.8, 0.15]);
            b(
                &mut m,
                [2.0, 1.4, 0.12],
                [-0.15, 0.0, 1.85],
                [0.08, 0.08, 0.08],
            );
            for y in [-0.64, 0.64] {
                b(
                    &mut m,
                    [0.08, 0.08, 0.8],
                    [0.75, y, 1.45],
                    [0.08, 0.08, 0.08],
                );
                b(
                    &mut m,
                    [0.08, 0.08, 0.8],
                    [-1.05, y, 1.45],
                    [0.08, 0.08, 0.08],
                );
            }
            wheels(&mut m, &[-0.8], 0.55, 0.25);
            wheels(&mut m, &[1.0], 0.0, 0.25);
        }
        _ => {}
    }
    m
}

/// Two lamps at the back (brake lights or hazards, tinted when drawn), 1 m apart on a 1 m-long vehicle: placed by
/// scaling to the vehicle's size.
fn lamps_mesh(x: f32) -> MeshData {
    let mut m = MeshData::default();
    for y in [-0.42, 0.42] {
        m.push_box(
            Vec3::new(0.08, 0.14, 0.12),
            Quat::IDENTITY,
            Vec3::new(x, y, 0.0),
            [1.0; 3],
        );
    }
    m
}

/// Tail lights burning when not braking, a dim red.
const TAIL: [f32; 4] = [0.6, 0.06, 0.05, 0.0];
/// Brake lights.
const BRAKE: [f32; 4] = [1.0, 0.12, 0.08, 0.0];
/// Headlights.
const HEAD: [f32; 4] = [1.0, 0.93, 0.78, 0.0];

/// The meshes for traffic and the vehicles to draw this frame.
pub struct TrafficView {
    meshes: Vec<MeshId>,
    lamps: MeshId,
    heads: MeshId,
    cars: Vec<[f32; STRIDE]>,
    time: f32,
}

impl TrafficView {
    pub fn new(renderer: &mut Renderer, device: &wgpu::Device) -> Self {
        let meshes = (0..KINDS)
            .flat_map(|k| (0..PAINTS).map(move |p| (k, p)))
            .map(|(k, p)| {
                let mesh = match model(k, p) {
                    Some((prop, width)) => model_mesh(prop, HALF_LENGTH[k] * 2.0, width, PAINT[p]),
                    None => vehicle_mesh(k, PAINT[p]),
                };
                renderer.add_mesh(device, &mesh)
            })
            .collect();
        let lamps = renderer.add_mesh(device, &lamps_mesh(-0.5));
        let heads = renderer.add_mesh(device, &lamps_mesh(0.5));
        Self {
            meshes,
            lamps,
            heads,
            cars: Vec::new(),
            time: 0.0,
        }
    }

    /// Take the traffic state from the physics worker; `time` (s) blinks the hazards.
    pub fn set(&mut self, state: &[f32], time: f32) {
        self.time = time;
        self.cars = state.as_chunks::<STRIDE>().0.to_vec();
    }

    /// Each vehicle's position and heading (radians).
    pub fn vehicles(&self) -> impl Iterator<Item = (Vec3, f32)> + '_ {
        self.cars
            .iter()
            .map(|c| (Vec3::new(c[0], c[1], c[2]), c[3]))
    }

    /// Each vehicle's headlights as a light: a pool on the road a few metres ahead of it.
    pub fn headlamps(&self) -> impl Iterator<Item = crate::street::StreetLamp> + '_ {
        self.cars.iter().map(|c| {
            let kind = (c[4] as usize).min(KINDS - 1);
            let (sin, cos) = c[3].sin_cos();
            let ahead = HALF_LENGTH[kind] + 4.0;
            let at = Vec3::new(c[0] + cos * ahead, c[1] + sin * ahead, c[2] + 1.2);
            crate::street::StreetLamp {
                foot: at,
                head: at,
                color: [0.95, 0.88, 0.72],
                reach: 9.0,
            }
        })
    }

    pub fn items(&self, out: &mut Vec<DrawItem>) {
        for c in &self.cars {
            let kind = (c[4] as usize).min(KINDS - 1);
            let paint = (c[5] as usize).min(PAINTS - 1);
            let place = Mat4::from_rotation_translation(
                Quat::from_rotation_z(c[3]),
                Vec3::new(c[0], c[1], c[2]),
            );
            out.push(DrawItem {
                mesh: self.meshes[kind * PAINTS + paint],
                model: place,
                color: [1.0; 4],
            });
            // Lights are always on (it is always night): tail lights brighten under braking, hazards blink
            // amber over them.
            let hazard = c[7] > 0.5 && (self.time * 1.6).fract() < 0.5;
            if kind >= VEHICLES {
                continue;
            }
            let len = HALF_LENGTH[kind] * 2.0 + 0.1;
            let width = if kind == 4 { 1.2 } else { 2.0 };
            let model = place
                * Mat4::from_scale_rotation_translation(
                    Vec3::new(len, width, 1.0),
                    Quat::IDENTITY,
                    Vec3::new(0.0, 0.0, 0.9),
                );
            let col = if hazard {
                [1.0, 0.6, 0.1, 0.0]
            } else if c[6] > 0.5 {
                BRAKE
            } else {
                TAIL
            };
            out.push(DrawItem {
                mesh: self.lamps,
                model,
                color: col,
            });
            out.push(DrawItem {
                mesh: self.heads,
                model: place
                    * Mat4::from_scale_rotation_translation(
                        Vec3::new(len, width * 0.95, 1.0),
                        Quat::IDENTITY,
                        Vec3::new(0.0, 0.0, 0.75),
                    ),
                color: HEAD,
            });
        }
    }
}
