//! The car: a body lofted from the real car's profile, trim, lamps and wheels, posed from the physics each frame.

use glam::{Mat3, Mat4, Quat, Vec3};

use crate::bodies::{self, Detailed};
use crate::mesh::MeshData;
use crate::scene::{DrawItem, MeshId};

/// Overall dimensions, from the vehicle spec.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarDims {
    pub length: f32,
    pub width: f32,
    pub height: f32,
    /// Height of the centre of gravity above the ground at rest.
    pub cg_height: f32,
    /// Distance from the centre of gravity forward to the front axle.
    pub cg_to_front: f32,
    pub wheelbase: f32,
    /// Rear tyre radius and width (kept for compatibility; see `front_tyre_*` / `rear_tyre_*`).
    pub tyre_radius: f32,
    pub tyre_width: f32,
    pub front_tyre_radius: f32,
    pub front_tyre_width: f32,
    pub rear_tyre_radius: f32,
    pub rear_tyre_width: f32,
    pub style: apex_spec::BodyStyle,
    /// The detailed body for a stock car, when there is one (see [`crate::bodies`]).
    pub detailed: Option<Detailed>,
    /// The fitted upgrades' looks: kit pieces, rims, ride height and wheel spacing.
    pub fitted: Fitted,
}

/// What the fitted upgrades change about how the car looks (from the vehicle's `looks`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fitted {
    /// Kit pieces drawn, as bits over [`crate::bodies::kit_pieces`] for the car.
    pub pieces: u64,
    /// Rim design, as 1 + its index in [`crate::bodies::RIMS`] (0 = the car's own).
    pub rim: u8,
    /// Big brakes: the discs show bright through the spokes.
    pub big_brakes: bool,
    /// Sidewall marking: 0 none, 1 sport (white), 2 semi-slick (yellow), 3 slick (red).
    pub tyre: u8,
    /// Body height change, mm (negative is lower).
    pub ride_mm: i16,
    /// Each wheel moved out by this much, mm.
    pub track_mm: i16,
    /// What the engine upgrade adds to the engine under the bonnet.
    pub engine: crate::engines::EngineDress,
}

impl Fitted {
    /// The looks a vehicle's fitted upgrades give a detailed body.
    pub fn from_spec(spec: &apex_spec::Vehicle, which: Option<Detailed>) -> Self {
        let mut f = Self::default();
        let kit = which.map_or(&[][..], crate::bodies::kit_pieces);
        for l in &spec.looks {
            for p in &l.pieces {
                if let Some(i) = kit.iter().position(|(n, _)| n == p) {
                    f.pieces |= 1 << i;
                }
            }
            if let Some(r) = &l.rim {
                if let Some(i) = crate::bodies::RIMS.iter().position(|(n, _)| n == r) {
                    f.rim = i as u8 + 1;
                }
            }
            f.big_brakes |= l.pieces.iter().any(|p| p == "brakes-big");
            if let Some(t) = &l.tyre {
                f.tyre = match t.as_str() {
                    "sport" => 1,
                    "semi" => 2,
                    "slick" => 3,
                    _ => 0,
                };
            }
            f.ride_mm += l.ride_mm.round() as i16;
            f.track_mm += l.track_mm.round() as i16;
        }
        f.engine = crate::engines::dress_of(spec);
        f
    }
}

/// One wheel, in the car's body frame (x forward, y left, z up, origin at the centre of gravity).
impl CarDims {
    /// Dimensions from a vehicle spec's body and tyres. `None` if body or rear tyre component is missing.
    pub fn from_spec(spec: &apex_spec::Vehicle) -> Option<Self> {
        use apex_spec::{Axle, Component};
        let Some(Component::Body {
            mass_kg: _,
            front_weight_share,
            cg_height_m,
            wheelbase_m,
            length_m,
            width_m,
            height_m,
            style,
            ..
        }) = spec.component("body")
        else {
            return None;
        };
        let tyre_for = |want: Axle| {
            spec.components.iter().find_map(|c| match c {
                Component::Tyre {
                    axle,
                    width_mm,
                    aspect_pct,
                    rim_in,
                    ..
                } if *axle == want => Some((
                    (rim_in.v * 0.0254 / 2.0 + width_mm.v * aspect_pct.v / 100.0 / 1000.0) as f32,
                    (width_mm.v / 1000.0) as f32,
                )),
                _ => None,
            })
        };
        let (rear_tyre_radius, rear_tyre_width) = tyre_for(Axle::Rear)?;
        let (front_tyre_radius, front_tyre_width) =
            tyre_for(Axle::Front).unwrap_or((rear_tyre_radius, rear_tyre_width));
        Some(Self {
            length: length_m.v as f32,
            width: width_m.v as f32,
            height: height_m.v as f32,
            cg_height: cg_height_m.v as f32,
            // The centre of gravity sits behind the front axle by the rear axle's share of the weight.
            cg_to_front: (wheelbase_m.v * (1.0 - front_weight_share.v)) as f32,
            wheelbase: wheelbase_m.v as f32,
            tyre_radius: rear_tyre_radius,
            tyre_width: rear_tyre_width,
            front_tyre_radius,
            front_tyre_width,
            rear_tyre_radius,
            rear_tyre_width,
            style: style
                .as_ref()
                .map_or(apex_spec::BodyStyle::Roadster, |q| q.v),
            detailed: Detailed::for_vehicle(&spec.id),
            fitted: Fitted::from_spec(spec, Detailed::for_vehicle(&spec.id)),
        })
    }

