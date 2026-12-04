//! The car: a body lofted from the real car's profile, trim, lamps and wheels, posed from the physics each frame.

use glam::{EulerRot, Mat4, Quat, Vec3};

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
    pub tyre_radius: f32,
    pub tyre_width: f32,
    pub style: apex_spec::BodyStyle,
    /// A side profile traced from photos of the real car, when we have one for this vehicle.
    pub traced: Option<Traced>,
}

/// Cars with a side profile traced from reference photos (see `traced_shape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Traced {
    HotHatch,
    Rotary,
    FlatSix,
    V8Gt,
    V10,
}

impl Traced {
    /// The traced profile for a stock vehicle id, if there is one.
    pub fn for_vehicle(id: &str) -> Option<Self> {
        Some(match id {
            "hot-hatch-gti-mk8" => Self::HotHatch,
            "rotary-rx8" => Self::Rotary,
            "flat6-cayman-gt4" => Self::FlatSix,
            "v8-gt-amg-gt" => Self::V8Gt,
            "v10-supercar-lfa" => Self::V10,
            _ => return None,
        })
    }
}

/// One wheel, in the car's body frame (x forward, y left, z up, origin at the centre of gravity).
impl CarDims {
    /// Dimensions from a vehicle spec's body and rear tyres. `None` if either component is missing.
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
        let (tyre_radius, tyre_width) = spec.components.iter().find_map(|c| match c {
            Component::Tyre {
                axle: Axle::Rear,
                width_mm,
                aspect_pct,
                rim_in,
                ..
            } => Some((
                rim_in.v * 0.0254 / 2.0 + width_mm.v * aspect_pct.v / 100.0 / 1000.0,
                width_mm.v / 1000.0,
            )),
            _ => None,
        })?;
        Some(Self {
            length: length_m.v as f32,
            width: width_m.v as f32,
            height: height_m.v as f32,
            cg_height: cg_height_m.v as f32,
            // The centre of gravity sits behind the front axle by the rear axle's share of the weight.
            cg_to_front: (wheelbase_m.v * (1.0 - front_weight_share.v)) as f32,
            wheelbase: wheelbase_m.v as f32,
            tyre_radius: tyre_radius as f32,
            tyre_width: tyre_width as f32,
            style: style
                .as_ref()
                .map_or(apex_spec::BodyStyle::Roadster, |q| q.v),
            traced: Traced::for_vehicle(&spec.id),
        })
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
}

