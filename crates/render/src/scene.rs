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
            far: 1400.0,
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

    pub fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye, self.target, Vec3::Z)
    }

    pub fn view_proj(&self, aspect: f32, fov_deg: f32) -> Mat4 {
        let view = self.view();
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

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub camera: Camera,
    pub items: Vec<DrawItem>,
    /// Time of day and weather extras (stars, wet shine, cloud cover); the default is a plain day.
    pub atmosphere: crate::atmosphere::Atmosphere,
    /// The player's headlights, when they are on.
    pub lamp: Option<Lamp>,
    /// Additional headlight cones (dual L/R lamps, nearby rival cars).
    pub extra_lamps: Vec<Lamp>,
    /// World-space brake/tail light bounce emitters: (xyz, intensity 0..1).
    pub brake_glows: Vec<([f32; 3], f32)>,
    /// Streetlights lighting the scene (the nearest few, see [`crate::street`]); empty in the day.
    pub street_lights: Vec<crate::street::StreetLight>,
    /// Liveries the cars' looks point into (at most [`crate::MAX_LIVERIES`]).
    pub liveries: Vec<crate::livery::LiveryGpu>,
    /// Elapsed time in seconds, driving cloud drift and subtle animation.
    pub time_s: f32,
    /// Enable directional shadow map pass.
    pub shadows: bool,
    /// Studio showroom lighting and backdrop mode.
    pub showroom: bool,
    /// Far mountain ranges drawn into the sky along the horizon: x = height, y = snow, z = flat tops (mesas),
    /// w = sharp ridges. All zero draws none. See [`crate::endless::range_for`].
    pub range: [f32; 4],
    /// The orange glow a city casts up into the sky near the horizon, 0 none to 1 downtown.
    pub sky_glow: f32,
    /// Valley mist: a layer of fog lying in the low ground, thickest at its floor. x = floor height (world m),
    /// y = density at the floor (per m), z = how fast it thins going up (m), w unused. Density 0 draws none.
    pub mist: [f32; 4],
    /// Where the wave square round the car sits (world x, y), when there is open water near; None steps no
    /// waves (see [`crate::waves`]).
    pub wave_centre: Option<[f32; 2]>,
    /// What stirs the water this frame: wheels and body ploughing through it.
    pub wakes: Vec<crate::waves::Wake>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            items: Vec::new(),
            atmosphere: crate::atmosphere::Atmosphere::default(),
            lamp: None,
            extra_lamps: Vec::new(),
            brake_glows: Vec::new(),
            street_lights: Vec::new(),
            liveries: Vec::new(),
            time_s: 0.0,
            shadows: true,
            showroom: false,
            range: [0.0; 4],
            sky_glow: 0.0,
            mist: [0.0; 4],
            wave_centre: None,
            wakes: Vec::new(),
        }
    }
}