    /// `(radius, width)` in metres for wheel index `0..4` (0/1 front, 2/3 rear).
    pub fn wheel_dims(&self, index: usize) -> (f32, f32) {
        if index < 2 {
            (self.front_tyre_radius, self.front_tyre_width)
        } else {
            (self.rear_tyre_radius, self.rear_tyre_width)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelPose {
    pub centre: Vec3,
    /// Rotation about the axle, radians.
    pub spin: f32,
    /// Steering angle, radians (positive turns left).
    pub steer: f32,
}

/// Where the car is this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarPose {
    pub position: Vec3,
    pub rotation: Quat,
    /// FL, FR, RL, RR.
    pub wheels: [WheelPose; 4],
    /// Ground height under the car, for its shadow.
    pub ground_z: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarLook {
    pub paint: [f32; 3],
    pub roof: [f32; 3],
    /// Draw as a see-through ghost (best-lap replay).
    pub ghost: bool,
    /// Which of the scene's liveries to paint the body with ([`crate::Scene::liveries`]).
    pub livery: Option<u8>,
    /// Brake light intensity, 0 (off) to 1 (full braking).
    pub braking: f32,
    /// Surface normal of the ground beneath the car, for slope-aligning the contact shadow.
    pub ground_normal: Option<Vec3>,
}

impl Default for CarLook {
    fn default() -> Self {
        Self {
            paint: [0.85, 0.16, 0.14],
            roof: [0.1, 0.1, 0.11],
            ghost: false,
            livery: None,
            braking: 0.0,
            ground_normal: None,
        }
    }
}

/// The car's meshes: the shared unit box and wheel, and a body and trim shaped for this car's dimensions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarMeshes {
    pub boxes: MeshId,
    pub wheels: MeshId,
    /// Painted bodywork, white so the paint colour tints it.
    pub body: MeshId,
    /// Glass, soft top, grille and underbody in their own colours.
    pub trim: MeshId,
    /// Headlamps and accent lamps that glow, on detailed bodies.
    pub lamps: Option<MeshId>,
    /// Tail / brake lamps, tinted dynamically by `CarLook::braking`.
    pub tail_lamps: Option<MeshId>,
    /// Measured rear brake-lamp overlay strips `(centre, size)` on left/right (or full bar) for detailed cars.
    pub brake_strips: Option<[(Vec3, Vec3); 2]>,
    /// The engine under its lid, for cars with a modelled engine (see [`crate::engines`]).
    pub engine: Option<EngineMeshes>,
}

/// A car's engine and the lid over it, split off the body so it can open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineMeshes {
    pub bay: crate::engines::Bay,
    /// The lid's painted panels and its trim (vents, badges).
    pub lid_body: MeshId,
    pub lid_trim: Option<MeshId>,
    /// The stock engine, and the fitted upgrade's parts on it.
    pub engine: MeshId,
    pub extra: Option<MeshId>,
}

/// Measure tight left/right brake-light overlay strip boxes from a detailed car's tail-lamp mesh vertices.
fn measure_brake_strips(tail: &MeshData) -> Option<[(Vec3, Vec3); 2]> {
    if tail.vertices.is_empty() {
        return None;
    }
    let mut bounds = [(Vec3::splat(f32::MAX), Vec3::splat(f32::NEG_INFINITY)); 2];
    let mut counts = [0u32; 2];
    for v in &tail.vertices {
        let p = Vec3::from(v.pos);
        let side = if p.y >= 0.0 { 0 } else { 1 };
        bounds[side].0 = bounds[side].0.min(p);
        bounds[side].1 = bounds[side].1.max(p);
        counts[side] += 1;
    }
    if counts[0] == 0 || counts[1] == 0 {
        return None;
    }
    let mut strips = [(Vec3::ZERO, Vec3::ZERO); 2];
    for s in 0..2 {
        let (lo, hi) = bounds[s];
        let centre = Vec3::new(lo.x - 0.012, (lo.y + hi.y) * 0.5, (lo.z + hi.z) * 0.5);
        let size = Vec3::new(
            0.028,
            ((hi.y - lo.y) * 0.72).clamp(0.14, 0.52),
            ((hi.z - lo.z) * 0.65).clamp(0.035, 0.085),
        );
        strips[s] = (centre, size);
    }
    Some(strips)
}

impl CarMeshes {
    pub fn new(renderer: &mut crate::Renderer, device: &wgpu::Device, d: &CarDims) -> Self {
        let (mut body, mut trim, lamps, tail_lamps) = car_mesh_parts(d);
        let brake_strips = tail_lamps.as_ref().and_then(measure_brake_strips);
        let engine =
            engine_meshes(d, &mut body, &mut trim).map(|(bay, lb, lt, e, x)| EngineMeshes {
                bay,
                lid_body: renderer.add_mesh(device, &lb),
                lid_trim: (!lt.indices.is_empty()).then(|| renderer.add_mesh(device, &lt)),
                engine: renderer.add_mesh(device, &e),
                extra: (!x.indices.is_empty()).then(|| renderer.add_mesh(device, &x)),
            });
        Self {
            engine,
            boxes: renderer.box_mesh(),
            wheels: match d.detailed {
                Some(which) => {
                    let mut rim = match d.fitted.rim {
                        0 => which.rim(),
                        i => crate::bodies::RIMS[i as usize - 1].1,
                    };
                    if d.fitted.big_brakes {
                        // Big drilled discs and bright calipers fill the gaps between the spokes.
                        rim.pocket = [0.62, 0.5, 0.16];
                    }
                    let mark = match d.fitted.tyre {
                        1 => Some([0.92, 0.92, 0.9]),
                        2 => Some([1.0, 0.82, 0.1]),
                        3 => Some([0.85, 0.12, 0.1]),
                        _ => None,
                    };
                    renderer.add_mesh(device, &MeshData::rim_wheel_marked(&rim, mark))
                }
                None => renderer.wheel_mesh(),
            },
            body: renderer.add_mesh(device, &body),
            trim: renderer.add_mesh(device, &trim),
            lamps: lamps
                .filter(|l| !l.indices.is_empty())
                .map(|l| renderer.add_mesh(device, &l)),
            tail_lamps: tail_lamps
                .filter(|l| !l.indices.is_empty())
                .map(|l| renderer.add_mesh(device, &l)),
            brake_strips,
        }
    }