impl Default for CarLook {
    fn default() -> Self {
        Self {
            paint: [0.85, 0.16, 0.14],
            roof: [0.1, 0.1, 0.11],
            ghost: false,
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
}

impl CarMeshes {
    pub fn new(renderer: &mut crate::Renderer, device: &wgpu::Device, d: &CarDims) -> Self {
        let (body, trim) = body_meshes(d);
        Self {
            boxes: renderer.box_mesh(),
            wheels: renderer.wheel_mesh(),
            body: renderer.add_mesh(device, &body),
            trim: renderer.add_mesh(device, &trim),
        }
    }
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

/// Side profiles traced from Wikimedia Commons photos of the real cars, scaled so the roof is at 1.225
/// (heights are then scaled to the car's published height like the tables above). Stations are placed
/// relative to the axles rather than along the length, so the wheels line up whatever the photo's
/// perspective: u = 0 nose, 1 front axle, 2 rear axle, 3 tail. Plan widths follow the body style.
/// Reference photos (File: pages on commons.wikimedia.org):
/// - hot hatch: "VW Golf VII GTi CS Seite.JPG" (the Mk8 keeps the Mk7's side profile)
/// - rotary: "Mazda RX-8 - 012.jpg"
/// - flat six: "ESET Cup 2024 Spielberg Nr. 23 Stuflek (side).jpg" (a Cayman GT4 Clubsport)
/// - V8 GT: "Mercedes-AMG GT S in Sochi, left side.jpg"
/// - V10: "White Lexus LFA side.jpg"
type Traced8 = [Station; 9];
const GTI_TRACE: Traced8 = [
    st(0.0, 0.18, 0.36, 0.60, 0.63, 0.85, 0.55),
    st(0.5, 0.15, 0.32, 0.76, 0.80, 0.97, 0.72),
    st(1.0, 0.15, 0.32, 0.84, 0.86, 1.00, 0.74),
    st(1.25, 0.15, 0.32, 0.84, 0.86, 1.00, 0.74),
    st(1.5, 0.15, 0.32, 0.84, 0.86, 1.00, 0.76),
    st(1.75, 0.15, 0.32, 0.85, 0.87, 1.00, 0.78),
    st(2.0, 0.16, 0.33, 0.87, 0.88, 1.00, 0.78),
    st(2.5, 0.20, 0.38, 0.85, 0.88, 0.98, 0.78),
    st(3.0, 0.24, 0.48, 0.78, 0.84, 0.92, 0.72),
];
const GTI_CABIN: Cabin = [
    (1.15, 0.86, 0.86, 0.90, 0.88),
    (1.39, 0.86, 1.21, 0.90, 0.74),
    (1.64, 0.86, 1.225, 0.90, 0.74),
    (2.48, 0.87, 1.20, 0.92, 0.72),
    (2.8, 0.86, 0.93, 0.92, 0.80),
];
const RX8_TRACE: Traced8 = [
    st(0.0, 0.20, 0.46, 0.60, 0.63, 0.82, 0.52),
    st(0.4, 0.17, 0.36, 0.75, 0.75, 0.96, 0.68),
    st(0.8, 0.17, 0.34, 0.85, 0.82, 1.00, 0.70),
    st(1.0, 0.18, 0.34, 0.86, 0.83, 1.00, 0.70),
    st(1.25, 0.24, 0.36, 0.90, 0.90, 0.99, 0.72),
    st(1.6, 0.24, 0.36, 0.91, 0.91, 0.99, 0.76),
    st(2.0, 0.24, 0.38, 0.95, 0.97, 1.00, 0.78),
    st(2.5, 0.30, 0.45, 0.97, 0.99, 0.98, 0.76),
    st(3.0, 0.42, 0.68, 0.88, 0.90, 0.90, 0.68),
];
const RX8_CABIN: Cabin = [
    (1.31, 0.90, 0.90, 0.90, 0.88),
    (1.56, 0.90, 1.195, 0.90, 0.70),
    (1.70, 0.90, 1.225, 0.90, 0.70),
    (1.90, 0.93, 1.15, 0.92, 0.70),
    (2.22, 0.96, 1.0, 0.92, 0.80),
];
const GT4_TRACE: Traced8 = [
    st(0.0, 0.14, 0.26, 0.42, 0.45, 0.80, 0.50),
    st(0.5, 0.13, 0.26, 0.71, 0.68, 0.97, 0.66),
    st(1.0, 0.13, 0.26, 0.82, 0.74, 1.00, 0.70),
    st(1.1, 0.13, 0.27, 0.82, 0.80, 1.00, 0.72),
    st(1.5, 0.13, 0.27, 0.78, 0.80, 0.97, 0.74),
    st(1.8, 0.13, 0.28, 0.92, 0.88, 1.00, 0.78),
    st(2.0, 0.15, 0.30, 0.99, 0.93, 1.00, 0.80),
    st(2.5, 0.18, 0.34, 0.97, 0.98, 0.98, 0.78),
    st(3.0, 0.23, 0.48, 0.76, 0.80, 0.88, 0.66),
];
const GT4_CABIN: Cabin = [
    (1.10, 0.80, 0.80, 0.90, 0.88),
    (1.33, 0.80, 1.13, 0.90, 0.70),
    (1.53, 0.80, 1.225, 0.90, 0.70),
    (1.74, 0.84, 1.19, 0.92, 0.70),
    (1.91, 0.88, 1.03, 0.92, 0.80),
];
const AMG_TRACE: Traced8 = [
    st(0.0, 0.23, 0.46, 0.74, 0.77, 0.84, 0.54),
    st(0.5, 0.18, 0.34, 0.84, 0.86, 0.97, 0.70),
    st(1.0, 0.17, 0.32, 0.88, 0.90, 1.00, 0.70),
    st(1.3, 0.17, 0.32, 0.90, 0.91, 1.00, 0.72),
    st(1.5, 0.17, 0.32, 0.88, 0.90, 0.98, 0.74),
    st(1.75, 0.17, 0.32, 0.90, 0.92, 0.99, 0.78),
    st(2.0, 0.18, 0.34, 0.96, 0.96, 1.00, 0.80),
    st(2.5, 0.19, 0.38, 0.84, 0.86, 0.98, 0.76),
    st(3.0, 0.19, 0.46, 0.77, 0.79, 0.88, 0.64),
];
const AMG_CABIN: Cabin = [
    (1.35, 0.90, 0.90, 0.90, 0.88),
    (1.53, 0.90, 1.19, 0.90, 0.70),
    (1.62, 0.90, 1.225, 0.90, 0.70),
    (1.82, 0.92, 1.15, 0.92, 0.70),
    (2.15, 0.92, 0.94, 0.92, 0.80),
];
const LFA_TRACE: Traced8 = [
    st(0.0, 0.13, 0.31, 0.52, 0.59, 0.80, 0.50),
    st(0.3, 0.12, 0.29, 0.70, 0.74, 0.95, 0.66),
    st(0.7, 0.13, 0.28, 0.81, 0.84, 1.00, 0.70),
    st(1.0, 0.14, 0.28, 0.79, 0.86, 1.00, 0.70),
    st(1.2, 0.16, 0.29, 0.87, 0.94, 0.99, 0.72),
    st(1.5, 0.16, 0.29, 0.90, 0.90, 0.97, 0.74),
    st(1.8, 0.16, 0.30, 0.94, 0.94, 1.00, 0.78),
    st(2.0, 0.18, 0.32, 0.97, 1.00, 1.00, 0.80),
    st(3.0, 0.31, 0.45, 0.87, 0.90, 0.90, 0.66),
];
const LFA_CABIN: Cabin = [
    (1.20, 0.90, 0.94, 0.90, 0.88),
    (1.386, 0.90, 1.18, 0.90, 0.70),
    (1.61, 0.90, 1.225, 0.90, 0.70),
    (1.79, 0.94, 1.13, 0.92, 0.70),
    (1.935, 0.97, 1.02, 0.92, 0.80),
];

fn traced_shape(t: Traced) -> (&'static Traced8, &'static Cabin) {
    match t {
        Traced::HotHatch => (&GTI_TRACE, &GTI_CABIN),
        Traced::Rotary => (&RX8_TRACE, &RX8_CABIN),
        Traced::FlatSix => (&GT4_TRACE, &GT4_CABIN),
        Traced::V8Gt => (&AMG_TRACE, &AMG_CABIN),
        Traced::V10 => (&LFA_TRACE, &LFA_CABIN),
    }
}

/// Station along the length (0 nose, 1 tail) for an axle-relative position u.
fn u_to_f(d: &CarDims, u: f32) -> f32 {
    let ovf = overhang_front(d);
    let ovr = d.length - d.wheelbase - ovf;
    let m = if u <= 1.0 {
        u * ovf
    } else if u <= 2.0 {
        ovf + (u - 1.0) * d.wheelbase
    } else {
        ovf + d.wheelbase + (u - 2.0) * ovr
    };
    (m / d.length).clamp(0.0, 1.0)
}

/// The car's side profile and cabin along its length: traced if we have it, else the body style's.
fn profile_for(d: &CarDims) -> (Vec<Station>, Cabin) {
    if let Some(t) = d.traced {
        let (p, c) = traced_shape(t);
        let p = p
            .iter()
            .map(|s| Station {
                f: u_to_f(d, s.f),
                ..*s
            })
            .collect();
        let c = c.map(|k| (u_to_f(d, k.0), k.1, k.2, k.3, k.4));
        return (p, c);
    }
    let (p, c) = shape(d.style);
    (p.to_vec(), *c)
}

/// An open-wheel single-seater built from blocks: nose, tub, sidepods, engine cover, wings, halo and driver.
fn formula_meshes(d: &CarDims) -> (MeshData, MeshData) {
    let front_x = d.cg_to_front + overhang_front(d);
    let ground = -d.cg_height;
    let fa = d.cg_to_front;
    let ra = d.cg_to_front - d.wheelbase;
    let rear_x = front_x - d.length;
    let half = d.width / 2.0;
    let (mut body, mut trim) = (MeshData::default(), MeshData::default());
    let unit = MeshData::unit_box();
    let block = |m: &mut MeshData, from: Vec3, to: Vec3, color: [f32; 3]| {
        let n = m.vertices.len();
        m.append(
            &unit,
            Mat4::from_scale_rotation_translation(to - from, Quat::IDENTITY, (from + to) / 2.0),
        );
        for v in &mut m.vertices[n..] {
            v.color = color;
        }
    };
    let white = [1.0; 3];
    let carbon = [0.08, 0.08, 0.09];
    let g = |z: f32| ground + z;
    let v = Vec3::new;
    // Front wing, low and nearly full width, with endplates.
    block(
        &mut body,
        v(front_x - 0.55, -half * 0.93, g(0.06)),
        v(front_x - 0.05, half * 0.93, g(0.11)),
        white,
    );
    for s in [-1.0f32, 1.0] {
        block(
            &mut trim,
            v(front_x - 0.6, s * half * 0.93 - 0.02, g(0.05)),
            v(front_x - 0.05, s * half * 0.93 + 0.02, g(0.28)),
            carbon,
        );
    }
    // Nose cone tapering up to the tub, as stepped blocks.
    let steps = 5;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let x0 = front_x - 0.1 - t0 * (front_x - 0.1 - (fa - 0.2));
        let x1 = front_x - 0.1 - t1 * (front_x - 0.1 - (fa - 0.2));
        let w = 0.10 + 0.14 * t1;
        let top = 0.22 + 0.33 * t1;
        block(
            &mut body,
            v(x1, -w, g(0.14 + 0.05 * t0)),
            v(x0, w, g(top)),
            white,
        );
    }
    // Survival cell up to the cockpit, then the cockpit sides.
    // From a side photo of a 2022 car: the halo starts about 1.2 m behind the front axle and the
    // driver's helmet sits about 1.85 m behind it, with the airbox right behind the helmet.
    let cockpit_f = fa - 1.2;
    let cockpit_r = fa - 2.05;
    block(
        &mut body,
        v(cockpit_f, -0.3, g(0.08)),
        v(fa - 0.2, 0.3, g(0.62)),
        white,
    );
    for s in [-1.0f32, 1.0] {
        block(
            &mut body,
            v(cockpit_r, s * 0.3 - 0.04, g(0.08)),
            v(cockpit_f, s * 0.3 + 0.04, g(0.66)),
            white,
        );
    }
    // Driver's helmet and the halo.
    block(
        &mut trim,
        v(cockpit_r + 0.25, -0.12, g(0.62)),
        v(cockpit_r + 0.55, 0.12, g(0.86)),
        [0.9, 0.8, 0.15],
    );
    block(
        &mut trim,
        v(cockpit_f - 0.05, -0.03, g(0.66)),
        v(cockpit_f + 0.02, 0.03, g(0.92)),
        carbon,
    );
    block(
        &mut trim,
        v(cockpit_r + 0.1, -0.33, g(0.9)),
        v(cockpit_f, 0.33, g(0.95)),
        carbon,
    );
    // Sidepods between the wheels, and the engine cover with airbox over the driver's head.
    let pod_w = (half - d.tyre_width - 0.06).max(0.45);
    // Sidepods: inlets beside the cockpit about 0.8 m behind the front axle, then stepping down
    // towards the rear axle (the coke-bottle shape).
    block(
        &mut body,
        v(cockpit_r - 0.2, -pod_w, g(0.10)),
        v(fa - 0.8, pod_w, g(0.62)),
        white,
    );
    block(
        &mut body,
        v(ra + 0.45, -pod_w * 0.75, g(0.10)),
        v(cockpit_r - 0.2, pod_w * 0.75, g(0.45)),
        white,
    );
    block(
        &mut body,
        v(ra - 0.1, -0.32, g(0.10)),
        v(cockpit_r, 0.32, g(0.72)),
        white,
    );
    block(
        &mut body,
        v(cockpit_r - 0.45, -0.14, g(0.72)),
        v(cockpit_r + 0.05, 0.14, g(1.0)),
        white,
    );
    // Floor, full length between the axles, and the diffuser.
    block(
        &mut trim,
        v(ra - 0.3, -half * 0.7, g(0.03)),
        v(fa - 0.3, half * 0.7, g(0.08)),
        carbon,
    );
    // Rear wing: main plane and flap high behind the rear axle, with endplates.
    let wing_r = rear_x + 0.05;
    let wing_f = rear_x + 0.5;
    block(
        &mut body,
        v(wing_r, -0.45, g(0.84)),
        v(wing_f, 0.45, g(0.9)),
        white,
    );
    block(
        &mut body,
        v(wing_r, -0.45, g(0.92)),
        v(wing_r + 0.25, 0.45, g(0.97)),
        white,
    );
    for s in [-1.0f32, 1.0] {
        block(
            &mut trim,
            v(wing_r - 0.02, s * 0.46 - 0.02, g(0.4)),
            v(wing_f + 0.02, s * 0.46 + 0.02, g(1.0)),
            carbon,
        );
    }
    block(
        &mut trim,
        v(wing_r + 0.2, -0.04, g(0.3)),
        v(wing_r + 0.32, 0.04, g(0.84)),
        carbon,
    );
    (body, trim)
}

/// Where the front axle sits along the car, as a share of the front overhang plus wheelbase.
fn overhang_front(d: &CarDims) -> f32 {
    (d.length - d.wheelbase) * 0.53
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
    let body = Mat4::from_rotation_translation(pose.rotation, pose.position);
    let ground = -d.cg_height;
    let front = d.cg_to_front + overhang_front(d);
    let rear = front - d.length;
    let mid = (front + rear) / 2.0;
    let w = d.width;
    let boxes = meshes.boxes;
    let wheels = meshes.wheels;
    // A ghost is drawn as a see-through dither pattern: the shader reads a negative light amount as "ghost".
    let lit = |a: f32| if look.ghost { -1.0 - a } else { a };
    let mut items = Vec::new();
    let paint = look.paint;
    items.push(DrawItem {
        mesh: meshes.body,
        model: body,
        color: [paint[0], paint[1], paint[2], lit(1.0)],
    });
    items.push(DrawItem {
        mesh: meshes.trim,
        model: body,
        color: [1.0, 1.0, 1.0, lit(1.0)],
    });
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
    // Lights, grille, bumpers.
    let mut lamps = Vec::new();
    let mut lamp = |c: Vec3, s: Vec3, col: [f32; 3]| lamps.push((c, s, col));
    if formula {
        // Rain light at the back of the floor.
        lamp(
            Vec3::new(rear + 0.25, 0.0, ground + 0.35),
            Vec3::new(0.04, 0.12, 0.06),
            [0.95, 0.15, 0.12],
        );
    }
    for side in [-1.0f32, 1.0] {
        if formula {
            break;
        }
        lamp(
            Vec3::new(front - 0.12, side * w * 0.34, z(0.56)),
            Vec3::new(0.22, 0.3, 0.06),
            [1.0, 0.95, 0.75],
        );
        lamp(
            Vec3::new(rear - 0.01, side * w * 0.33, z(0.68)),
            Vec3::new(0.06, 0.26, 0.07),
            [0.95, 0.15, 0.12],
        );
    }
    // Rear diffuser and twin tailpipes.
    if !formula {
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
    // Wheels.
    for wp in &pose.wheels {
        let rot = Quat::from_rotation_z(wp.steer) * Quat::from_rotation_y(wp.spin);
        let size = Vec3::new(d.tyre_radius * 2.0, d.tyre_width, d.tyre_radius * 2.0);
        let m = body * Mat4::from_scale_rotation_translation(size, rot, wp.centre);
        items.push(DrawItem {
            mesh: wheels,
            model: m,
            color: [1.0, 1.0, 1.0, lit(1.0)],
        });
    }
    if look.ghost {
        return items;
    }
    // Blob shadow on the ground, following the car's heading only.
    let (yaw, _, _) = pose.rotation.to_euler(EulerRot::ZYX);
    let fwd = Vec3::new(yaw.cos(), yaw.sin(), 0.0);
    let centre = pose.position + fwd * (mid - 0.0);
    let shadow = Mat4::from_scale_rotation_translation(
        Vec3::new(d.length * 0.96, w * 1.0, 0.02),
        Quat::from_rotation_z(yaw),
        Vec3::new(centre.x, centre.y, pose.ground_z + 0.03),
    );
    items.push(DrawItem {
        mesh: boxes,
        model: shadow,
        color: [0.07, 0.07, 0.08, 0.0],
    });
    items
}
