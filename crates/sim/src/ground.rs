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

impl Surface {
    pub const KERB: Surface = Surface {
        grip: 0.95,
        rolling: 1.5,
    };
}

/// Flat ground laid out from a track file: asphalt on the track, kerbs on the outside of corners, grass elsewhere.
pub struct TrackGround {
    segments: Vec<TrackSegment>,
    half_width: f64,
    kerb_width: f64,
    cell: f64,
    grid: std::collections::HashMap<(i64, i64), Vec<u32>>,
}

#[derive(Clone, Copy, Debug)]
struct TrackSegment {
    a: [f64; 2],
    b: [f64; 2],
    kerb: bool,
}

/// Corners tighter than this radius (m) get kerbs.
pub const KERB_RADIUS: f64 = 160.0;

impl TrackGround {
    pub fn new(track: &apex_spec::Track) -> Self {
        let pts = track.centreline(2.0);
        let n = pts.len();
        let segments: Vec<TrackSegment> = (0..n)
            .map(|i| {
                let (p, q) = (pts[i], pts[(i + 1) % n]);
                TrackSegment {
                    a: p.pos,
                    b: q.pos,
                    kerb: p.curvature.abs().max(q.curvature.abs()) > 1.0 / KERB_RADIUS,
                }
            })
            .collect();
        let half_width = track.width_m / 2.0;
        let kerb_width = track.kerb_width_m;
        let cell = 16.0;
        let reach = half_width + kerb_width + 1.0;
        let mut grid: std::collections::HashMap<(i64, i64), Vec<u32>> =
            std::collections::HashMap::new();
        for (i, s) in segments.iter().enumerate() {
            let (x0, x1) = (s.a[0].min(s.b[0]) - reach, s.a[0].max(s.b[0]) + reach);
            let (y0, y1) = (s.a[1].min(s.b[1]) - reach, s.a[1].max(s.b[1]) + reach);
            for cx in (x0 / cell).floor() as i64..=(x1 / cell).floor() as i64 {
                for cy in (y0 / cell).floor() as i64..=(y1 / cell).floor() as i64 {
                    grid.entry((cx, cy)).or_default().push(i as u32);
                }
            }
        }
        Self {
            segments,
            half_width,
            kerb_width,
            cell,
            grid,
        }
    }

    /// Distance from the centreline and whether the nearest stretch has kerbs. `None` far from the track.
    pub fn nearest(&self, x: f64, y: f64) -> Option<(f64, bool)> {
        let key = (
            (x / self.cell).floor() as i64,
            (y / self.cell).floor() as i64,
        );
        let mut best: Option<(f64, bool)> = None;
        for &i in self.grid.get(&key)? {
            let s = self.segments[i as usize];
            let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
            let t = (((x - s.a[0]) * dx + (y - s.a[1]) * dy) / (dx * dx + dy * dy).max(1e-12))
                .clamp(0.0, 1.0);
            let d = (x - s.a[0] - t * dx).hypot(y - s.a[1] - t * dy);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, s.kerb));
            }
        }
        best
    }
}

impl Ground for TrackGround {
    fn sample(&self, x: f64, y: f64) -> GroundHit {
        let surface = match self.nearest(x, y) {
            Some((d, _)) if d <= self.half_width => Surface::ASPHALT,
            Some((d, true)) if d <= self.half_width + self.kerb_width => Surface::KERB,
            _ => Surface::GRASS,
        };
        GroundHit {
            height: 0.0,
            normal: DVec3::Z,
            surface,
        }
    }
}