    /// Free every GPU mesh owned by this car, leaving the renderer's shared unit box and default wheel intact.
    pub fn remove(self, renderer: &mut crate::Renderer) {
        if self.wheels != renderer.wheel_mesh() {
            renderer.remove_mesh(self.wheels);
        }
        renderer.remove_mesh(self.body);
        renderer.remove_mesh(self.trim);
        if let Some(id) = self.lamps {
            renderer.remove_mesh(id);
        }
        if let Some(id) = self.tail_lamps {
            renderer.remove_mesh(id);
        }
        if let Some(e) = self.engine {
            renderer.remove_mesh(e.lid_body);
            if let Some(id) = e.lid_trim {
                renderer.remove_mesh(id);
            }
            renderer.remove_mesh(e.engine);
            if let Some(id) = e.extra {
                renderer.remove_mesh(id);
            }
        }
    }
}

/// Split the engine lid off a car's body and trim, and build its engine: (bay, lid body, lid trim, engine,
/// upgrade parts). `None` for a car without a modelled engine.
pub fn engine_meshes(
    d: &CarDims,
    body: &mut MeshData,
    trim: &mut MeshData,
) -> Option<(crate::engines::Bay, MeshData, MeshData, MeshData, MeshData)> {
    const GLASS: [f32; 3] = [0.2, 0.26, 0.34];
    // Where the glass meets the body: the front-most and back-most points of the windscreen and rear window.
    let glass = trim
        .vertices
        .iter()
        .filter(|v| v.color == GLASS && v.pos[1].abs() < d.width * 0.3)
        .fold(None, |g: Option<[f32; 2]>, v| {
            let x = v.pos[0];
            Some(g.map_or([x, x], |g| [g[0].max(x), g[1].min(x)]))
        });
    let mut bay = crate::engines::bay(d, glass)?;
    let lid_body = crate::engines::split_lid(body, &bay.lid, |_| true);
    let hatch = bay.kind == crate::engines::EngineKind::Flat6;
    let lid_trim = crate::engines::split_lid(trim, &bay.lid, |c| hatch || c != GLASS);
    // The walls reach most of the way up the opening's side edges (its low front end aside), so the inside of
    // the wings doesn't show above them.
    let mut edge: Vec<f32> = lid_body
        .vertices
        .iter()
        .filter(|v| v.pos[1].abs() > bay.lid.half_y - 0.02)
        .map(|v| v.pos[2])
        .collect();
    edge.sort_by(f32::total_cmp);
    if let Some(z) = edge.get(edge.len() * 7 / 10) {
        bay.wall_top = z.min(bay.lid.hinge.z) - 0.02;
    }
    // Anything left inside the bay's box (the insides of the wings and lamp housings) would show through the
    // walls' gaps, so it goes.
    let (x0, x1) = (
        bay.lid.x[0].min(bay.lid.x[1]),
        bay.lid.x[0].max(bay.lid.x[1]),
    );
    let inside = |c: Vec3| {
        c.x > x0 + 0.04
            && c.x < x1 - 0.04
            && c.y.abs() < bay.lid.half_y - 0.08
            && c.z > bay.floor.0.z
            && c.z < bay.wall_top
    };
    for m in [&mut *body, &mut *trim] {
        let keep: Vec<u32> = m
            .indices
            .chunks(3)
            .filter(|t| {
                let c = t.iter().fold(Vec3::ZERO, |a, &i| {
                    a + Vec3::from(m.vertices[i as usize].pos)
                }) / 3.0;
                !inside(c)
            })
            .flatten()
            .copied()
            .collect();
        m.indices = keep;
    }
    let (engine, extra) = crate::engines::engine_mesh(bay.kind, d.fitted.engine);
    Some((bay, lid_body, lid_trim, engine, extra))
}

/// A body cross-section at one station along the car. Heights are above the ground, scaled to a 1.225 m tall
/// car; widths are shares of half the car's width.
#[derive(Clone, Copy)]
struct Station {
    /// Distance from the front bumper as a share of the length.
    f: f32,
    bottom: f32,
    side: f32,
    belt: f32,
    top: f32,
    belt_w: f32,
    top_w: f32,
}

const fn st(
    f: f32,
    bottom: f32,
    side: f32,
    belt: f32,
    top: f32,
    belt_w: f32,
    top_w: f32,
) -> Station {
    Station {
        f,
        bottom,
        side,
        belt,
        top,
        belt_w,
        top_w,
    }
}

/// The ND MX-5's side profile and plan shape, read off its published side and front views: a low pointed nose,
/// front wings that rise over the wheels, a long bonnet, a short cockpit and rear haunches higher than the
/// front ones, then a short tail. Wheel arches are cut by raising the lower edge around each axle.
const PROFILE: [Station; 12] = [
    st(0.00, 0.22, 0.30, 0.46, 0.50, 0.80, 0.50),
    st(0.035, 0.15, 0.27, 0.55, 0.62, 0.93, 0.66),
    st(0.10, 0.14, 0.27, 0.66, 0.72, 0.98, 0.74),
    st(0.20, 0.14, 0.27, 0.73, 0.79, 1.00, 0.70),
    st(0.30, 0.14, 0.27, 0.71, 0.80, 0.98, 0.66),
    st(0.42, 0.14, 0.27, 0.72, 0.82, 0.97, 0.70),
    st(0.55, 0.14, 0.27, 0.74, 0.82, 0.96, 0.74),
    st(0.68, 0.14, 0.28, 0.77, 0.85, 0.98, 0.78),
    st(0.79, 0.15, 0.29, 0.79, 0.88, 1.00, 0.80),
    st(0.90, 0.17, 0.32, 0.78, 0.86, 0.97, 0.76),
    st(0.97, 0.21, 0.36, 0.74, 0.82, 0.92, 0.70),
    st(1.00, 0.26, 0.40, 0.70, 0.76, 0.84, 0.62),
];

/// A hatchback: blunt nose, high flat waist, the roof running to a square tail.
const HATCH: [Station; 8] = [
    st(0.00, 0.20, 0.32, 0.52, 0.56, 0.85, 0.55),
    st(0.05, 0.15, 0.30, 0.60, 0.66, 0.95, 0.70),
    st(0.15, 0.14, 0.30, 0.66, 0.70, 1.00, 0.74),
    st(0.30, 0.14, 0.30, 0.68, 0.72, 1.00, 0.74),
    st(0.50, 0.14, 0.30, 0.68, 0.72, 1.00, 0.76),
    st(0.70, 0.14, 0.30, 0.69, 0.72, 1.00, 0.78),
    st(0.90, 0.16, 0.32, 0.70, 0.74, 0.98, 0.78),
    st(1.00, 0.22, 0.36, 0.70, 0.74, 0.92, 0.72),
];

/// A mid-engined coupe: low short nose, waist rising to high rear haunches over the engine.
const MID: [Station; 8] = [
    st(0.00, 0.20, 0.28, 0.40, 0.44, 0.80, 0.50),
    st(0.05, 0.14, 0.26, 0.50, 0.56, 0.95, 0.66),
    st(0.15, 0.13, 0.26, 0.62, 0.66, 1.00, 0.72),
    st(0.30, 0.13, 0.26, 0.70, 0.74, 1.00, 0.72),
    st(0.50, 0.13, 0.27, 0.74, 0.78, 1.00, 0.76),
    st(0.70, 0.13, 0.28, 0.80, 0.84, 1.00, 0.80),
    st(0.88, 0.15, 0.30, 0.80, 0.84, 0.98, 0.78),
    st(1.00, 0.22, 0.36, 0.74, 0.78, 0.88, 0.66),
];

/// Cabin glasshouse stations: (station, base height, top height, base half-width share, top half-width share).
/// Segment 0 is the windscreen, 1-2 the roof, 3 the rear window.
type Cabin = [(f32, f32, f32, f32, f32); 5];
const ROADSTER_CABIN: Cabin = [
    (0.42, 0.82, 0.82, 0.90, 0.88),
    (0.52, 0.82, 1.20, 0.90, 0.70),
    (0.585, 0.82, 1.225, 0.90, 0.70),
    (0.65, 0.84, 1.17, 0.92, 0.68),
    (0.72, 0.86, 0.88, 0.92, 0.80),
];
const HATCH_CABIN: Cabin = [
    (0.27, 0.72, 0.72, 0.90, 0.88),
    (0.40, 0.72, 1.20, 0.90, 0.74),
    (0.62, 0.72, 1.225, 0.90, 0.74),
    (0.93, 0.74, 1.16, 0.92, 0.72),
    (0.99, 0.74, 0.80, 0.92, 0.80),
];
const COUPE_CABIN: Cabin = [
    (0.40, 0.80, 0.80, 0.90, 0.88),
    (0.50, 0.80, 1.20, 0.90, 0.70),
    (0.60, 0.80, 1.225, 0.90, 0.70),
    (0.86, 0.82, 0.95, 0.92, 0.70),
    (0.93, 0.84, 0.86, 0.92, 0.80),
];
const MID_CABIN: Cabin = [
    (0.27, 0.70, 0.70, 0.90, 0.88),
    (0.38, 0.72, 1.20, 0.90, 0.70),
    (0.50, 0.74, 1.225, 0.90, 0.70),
    (0.72, 0.80, 1.00, 0.92, 0.70),
    (0.86, 0.82, 0.86, 0.92, 0.80),
];

fn shape(style: apex_spec::BodyStyle) -> (&'static [Station], &'static Cabin) {
    use apex_spec::BodyStyle::*;
    match style {
        Hatchback => (&HATCH, &HATCH_CABIN),
        Coupe => (&PROFILE, &COUPE_CABIN),
        MidEngine => (&MID, &MID_CABIN),
        Roadster | Formula => (&PROFILE, &ROADSTER_CABIN),
    }
}

/// The car's side profile and cabin along its length, from its body style.
fn profile_for(d: &CarDims) -> (Vec<Station>, Cabin) {
    let (p, c) = shape(d.style);
    (p.to_vec(), *c)
}

/// A 2022-on open-wheel single-seater, lofted from cross-sections: a slim raised nose over a multi-element front
/// wing, the survival cell with its cockpit, undercut sidepods that taper into a coke-bottle engine cover with the
/// airbox over the driver's head, the floor and diffuser, the spoon-shaped rear wing and beam wing, the halo,
/// wishbones and mirrors.
///
/// Proportions from the 2022 technical regulations and side and plan photos of 2022-2024 cars: car 2.0 m wide
/// and 0.95 m tall, front wing about 2.0 m span, rear wing about 1.0 m span with its top near 0.9 m, cockpit
/// opening starting about 1.2 m behind the front axle, sidepod inlets about 0.8 m behind it.
fn formula_meshes(d: &CarDims) -> (MeshData, MeshData) {
    let front_x = d.cg_to_front + overhang_front(d);
    let ground = -d.cg_height;
    let fa = d.cg_to_front;
    let ra = d.cg_to_front - d.wheelbase;
    let rear_x = front_x - d.length;
    let half = d.width / 2.0;
    let (mut body, mut trim) = (MeshData::default(), MeshData::default());
    let white = [1.0; 3];
    let carbon = [0.08, 0.08, 0.09];
    let dark = [0.03, 0.03, 0.035];
    let g = |z: f32| ground + z;
    let v = Vec3::new;

    // Nose and survival cell, one smooth loft from the nose tip to the back of the cockpit.
    let cockpit_f = fa - 1.2;
    let cockpit_r = fa - 2.05;
    let chassis: [(f32, f32, f32, f32); 9] = [
        // (x, centre height, half width, half height)
        (front_x - 0.12, 0.25, 0.06, 0.045),
        (front_x - 0.35, 0.27, 0.09, 0.07),
        (fa + 0.45, 0.34, 0.13, 0.11),
        (fa + 0.1, 0.40, 0.17, 0.16),
        (fa - 0.3, 0.42, 0.22, 0.22),
        (fa - 0.8, 0.39, 0.27, 0.28),
        (cockpit_f, 0.38, 0.29, 0.30),
        (cockpit_r, 0.37, 0.29, 0.30),
        (cockpit_r - 0.2, 0.37, 0.27, 0.30),
    ];
    let rings: Vec<Vec<Vec3>> = chassis
        .iter()
        .map(|&(x, cz, hw, hh)| superellipse(x, g(cz), hw, hh, 16, 3.0))
        .collect();
    skin(&mut body, &rings, white, true);
    // Cockpit opening: a dark inset on top of the cell, rounded at the front.
    let top = g(0.38 + 0.30) + 0.004;
    let opening = [
        v(cockpit_f + 0.02, 0.0, top),
        v(cockpit_f - 0.06, 0.17, top),
        v(cockpit_r + 0.05, 0.23, top),
        v(cockpit_r + 0.05, -0.23, top),
        v(cockpit_f - 0.06, -0.17, top),
    ];
    for i in 1..opening.len() - 1 {
        trim.tri([opening[0], opening[i], opening[i + 1]], dark);
    }
    // Driver's helmet, with a dark visor band.
    let hx = cockpit_r + 0.4;
    let helmet: Vec<Vec<Vec3>> = (0..=6)
        .map(|k| {
            let a = k as f32 / 6.0 * std::f32::consts::PI;
            let (r, x) = (a.sin().max(0.02), hx + 0.15 * a.cos());
            superellipse(x, g(0.78), 0.12 * r, 0.12 * r, 10, 2.0)
        })
        .collect();
    skin(&mut trim, &helmet, [0.95, 0.82, 0.12], false);
    beam(
        &mut trim,
        v(hx + 0.13, 0.0, g(0.80)),
        v(hx + 0.13, 0.0, g(0.80)),
        Vec3::new(0.02, 0.2, 0.05),
        dark,
    );

    // Sidepods: inlets beside the cockpit, undercut beneath, falling and narrowing to the rear axle.
    let pods: [(f32, f32, f32, f32, f32); 6] = [
        // (x, outer half width, top, undercut starts, width at the floor)
        (fa - 0.75, 0.58, 0.60, 0.40, 0.34),
        (fa - 1.1, 0.66, 0.60, 0.34, 0.33),
        (fa - 1.9, 0.66, 0.56, 0.28, 0.31),
        (fa - 2.5, 0.58, 0.50, 0.24, 0.28),
        (ra + 0.6, 0.40, 0.42, 0.22, 0.24),
        (ra + 0.1, 0.24, 0.36, 0.20, 0.18),
    ];
    for s in [-1.0f32, 1.0] {
        let rings: Vec<Vec<Vec3>> = pods
            .iter()
            .map(|&(x, w, t, low, under)| {
                let inner = 0.17;
                let w = w.max(inner + 0.05);
                [
                    (inner, 0.10),
                    (under, 0.10),
                    (w, low),
                    (w, t - 0.07),
                    ((w - 0.08).max(inner + 0.02), t),
                    (inner, t),
                ]
                .iter()
                .map(|&(y, z)| v(x, s * y, g(z)))
                .collect()
            })
            .collect();
        skin(&mut body, &rings, white, true);
        // The inlet mouth on the front face.
        let x = pods[0].0 + 0.006;
        trim.quad(
            [
                v(x, s * 0.24, g(0.45)),
                v(x, s * 0.52, g(0.45)),
                v(x, s * 0.52, g(0.57)),
                v(x, s * 0.24, g(0.57)),
            ],
            dark,
        );
        // Mirror on a stalk above the sidepod.
        beam(
            &mut trim,
            v(fa - 0.95, s * 0.30, g(0.66)),
            v(fa - 0.95, s * 0.52, g(0.72)),
            Vec3::new(0.025, 0.025, 0.025),
            carbon,
        );
        beam(
            &mut body,
            v(fa - 0.95, s * 0.48, g(0.75)),
            v(fa - 0.95, s * 0.62, g(0.75)),
            Vec3::new(0.06, 0.06, 0.07),
            white,
        );
    }

    // Engine cover: the airbox over the driver's head, then the coke-bottle taper to the gearbox.
    let cover: [(f32, f32, f32, f32, f32); 5] = [
        // (x, shoulder half width, shoulder height, spine half width, top)
        (cockpit_r + 0.05, 0.20, 0.64, 0.10, 0.95),
        (cockpit_r - 0.4, 0.25, 0.62, 0.10, 0.93),
        (fa - 2.9, 0.21, 0.55, 0.08, 0.80),
        (ra + 0.2, 0.15, 0.46, 0.06, 0.58),
        (ra - 0.45, 0.09, 0.40, 0.05, 0.42),
    ];
    let rings: Vec<Vec<Vec3>> = cover
        .iter()
        .map(|&(x, sw, sz, spine, t)| {
            [
                (-sw, 0.10),
                (sw, 0.10),
                (sw, sz),
                (spine, t),
                (-spine, t),
                (-sw, sz),
            ]
            .iter()
            .map(|&(y, z)| v(x, y, g(z)))
            .collect()
        })
        .collect();
    skin(&mut body, &rings, white, true);
    // Airbox intake above the helmet, and the roll hoop's dark mouth.
    let x = cover[0].0 + 0.006;
    trim.quad(
        [
            v(x, -0.07, g(0.80)),
            v(x, 0.07, g(0.80)),
            v(x, 0.06, g(0.92)),
            v(x, -0.06, g(0.92)),
        ],
        dark,
    );
    // A low fin along the spine.
    beam(
        &mut body,
        v(cockpit_r - 0.4, 0.0, g(0.95)),
        v(ra + 0.1, 0.0, g(0.66)),
        Vec3::new(0.0, 0.015, 0.07),
        white,
    );

    // Halo: a hoop over the cockpit on a centre pillar at the front.
    let pillar = v(cockpit_f + 0.02, 0.0, g(0.68));
    let crown = v(cockpit_f - 0.12, 0.0, g(0.92));
    beam(&mut trim, pillar, crown, Vec3::new(0.0, 0.05, 0.04), carbon);
    for s in [-1.0f32, 1.0] {
        let path = [
            crown,
            v(cockpit_f - 0.3, s * 0.2, g(0.91)),
            v(cockpit_r + 0.55, s * 0.27, g(0.88)),
            v(cockpit_r + 0.25, s * 0.28, g(0.80)),
            v(cockpit_r + 0.12, s * 0.27, g(0.68)),
        ];
        for w in path.windows(2) {
            beam(&mut trim, w[0], w[1], Vec3::new(0.0, 0.045, 0.04), carbon);
        }
    }

    // Floor between the axles, cut back in front of the rear tyres, and the diffuser rising behind them.
    let floor: [(f32, f32, f32); 7] = [
        // (x, half width, bottom)
        (fa - 0.45, 0.30, 0.04),
        (fa - 0.75, 0.76, 0.03),
        (fa - 1.3, 0.82, 0.03),
        (ra + 0.6, 0.80, 0.03),
        (ra + 0.35, 0.58, 0.03),
        (ra - 0.1, 0.52, 0.10),
        (ra - 0.75, 0.50, 0.30),
    ];
    let rings: Vec<Vec<Vec3>> = floor
        .iter()
        .map(|&(x, w, b)| {
            vec![
                v(x, -w, g(b)),
                v(x, w, g(b)),
                v(x, w, g(b + 0.035)),
                v(x, -w, g(b + 0.035)),
            ]
        })
        .collect();
    skin(&mut trim, &rings, carbon, true);
    for s in [-1.0f32, 1.0] {
        // Diffuser side walls.
        trim.quad(
            [
                v(ra + 0.35, s * 0.55, g(0.03)),
                v(ra - 0.75, s * 0.50, g(0.30)),
                v(ra - 0.75, s * 0.50, g(0.42)),
                v(ra + 0.35, s * 0.55, g(0.10)),
            ],
            carbon,
        );
    }

    // Front wing: three elements stacked up and back, rising towards the endplates.
    let fw = half * 0.98;
    let elements: [(f32, f32, f32, f32); 3] = [
        // (leading edge back from the nose tip, chord, height at the centre, rise at the tips)
        (0.02, 0.36, 0.07, 0.03),
        (0.30, 0.22, 0.12, 0.07),
        (0.46, 0.17, 0.18, 0.10),
    ];
    for &(le, chord, z, rise) in &elements {
        let x0 = front_x - le;
        let rings: Vec<Vec<Vec3>> = (0..=10)
            .map(|k| {
                let y = -fw + 2.0 * fw * k as f32 / 10.0;
                let u = (y.abs() / fw).powi(2);
                let zl = g(z + rise * u);
                // The trailing edge sits higher than the leading edge: the element's angle of attack.
                let zt = zl + 0.04 + 0.03 * u;
                vec![
                    v(x0, y, zl),
                    v(x0 - chord, y, zt),
                    v(x0 - chord, y, zt + 0.015),
                    v(x0, y, zl + 0.02),
                ]
            })
            .collect();
        skin(&mut body, &rings, white, false);
    }
    for s in [-1.0f32, 1.0] {
        let y = s * fw;
        trim.quad(
            [
                v(front_x - 0.04, y, g(0.05)),
                v(front_x - 0.66, y, g(0.05)),
                v(front_x - 0.62, y, g(0.33)),
                v(front_x - 0.2, y, g(0.24)),
            ],
            carbon,
        );
    }

    // Rear wing: spoon-shaped main plane and flap, endplates curling over into them, beam wing below.
    let rw = 0.5;
    for &(le, chord, z, droop, thick) in &[
        (0.62, 0.30, 0.78, 0.08, 0.03),
        (0.30, 0.24, 0.86, 0.06, 0.02),
    ] {
        let x0 = rear_x + le;
        let rings: Vec<Vec<Vec3>> = (0..=8)
            .map(|k| {
                let y = -rw + 2.0 * rw * k as f32 / 8.0;
                let u = (y.abs() / rw).powi(3);
                let zl = g(z - droop * u);
                let zt = zl + 0.06;
                vec![
                    v(x0, y, zl),
                    v(x0 - chord, y, zt),
                    v(x0 - chord, y, zt + thick),
                    v(x0, y, zl + thick),
                ]
            })
            .collect();
        skin(&mut body, &rings, white, false);
    }
    for s in [-1.0f32, 1.0] {
        let y = s * (rw + 0.01);
        body.quad(
            [
                v(rear_x + 0.68, y, g(0.62)),
                v(rear_x + 0.03, y, g(0.70)),
                v(rear_x + 0.03, y, g(0.93)),
                v(rear_x + 0.45, y, g(0.86)),
            ],
            white,
        );
    }
    let x0 = rear_x + 0.4;
    let rings: Vec<Vec<Vec3>> = [-0.42f32, 0.42]
        .iter()
        .map(|&y| {
            vec![
                v(x0, y, g(0.38)),
                v(x0 - 0.22, y, g(0.42)),
                v(x0 - 0.22, y, g(0.44)),
                v(x0, y, g(0.40)),
            ]
        })
        .collect();
    skin(&mut trim, &rings, carbon, false);
    // Swan-neck pylon from the gearbox up to the main plane.
    beam(
        &mut trim,
        v(ra - 0.35, 0.0, g(0.40)),
        v(rear_x + 0.45, 0.0, g(0.80)),
        Vec3::new(0.0, 0.03, 0.06),
        carbon,
    );

    // Wishbones from the chassis and gearbox to the wheels.
    let track_f = (half - d.front_tyre_width / 2.0 - 0.03).min(0.82);
    let track_r = (half - d.rear_tyre_width / 2.0 - 0.03).min(0.82);
    for s in [-1.0f32, 1.0] {
        let hub_f = fa;
        let wy = s * (track_f - d.front_tyre_width * 0.5);
        for (z_in, z_out) in [(0.48, 0.50), (0.24, 0.22)] {
            for dx in [0.28f32, -0.28] {
                beam(
                    &mut trim,
                    v(hub_f + dx, s * 0.2, g(z_in)),
                    v(hub_f, wy, g(z_out)),
                    Vec3::new(0.0, 0.03, 0.025),
                    carbon,
                );
            }
        }
        let wy = s * (track_r - d.rear_tyre_width * 0.55);
        for (z_in, z_out) in [(0.44, 0.48), (0.22, 0.20)] {
            for dx in [0.25f32, -0.2] {
                beam(
                    &mut trim,
                    v(ra + dx, s * 0.14, g(z_in)),
                    v(ra, wy, g(z_out)),
                    Vec3::new(0.0, 0.03, 0.025),
                    carbon,
                );
            }
        }
    }
    for vert in &mut body.vertices {
        let ao = bodies::sill_arch_ao(
            vert.pos[0] - fa,
            vert.pos[2] - ground,
            vert.normal[2],
            d.wheelbase,
            d.tyre_radius,
            0.84,
        );
        vert.color = vert.color.map(|c| c * ao);
    }
    (body, trim)
}

/// A closed ring of `n` points round a superellipse in the y-z plane at `x`: exponent 2 is an ellipse, higher
/// is boxier.
fn superellipse(x: f32, cz: f32, hw: f32, hh: f32, n: usize, power: f32) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let (c, s) = (a.cos(), a.sin());
            let e = 2.0 / power;
            Vec3::new(
                x,
                hw * c.signum() * c.abs().powf(e),
                cz + hh * s.signum() * s.abs().powf(e),
            )
        })
        .collect()
}

