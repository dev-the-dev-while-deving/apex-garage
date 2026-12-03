//! A low-poly car built from boxes, posed from the physics each frame.

use glam::{EulerRot, Mat4, Quat, Vec3};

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
}

impl Default for CarLook {
    fn default() -> Self {
        Self {
            paint: [0.85, 0.16, 0.14],
            roof: [0.1, 0.1, 0.12],
        }
    }
}

/// The draw items for a car. `boxes` and `wheels` are the renderer's unit box and wheel meshes.
pub fn car_items(
    d: &CarDims,
    pose: &CarPose,
    look: &CarLook,
    boxes: MeshId,
    wheels: MeshId,
) -> Vec<DrawItem> {
    let body = Mat4::from_rotation_translation(pose.rotation, pose.position);
    let ground = -d.cg_height;
    let front = d.cg_to_front + (d.length - d.wheelbase) * 0.53;
    let rear = front - d.length;
    let mid = (front + rear) / 2.0;
    let w = d.width;
    let mut items = Vec::new();
    let mut part = |centre: Vec3, size: Vec3, rot: Quat, color: [f32; 3]| {
        let m = body * Mat4::from_scale_rotation_translation(size, rot, centre);
        items.push(DrawItem {
            mesh: boxes,
            model: m,
            color: [color[0], color[1], color[2], 1.0],
        });
    };
    let z = |h: f32| ground + h;
    // Colour alpha is how much the sun lights a surface: lamps glow at 0.
    let none = Quat::IDENTITY;
    let paint = look.paint;
    let dark = [paint[0] * 0.55, paint[1] * 0.55, paint[2] * 0.55];
    // Lower body, a lower nose, the rear deck, sills.
    part(
        Vec3::new(mid - 0.05, 0.0, z(0.52)),
        Vec3::new(d.length - 0.5, w * 0.98, 0.44),
        none,
        paint,
    );
    part(
        Vec3::new(front - 0.3, 0.0, z(0.42)),
        Vec3::new(0.6, w * 0.9, 0.32),
        none,
        paint,
    );
    part(
        Vec3::new(rear + 0.25, 0.0, z(0.52)),
        Vec3::new(0.5, w * 0.94, 0.42),
        none,
        paint,
    );
    part(
        Vec3::new(mid, 0.0, z(0.26)),
        Vec3::new(d.length * 0.7, w * 0.78, 0.1),
        none,
        [0.12, 0.12, 0.13],
    );
    // Fenders bulging over the wheels.
    for x in [d.cg_to_front, d.cg_to_front - d.wheelbase] {
        for side in [-1.0f32, 1.0] {
            part(
                Vec3::new(x, side * (w * 0.46), z(0.66)),
                Vec3::new(0.9, w * 0.1, 0.18),
                none,
                paint,
            );
        }
    }
    // Cockpit, soft top and windscreen.
    let cabin_x = mid - 0.35;
    part(
        Vec3::new(cabin_x, 0.0, z(0.74)),
        Vec3::new(1.2, w * 0.78, 0.1),
        none,
        [0.08, 0.08, 0.09],
    );
    part(
        Vec3::new(cabin_x - 0.15, 0.0, z(0.98)),
        Vec3::new(0.85, w * 0.72, 0.46),
        none,
        look.roof,
    );
    let screen = Quat::from_euler(EulerRot::YXZ, -0.95, 0.0, 0.0);
    part(
        Vec3::new(cabin_x + 0.45, 0.0, z(0.94)),
        Vec3::new(0.55, w * 0.76, 0.05),
        screen,
        [0.55, 0.75, 0.9],
    );
    // Lights, grille, bumpers.
    let mut lamps = Vec::new();
    let mut lamp = |c: Vec3, s: Vec3, col: [f32; 3]| lamps.push((c, s, col));
    for side in [-1.0f32, 1.0] {
        lamp(
            Vec3::new(front - 0.05, side * w * 0.33, z(0.55)),
            Vec3::new(0.12, 0.32, 0.1),
            [1.0, 0.95, 0.75],
        );
        lamp(
            Vec3::new(rear + 0.02, side * w * 0.36, z(0.6)),
            Vec3::new(0.06, 0.3, 0.12),
            [0.95, 0.15, 0.12],
        );
    }
    part(
        Vec3::new(front + 0.01, 0.0, z(0.33)),
        Vec3::new(0.05, w * 0.45, 0.14),
        none,
        [0.06, 0.06, 0.07],
    );
    part(
        Vec3::new(rear + 0.02, 0.0, z(0.34)),
        Vec3::new(0.08, w * 0.6, 0.1),
        none,
        dark,
    );
    for (c, s, col) in lamps {
        let m = body * Mat4::from_scale_rotation_translation(s, none, c);
        items.push(DrawItem {
            mesh: boxes,
            model: m,
            color: [col[0], col[1], col[2], 0.0],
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
            color: [1.0; 4],
        });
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
