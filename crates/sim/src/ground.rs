//! What vehicles drive on. Implement [`Ground`] for tracks, heightfields or meshes.

use glam::DVec3;

/// Surface properties. Grip and rolling resistance multiply the tyre's own values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub grip: f64,
    pub rolling: f64,
}

impl Surface {
    pub const ASPHALT: Surface = Surface {
        grip: 1.0,
        rolling: 1.0,
    };
    pub const WET_ASPHALT: Surface = Surface {
        grip: 0.7,
        rolling: 1.1,
    };
    pub const GRASS: Surface = Surface {
        grip: 0.45,
        rolling: 4.0,
    };
    pub const GRAVEL: Surface = Surface {
        grip: 0.6,
        rolling: 6.0,
    };
}

/// The ground under a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundHit {
    pub height: f64,
    /// Unit normal, pointing up out of the ground.
    pub normal: DVec3,
    pub surface: Surface,
}

/// A drivable surface, sampled by horizontal position.
pub trait Ground: Send + Sync {
    fn sample(&self, x: f64, y: f64) -> GroundHit;
}

/// An infinite flat plane.
#[derive(Clone, Copy, Debug)]
pub struct FlatGround {
    pub height: f64,
    pub surface: Surface,
}

impl Default for FlatGround {
    fn default() -> Self {
        Self {
            height: 0.0,
            surface: Surface::ASPHALT,
        }
    }
}

impl Ground for FlatGround {
    fn sample(&self, _x: f64, _y: f64) -> GroundHit {
        GroundHit {
            height: self.height,
            normal: DVec3::Z,
            surface: self.surface,
        }
    }
}

/// Ground defined by a height function and a surface function. Normals come from finite differences.
pub struct HeightFnGround<H, S> {
    pub height: H,
    pub surface: S,
}

impl<H, S> Ground for HeightFnGround<H, S>
where
    H: Fn(f64, f64) -> f64 + Send + Sync,
    S: Fn(f64, f64) -> Surface + Send + Sync,
{
    fn sample(&self, x: f64, y: f64) -> GroundHit {
        const E: f64 = 0.05;
        let h = (self.height)(x, y);
        let dx = ((self.height)(x + E, y) - (self.height)(x - E, y)) / (2.0 * E);
        let dy = ((self.height)(x, y + E) - (self.height)(x, y - E)) / (2.0 * E);
        GroundHit {
            height: h,
            normal: DVec3::new(-dx, -dy, 1.0).normalize(),
            surface: (self.surface)(x, y),
        }
    }
}