/// Join closed rings of points (each the same count) into a flat-shaded skin, its faces facing away from the
/// rings' centres. `caps` closes both ends.
fn skin(m: &mut MeshData, rings: &[Vec<Vec3>], color: [f32; 3], caps: bool) {
    let centre = |r: &[Vec3]| r.iter().copied().sum::<Vec3>() / r.len() as f32;
    for w in rings.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let mid = (centre(a) + centre(b)) / 2.0;
        let n = a.len();
        for i in 0..n {
            let j = (i + 1) % n;
            let mut q = [a[i], a[j], b[j], b[i]];
            let face = (q[1] - q[0]).cross(q[2] - q[0]) + (q[2] - q[0]).cross(q[3] - q[0]);
            if face.dot((q[0] + q[1] + q[2] + q[3]) / 4.0 - mid) < 0.0 {
                q.reverse();
            }
            m.quad(q, color);
        }
    }
    if caps {
        let (first, last) = (&rings[0], &rings[rings.len() - 1]);
        let along = centre(last) - centre(first);
        for (r, out) in [(first, -along), (last, along)] {
            let c = centre(r);
            for i in 0..r.len() {
                let mut t = [c, r[i], r[(i + 1) % r.len()]];
                if (t[1] - t[0]).cross(t[2] - t[0]).dot(out) < 0.0 {
                    t.swap(1, 2);
                }
                m.tri(t, color);
            }
        }
    }
}

