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

/// Where the front axle sits along the car, as a share of the front overhang plus wheelbase.
fn overhang_front(d: &CarDims) -> f32 {
    (d.length - d.wheelbase) * 0.53
}

/// Painted body and trim meshes in the body frame (x forward, y left, z up, origin at the centre of gravity).
pub fn body_meshes(d: &CarDims) -> (MeshData, MeshData) {
    let hs = d.height / 1.225;
    let half = d.width / 2.0;
    let front_x = d.cg_to_front + overhang_front(d);
    let ground = -d.cg_height;
    let axle_f = overhang_front(d) / d.length;
    let axle_r = (overhang_front(d) + d.wheelbase) / d.length;
    let arch_r = d.tyre_radius * 1.12;

    // Add arch stations, then sort along the car.
    let mut stations: Vec<Station> = PROFILE.to_vec();
    for axle in [axle_f, axle_r] {
        for k in [-1.0f32, -0.7, -0.35, 0.0, 0.35, 0.7, 1.0] {
            let f = axle + k * arch_r / d.length;
            stations.push(interp(&PROFILE, f));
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
    // (station, base height, top height, base half-width share, top half-width share)
    let cabin: [(f32, f32, f32, f32, f32); 5] = [
        (0.42, 0.82, 0.82, 0.90, 0.88),
        (0.52, 0.82, 1.20, 0.90, 0.70),
        (0.585, 0.82, 1.225, 0.90, 0.70),
        (0.65, 0.84, 1.17, 0.92, 0.68),
        (0.72, 0.86, 0.88, 0.92, 0.80),
    ];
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
    // Lights, grille, bumpers.
    let mut lamps = Vec::new();
    let mut lamp = |c: Vec3, s: Vec3, col: [f32; 3]| lamps.push((c, s, col));
    for side in [-1.0f32, 1.0] {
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
