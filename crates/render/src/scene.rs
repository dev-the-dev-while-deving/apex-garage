//! What to draw this frame: a camera and a list of mesh instances.

use glam::{Mat4, Vec3};

/// A mesh uploaded to the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshId(pub u32);

/// One instance of a mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawItem {
    pub mesh: MeshId,
    pub model: Mat4,
    /// Multiplies the mesh's vertex colours. Alpha is how much the sun lights it: 1 for normal surfaces,
    /// 0 for things that glow (lamps) or are already dark (shadows).
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub near: f32,
    pub far: f32,
    /// The look's field of view is multiplied by this (camera effects widen it with speed).
    pub fov_scale: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            eye: Vec3::new(-10.0, 0.0, 4.0),
            target: Vec3::ZERO,
            near: 0.3,
            far: 800.0,
            fov_scale: 1.0,
        }
    }
}

impl Camera {
    /// A chase camera behind and above a car at `pos` heading along `forward`.
    pub fn chase(pos: Vec3, forward: Vec3, distance: f32, height: f32) -> Self {
        let f = Vec3::new(forward.x, forward.y, 0.0).normalize_or(Vec3::X);
        Self {
            eye: pos - f * distance + Vec3::Z * height,
            target: pos + f * 3.0 + Vec3::Z * 0.6,
            ..Default::default()
        }
    }

    pub fn view_proj(&self, aspect: f32, fov_deg: f32) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye, self.target, Vec3::Z);
        // Reversed depth: near and far swapped, so the near plane is depth 1 and the far plane depth 0 (the
        // renderer clears to 0 and keeps the greater depth).
        let proj = Mat4::perspective_rh(
            (fov_deg * self.fov_scale).clamp(10.0, 130.0).to_radians(),
            aspect.max(1e-3),
            self.far,
            self.near,
        );
        proj * view
    }
}

/// A pair of headlights: where they are and where they point (a unit vector), lighting the scene ahead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub position: Vec3,
    pub direction: Vec3,
    /// Brightness, 0 to 1 (full beam).
    pub strength: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub camera: Camera,
    pub items: Vec<DrawItem>,
    /// Time of day and weather extras (stars, wet shine); the default is a plain day.
    pub atmosphere: crate::atmosphere::Atmosphere,
    /// The player's headlights, when they are on.
    pub lamp: Option<Lamp>,
    /// Liveries the cars' looks point into (at most [`crate::MAX_LIVERIES`]).
    pub liveries: Vec<crate::livery::LiveryGpu>,
}