/// A straight box from `a` to `b`, `size.y` wide and `size.z` tall across it (`size.x` adds to its length).
fn beam(m: &mut MeshData, a: Vec3, b: Vec3, size: Vec3, color: [f32; 3]) {
    let d = b - a;
    let len = d.length() + size.x;
    let rot = if d.length() < 1e-6 {
        Quat::IDENTITY
    } else {
        Quat::from_rotation_arc(Vec3::X, d / d.length())
    };
    let n = m.vertices.len();
    m.append(
        &MeshData::unit_box(),
        Mat4::from_scale_rotation_translation(
            Vec3::new(len.max(0.01), size.y, size.z),
            rot,
            (a + b) / 2.0,
        ),
    );
    for vert in &mut m.vertices[n..] {
        vert.color = color;
    }
}

/// Where the front axle sits along the car, as a share of the front overhang plus wheelbase.
fn overhang_front(d: &CarDims) -> f32 {
    (d.length - d.wheelbase) * 0.53
}

/// Painted body, trim, head/accent lamps and dynamic tail/brake lamps in the body frame.
fn car_mesh_parts(d: &CarDims) -> (MeshData, MeshData, Option<MeshData>, Option<MeshData>) {
    if let Some(which) = d.detailed {
        let m = bodies::build(
            which,
            &bodies::Placement {
                front_axle: d.cg_to_front,
                wheelbase: d.wheelbase,
                ground: -d.cg_height + d.fitted.ride_mm as f32 / 1000.0,
                length: d.length,
                width: d.width,
                height: d.height,
                tyre_radius: d.tyre_radius,
            },
            d.fitted.pieces,
        );
        return (m.body, m.trim, Some(m.lamps), Some(m.tail_lamps));
    }
    let (body, trim) = body_meshes(d);
    (body, trim, None, None)
}

/// Painted body, trim and (on detailed bodies) lamp meshes in the body frame.
pub fn car_mesh_data(d: &CarDims) -> (MeshData, MeshData, Option<MeshData>) {
    let (body, trim, lamps, tail_lamps) = car_mesh_parts(d);
    let combined = match (lamps, tail_lamps) {
        (Some(mut l), Some(t)) => {
            l.append(&t, Mat4::IDENTITY);
            Some(l)
        }
        (l, t) => l.or(t),
    };
    (body, trim, combined)
}

/// Painted body and trim meshes in the body frame (x forward, y left, z up, origin at the centre of gravity).
pub fn body_meshes(d: &CarDims) -> (MeshData, MeshData) {
    if d.style == apex_spec::BodyStyle::Formula {
        return formula_meshes(d);
    }
    let (profile, cabin) = profile_for(d);
    let (profile, cabin) = (&profile[..], &cabin);
    let hs = d.height / 1.225;
    let half = d.width / 2.0;
    let front_x = d.cg_to_front + overhang_front(d);
    let ground = -d.cg_height;
    let axle_f = overhang_front(d) / d.length;
    let axle_r = (overhang_front(d) + d.wheelbase) / d.length;
    let arch_r = d.tyre_radius * 1.12;

    // Add arch stations, then sort along the car.
    let mut stations: Vec<Station> = profile.to_vec();
    for axle in [axle_f, axle_r] {
        for k in [-1.0f32, -0.7, -0.35, 0.0, 0.35, 0.7, 1.0] {
            let f = axle + k * arch_r / d.length;
            stations.push(interp(profile, f));
        }
    }
    stations.sort_by(|a, b| a.f.total_cmp(&b.f));
    stations.dedup_by(|a, b| (a.f - b.f).abs() < 1e-4);
    // Lift the lower edge over each wheel into a round arch.
    for s in &mut stations {
        for axle in [axle_f, axle_r] {
            let dx = (s.f - axle) * d.length;
            if dx.abs() < arch_r {
                let arch = d.tyre_radius + (arch_r * arch_r - dx * dx).sqrt();
                let arch = arch / hs;
                s.bottom = s.bottom.max(arch.min(s.belt - 0.05));
                s.side = s.side.max(arch.min(s.belt - 0.04));
            }
        }
    }

    let ring = |s: &Station| -> [Vec3; 8] {
        let x = front_x - s.f * d.length;
        let p = |y: f32, z: f32| Vec3::new(x, y * half, ground + z * hs);
        [
            p(-0.86 * s.belt_w, s.bottom),
            p(-0.99 * s.belt_w, s.side),
            p(-s.belt_w, s.belt),
            p(-s.top_w, s.top),
            p(s.top_w, s.top),
            p(s.belt_w, s.belt),
            p(0.99 * s.belt_w, s.side),
            p(0.86 * s.belt_w, s.bottom),
        ]
    };
    let mut body = MeshData::default();
    let white = [1.0; 3];
    let rings: Vec<[Vec3; 8]> = stations.iter().map(ring).collect();
    for w in rings.windows(2) {
        let (a, b) = (w[0], w[1]);
        for k in 0..7 {
            // a is further forward; winding counter-clockwise seen from outside.
            body.quad([a[k], a[k + 1], b[k + 1], b[k]], white);
        }
    }
    // Nose and tail caps.
    let cap = |m: &mut MeshData, r: &[Vec3; 8], forward: bool| {
        for k in 1..7 {
            if forward {
                m.tri([r[0], r[k + 1], r[k]], white);
            } else {
                m.tri([r[0], r[k], r[k + 1]], white);
            }
        }
    };
    cap(&mut body, &rings[0], true);
    cap(&mut body, &rings[rings.len() - 1], false);
    fix_winding(
        &mut body,
        Vec3::new(front_x - d.length / 2.0, 0.0, ground + 0.5 * hs),
    );
    for v in &mut body.vertices {
        let ao = bodies::sill_arch_ao(
            v.pos[0] - d.cg_to_front,
            v.pos[2] - ground,
            v.normal[2],
            d.wheelbase,
            d.tyre_radius,
            0.83,
        );
        v.color = v.color.map(|c| c * ao);
    }

    // Trim: windscreen, soft top and rear window as one loft over the cockpit.
    let mut trim = MeshData::default();
    let glass = [0.32, 0.42, 0.52];
    let roof = [0.09, 0.09, 0.1];
    let tx = |f: f32| front_x - f * d.length;
    let cring = |c: &(f32, f32, f32, f32, f32)| -> [Vec3; 4] {
        let x = tx(c.0);
        [
            Vec3::new(x, -c.3 * half, ground + c.1 * hs),
            Vec3::new(x, -c.4 * half, ground + c.2 * hs),
            Vec3::new(x, c.4 * half, ground + c.2 * hs),
            Vec3::new(x, c.3 * half, ground + c.1 * hs),
        ]
    };
    for (i, w) in cabin.windows(2).enumerate() {
        let (a, b) = (cring(&w[0]), cring(&w[1]));
        // Segment 0 is the windscreen, 1-2 the hood, 3 the rear window.
        let top = match i {
            0 => glass,
            3 => [0.2, 0.22, 0.26],
            _ => roof,
        };
        trim.quad(
            [a[0], a[1], b[1], b[0]],
            if i == 0 { glass } else { [0.18, 0.22, 0.28] },
        );
        trim.quad([a[1], a[2], b[2], b[1]], top);
        trim.quad(
            [a[2], a[3], b[3], b[2]],
            if i == 0 { glass } else { [0.18, 0.22, 0.28] },
        );
    }
    // Windscreen frame, grille and underbody.
    let grille_x = front_x + 0.01;
    trim.quad(
        [
            Vec3::new(grille_x, -0.42 * half, ground + 0.24 * hs),
            Vec3::new(grille_x, 0.42 * half, ground + 0.24 * hs),
            Vec3::new(grille_x, 0.36 * half, ground + 0.40 * hs),
            Vec3::new(grille_x, -0.36 * half, ground + 0.40 * hs),
        ],
        [0.05, 0.05, 0.06],
    );
    let under = MeshData::unit_box();
    trim.append(
        &under,
        Mat4::from_scale_rotation_translation(
            Vec3::new(d.length * 0.82, d.width * 0.74, 0.16 * hs),
            Quat::IDENTITY,
            Vec3::new(front_x - d.length * 0.5, 0.0, ground + 0.24 * hs),
        ),
    );
    let n = trim.vertices.len();
    for v in &mut trim.vertices[n - 24..] {
        v.color = [0.1, 0.1, 0.11];
    }
    fix_winding(
        &mut trim,
        Vec3::new(front_x - d.length / 2.0, 0.0, ground + 0.6 * hs),
    );
    for v in &mut trim.vertices {
        if v.color != glass {
            let ao = bodies::sill_arch_ao(
                v.pos[0] - d.cg_to_front,
                v.pos[2] - ground,
                v.normal[2],
                d.wheelbase,
                d.tyre_radius,
                0.72,
            );
            v.color = v.color.map(|c| c * ao);
        }
    }
    (body, trim)
}

/// Linear interpolation between profile stations.
fn interp(p: &[Station], f: f32) -> Station {
    let f = f.clamp(0.0, 1.0);
    for w in p.windows(2) {
        if f <= w[1].f {
            let t = (f - w[0].f) / (w[1].f - w[0].f).max(1e-6);
            let l = |a: f32, b: f32| a + (b - a) * t;
            let (a, b) = (w[0], w[1]);
            return st(
                f,
                l(a.bottom, b.bottom),
                l(a.side, b.side),
                l(a.belt, b.belt),
                l(a.top, b.top),
                l(a.belt_w, b.belt_w),
                l(a.top_w, b.top_w),
            );
        }
    }
    p[p.len() - 1]
}

/// Make every flat face's normal point away from `centre`, so lighting is right whichever way a face was wound.
/// The body is convex enough in cross-section for this to hold.
fn fix_winding(m: &mut MeshData, centre: Vec3) {
    for tri in m.indices.chunks_mut(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from(m.vertices[i as usize].pos));
        let n = (b - a).cross(c - a);
        let mid = (a + b + c) / 3.0;
        if n.dot(mid - centre) < 0.0 {
            tri.swap(1, 2);
        }
    }
    // Flat normals were computed per face; recompute them from the (possibly swapped) winding.
    for tri in m.indices.clone().chunks(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from(m.vertices[i as usize].pos));
        let n = (b - a).cross(c - a).normalize_or_zero();
        for &i in tri {
            m.vertices[i as usize].normal = n.to_array();
        }
    }
}

/// The draw items for a car, built from its [`CarMeshes`].
pub fn car_items(d: &CarDims, pose: &CarPose, look: &CarLook, meshes: &CarMeshes) -> Vec<DrawItem> {
    car_items_open(d, pose, look, meshes, 0.0, 1.0)
}

/// [`car_items`] with the engine lid `open` (0 shut to 1 fully open), the engine showing under it, and the
/// engine upgrade's parts `fit` of the way down into place (0 hovering above, 1 fitted).
pub fn car_items_open(
    d: &CarDims,
    pose: &CarPose,
    look: &CarLook,
    meshes: &CarMeshes,
    open: f32,
    fit: f32,
) -> Vec<DrawItem> {
    let body = Mat4::from_rotation_translation(pose.rotation, pose.position);
    let ground = -d.cg_height;
    let front = d.cg_to_front + overhang_front(d);
    let rear = front - d.length;
    let mid = (front + rear) / 2.0;
    let w = d.width;
    let boxes = meshes.boxes;
    let wheels = meshes.wheels;
    // A ghost is drawn as a see-through dither pattern: the shader reads a negative light amount as "ghost"
    // (`-1.0 - lit`). For glossy materials (`4.0`, `5.0`), ghosts fall back to plain lit (`-2.0`).
    let lit = |a: f32| if look.ghost { -1.0 - a } else { a };
    let mat = |m: f32| if look.ghost { -2.0 } else { m };
    let braking = look.braking.clamp(0.0, 1.0);
    let mut items = Vec::new();
    let paint = look.paint;
    items.push(DrawItem {
        mesh: meshes.body,
        model: body,
        // A livery is marked by 10 + its index; plain car paint uses glossy material 4.0.
        color: [
            paint[0],
            paint[1],
            paint[2],
            match look.livery {
                Some(i) if !look.ghost && (i as usize) < crate::livery::MAX_LIVERIES => {
                    10.0 + f32::from(i)
                }
                _ => mat(4.0),
            },
        ],
    });
    items.push(DrawItem {
        mesh: meshes.trim,
        model: body,
        color: [1.0, 1.0, 1.0, mat(5.0)],
    });
    if let Some(lamps) = meshes.lamps {
        items.push(DrawItem {
            mesh: lamps,
            model: body,
            color: [1.0, 1.0, 1.0, lit(0.0)],
        });
    }
    if let Some(tail_lamps) = meshes.tail_lamps {
        let tail_col = if braking > 0.05 {
            [1.0, 0.14 + 0.14 * braking, 0.09 + 0.07 * braking]
        } else {
            [0.60, 0.07, 0.06]
        };
        items.push(DrawItem {
            mesh: tail_lamps,
            model: body,
            color: [tail_col[0], tail_col[1], tail_col[2], lit(0.0)],
        });
    }
    if let Some(e) = &meshes.engine {
        let lid = body * e.bay.lid.transform(open);
        let mut paint_item = items[0];
        paint_item.mesh = e.lid_body;
        paint_item.model = lid;
        items.push(paint_item);
        if let Some(t) = e.lid_trim {
            items.push(DrawItem {
                mesh: t,
                model: lid,
                color: [1.0, 1.0, 1.0, mat(5.0)],
            });
        }
        if open > 0.01 {
            let dark = [paint[0] * 0.45, paint[1] * 0.45, paint[2] * 0.45];
            // The bay: a floor under the engine and inner walls in a darker shade of the paint.
            let (c, s) = e.bay.floor;
            let lid = &e.bay.lid;
            let wall_h = (e.bay.wall_top - c.z).max(0.1);
            let walls = [
                (c, s, [0.2, 0.21, 0.24]),
                (
                    Vec3::new(c.x, lid.half_y - 0.07, c.z + wall_h / 2.0),
                    Vec3::new(s.x / 0.85, 0.04, wall_h),
                    dark,
                ),
                (
                    Vec3::new(c.x, -lid.half_y + 0.07, c.z + wall_h / 2.0),
                    Vec3::new(s.x / 0.85, 0.04, wall_h),
                    dark,
                ),
            ];
            // Closed at both ends too, so the inside of the bodywork never shows through the opening.
            let ends = lid.x.map(|x| {
                (
                    Vec3::new(x + (c.x - x).signum() * 0.03, 0.0, c.z + wall_h / 2.0),
                    Vec3::new(0.04, lid.half_y * 2.0 + 0.06, wall_h),
                    dark,
                )
            });
            for (c, s, col) in walls.into_iter().chain(ends) {
                items.push(DrawItem {
                    mesh: meshes.boxes,
                    model: body * Mat4::from_scale_rotation_translation(s, Quat::IDENTITY, c),
                    color: [col[0], col[1], col[2], lit(1.0)],
                });
            }
            let at = body * e.bay.place;
            items.push(DrawItem {
                mesh: e.engine,
                model: at,
                color: [1.0, 1.0, 1.0, lit(1.0)],
            });
            if let Some(x) = e.extra {
                // The parts drop in from above and settle with a small bounce.
                let t = fit.clamp(0.0, 1.0);
                let drop = (1.0 - t) * (1.0 - t) * 0.7
                    - (t * std::f32::consts::PI).sin() * 0.03 * (1.0 - t);
                items.push(DrawItem {
                    mesh: x,
                    model: Mat4::from_translation(Vec3::Z * drop) * at,
                    color: [1.0, 1.0, 1.0, lit(1.0)],
                });
            }
        }
    }
    let none = Quat::IDENTITY;
    let z = |h: f32| ground + h * d.height / 1.225;
    let dark = [paint[0] * 0.55, paint[1] * 0.55, paint[2] * 0.55];
    let mut part = |centre: Vec3, size: Vec3, rot: Quat, color: [f32; 3]| {
        let m = body * Mat4::from_scale_rotation_translation(size, rot, centre);
        items.push(DrawItem {
            mesh: boxes,
            model: m,
            color: [color[0], color[1], color[2], lit(1.0)],
        });
    };
    let formula = d.style == apex_spec::BodyStyle::Formula;
    let detailed = d.detailed.is_some();
    // Lights, brake flares, grille, bumpers.
    let mut lamps = Vec::new();
    let mut lamp = |c: Vec3, s: Vec3, col: [f32; 3]| lamps.push((c, s, col));
    let brake_col = [1.0, 0.16 + 0.14 * braking, 0.10 + 0.08 * braking];
    if detailed && braking > 0.05 {
        if let Some(strips) = meshes.brake_strips {
            for (c, s) in strips {
                lamp(c, s, brake_col);
            }
        }
    }
    if formula {
        // Rain / harvest / brake light at the back of the floor.
        let rain_col = if braking > 0.05 {
            brake_col
        } else {
            [0.72, 0.10, 0.08]
        };
        lamp(
            Vec3::new(rear + 0.25, 0.0, ground + 0.35),
            Vec3::new(0.04, 0.12, 0.06),
            rain_col,
        );
    }
    if !formula && !detailed {
        let tail_col = if braking > 0.05 {
            brake_col
        } else {
            [0.64, 0.08, 0.07]
        };
        let tail_s = if braking > 0.05 {
            Vec3::new(0.07, 0.29, 0.08)
        } else {
            Vec3::new(0.06, 0.26, 0.07)
        };
        for side in [-1.0f32, 1.0] {
            lamp(
                Vec3::new(front - 0.12, side * w * 0.34, z(0.56)),
                Vec3::new(0.22, 0.3, 0.06),
                [1.0, 0.95, 0.78],
            );
            lamp(
                Vec3::new(rear - 0.01, side * w * 0.33, z(0.68)),
                tail_s,
                tail_col,
            );
        }
        if braking > 0.05 {
            // Centre high-mount stop lamp strip.
            lamp(
                Vec3::new(rear + 0.04, 0.0, z(0.77)),
                Vec3::new(0.05, w * 0.24, 0.035),
                brake_col,
            );
        }
    }
    // Rear diffuser and twin tailpipes.
    if !formula && !detailed {
        part(
            Vec3::new(rear + 0.06, 0.0, z(0.3)),
            Vec3::new(0.1, w * 0.62, 0.1),
            none,
            dark,
        );
        for side in [-1.0f32, 1.0] {
            part(
                Vec3::new(rear + 0.02, side * w * 0.14, z(0.26)),
                Vec3::new(0.12, 0.09, 0.07),
                none,
                [0.55, 0.55, 0.58],
            );
        }
    }
    for (c, s, col) in lamps {
        let m = body * Mat4::from_scale_rotation_translation(s, none, c);
        items.push(DrawItem {
            mesh: boxes,
            model: m,
            color: [col[0], col[1], col[2], lit(0.0)],
        });
    }
    // Staggered front/rear wheels.
    for (i, wp) in pose.wheels.iter().enumerate() {
        let (radius, width) = d.wheel_dims(i);
        let rot = Quat::from_rotation_z(wp.steer) * Quat::from_rotation_y(wp.spin);
        let size = Vec3::new(radius * 2.0, width, radius * 2.0);
        let m = body * Mat4::from_scale_rotation_translation(size, rot, wp.centre);
        items.push(DrawItem {
            mesh: wheels,
            model: m,
            color: [1.0, 1.0, 1.0, lit(1.0)],
        });
        if formula {
            // 18-inch wheel covers: flat dark discs over the spokes, leaving the rim's edge and the tyre showing.
            let cover = Vec3::new(radius * 1.3, width + 0.012, radius * 1.3);
            items.push(DrawItem {
                mesh: wheels,
                model: body * Mat4::from_scale_rotation_translation(cover, rot, wp.centre),
                color: [0.16, 0.16, 0.18, lit(1.0)],
            });
        }
    }
    if look.ghost {
        return items;
    }
    // Contact shadow aligned to the terrain normal and tapered gently with ride height.
    let mut up = look.ground_normal.unwrap_or(Vec3::Z).normalize_or(Vec3::Z);
    if up.z < 0.0 {
        up = -up;
    }
    let car_fwd = pose.rotation * Vec3::X;
    let fwd = (car_fwd - up * car_fwd.dot(up)).normalize_or(Vec3::X);
    let left = up.cross(fwd).normalize_or(Vec3::Y);
    let fwd = left.cross(up).normalize_or(Vec3::X);
    let shadow_rot = Quat::from_mat3(&Mat3::from_cols(fwd, left, up));
    let clearance = (pose.position.z - d.cg_height - pose.ground_z).max(0.0);
    let taper = (1.0 - clearance * 0.45).clamp(0.45, 1.0);
    let shade = 0.08 + (1.0 - taper) * 0.14;
    let ground_anchor = Vec3::new(pose.position.x, pose.position.y, pose.ground_z);
    let shadow_pos = ground_anchor + fwd * mid + up * 0.022;
    let shadow = Mat4::from_scale_rotation_translation(
        Vec3::new(d.length * 0.82 * taper, w * 0.84 * taper, 0.012),
        shadow_rot,
        shadow_pos,
    );
    items.push(DrawItem {
        mesh: boxes,
        model: shadow,
        color: [shade, shade + 0.005, shade + 0.025, 0.0],
    });
    items
}

/// Where the driver's eyes are, in the body frame: behind the middle of the wheelbase, on the left (in the middle
/// of a single-seater), at head height.
pub fn driver_eye(d: &CarDims) -> Vec3 {
    if d.style == apex_spec::BodyStyle::Formula {
        let seat = d.cg_to_front - d.wheelbase * 0.66;
        return Vec3::new(seat, 0.0, (d.height * 0.78 - d.cg_height).max(0.35));
    }
    let seat = d.cg_to_front - d.wheelbase * 0.62;
    Vec3::new(
        seat,
        d.width * 0.21,
        (d.height * 0.9 - d.cg_height).max(0.5),
    )
}

/// The car seen from the driver's seat, in place of [`car_items`] (whose body would wrap the camera): dashboard,
/// steering wheel, windscreen pillars and header, and the bonnet (or a single-seater's nose and front wheels) ahead.
pub fn cockpit_items(
    d: &CarDims,
    pose: &CarPose,
    look: &CarLook,
    meshes: &CarMeshes,
) -> Vec<DrawItem> {
    let body = Mat4::from_rotation_translation(pose.rotation, pose.position);
    let eye = driver_eye(d);
    let front = d.cg_to_front + overhang_front(d);
    let paint = look.paint;
    let trim = [0.07, 0.07, 0.08];
    let dash = [0.12, 0.12, 0.13];
    let mut items = Vec::with_capacity(20);
    let mut part_mat = |centre: Vec3, size: Vec3, rot: Quat, color: [f32; 3], mat: f32| {
        items.push(DrawItem {
            mesh: meshes.boxes,
            model: body * Mat4::from_scale_rotation_translation(size, rot, centre),
            color: [color[0], color[1], color[2], mat],
        });
    };
    let none = Quat::IDENTITY;
    // Steering wheel: rim + hub + spokes + bright red top-center marker, rotating around its steering column.
    let wheel_at = eye + Vec3::new(0.48, 0.0, -0.36);
    let tilt = Quat::from_rotation_y(-0.35);
    let wheel_rot = tilt * Quat::from_rotation_x(-pose.wheels[0].steer * 6.0);
    let r = if d.style == apex_spec::BodyStyle::Formula {
        0.13
    } else {
        0.18
    };
    for (dy, dz, sy, sz) in [
        (0.0, r, 2.0 * r, 0.035),
        (0.0, -r, 2.0 * r, 0.035),
        (r, 0.0, 0.035, 2.0 * r),
        (-r, 0.0, 0.035, 2.0 * r),
        // Centre hub, horizontal spokes and lower spoke so wheel rotation reads unmistakably.
        (0.0, 0.0, 1.85 * r, 0.032),
        (0.0, -r * 0.5, 0.032, r),
    ] {
        part_mat(
            wheel_at + wheel_rot * Vec3::new(0.0, dy, dz),
            Vec3::new(0.03, sy, sz),
            wheel_rot,
            trim,
            1.0,
        );
    }
    // Bright motorsport red top-center steering wheel stripe.
    part_mat(
        wheel_at + wheel_rot * Vec3::new(-0.004, 0.0, r),
        Vec3::new(0.036, 0.038, 0.042),
        wheel_rot,
        [0.96, 0.14, 0.10],
        0.0,
    );
    if d.style == apex_spec::BodyStyle::Formula {
        // Cockpit sides, the nose running out ahead, and the steered/spinning front wheels out on their arms.
        let side = d.width * 0.17;
        for s in [-1.0, 1.0] {
            part_mat(
                eye + Vec3::new(0.2, s * side, -0.3),
                Vec3::new(1.2, 0.08, 0.16),
                none,
                paint,
                4.0,
            );
        }
        let nose_len = (front - eye.x - 0.5).max(0.5);
        part_mat(
            Vec3::new(eye.x + 0.5 + nose_len / 2.0, 0.0, eye.z - 0.42),
            Vec3::new(nose_len, 0.3, 0.14),
            none,
            paint,
            4.0,
        );
        let (radius, width) = d.wheel_dims(0);
        for wp in &pose.wheels[0..2] {
            let rot = Quat::from_rotation_z(wp.steer) * Quat::from_rotation_y(wp.spin);
            let size = Vec3::new(radius * 2.0, width, radius * 2.0);
            items.push(DrawItem {
                mesh: meshes.wheels,
                model: body * Mat4::from_scale_rotation_translation(size, rot, wp.centre),
                color: [1.0, 1.0, 1.0, 1.0],
            });
            let cover = Vec3::new(radius * 1.3, width + 0.012, radius * 1.3);
            items.push(DrawItem {
                mesh: meshes.wheels,
                model: body * Mat4::from_scale_rotation_translation(cover, rot, wp.centre),
                color: [0.16, 0.16, 0.18, 1.0],
            });
        }
        return items;
    }
    // Dashboard across the car, its top just under the line of sight.
    let dash_x = eye.x + 0.78;
    part_mat(
        Vec3::new(dash_x, 0.0, eye.z - 0.41),
        Vec3::new(0.4, d.width * 0.9, 0.12),
        none,
        dash,
        1.0,
    );
    // Bonnet from the scuttle to the nose, falling slightly towards the front (glossy car paint).
    let start = dash_x + 0.2;
    let len = (front - start).max(0.4);
    let fall = Quat::from_rotation_y(0.06);
    part_mat(
        Vec3::new(start + len / 2.0, 0.0, eye.z - 0.47 - 0.03 * len),
        Vec3::new(len, d.width * 0.88, 0.06),
        fall,
        paint,
        4.0,
    );
    // Windscreen pillars, raked back, and the header rail across the top of the screen.
    let rake = Quat::from_rotation_y(-0.62);
    for s in [-1.0, 1.0] {
        part_mat(
            Vec3::new(dash_x - 0.05, s * d.width * 0.45, eye.z - 0.05),
            Vec3::new(0.05, 0.06, 0.62),
            rake,
            trim,
            1.0,
        );
    }
    part_mat(
        Vec3::new(dash_x - 0.32, 0.0, eye.z + 0.2),
        Vec3::new(0.08, d.width * 0.9, 0.05),
        none,
        trim,
        1.0,
    );
    items
}
