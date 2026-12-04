//! Track format (`apex-track/0.1`): a closed circuit described by control points, smoothed into a centreline.
//!
//! Tracks are data, like vehicles, so Sandbox players can make their own. The same file drives the physics
//! (where the asphalt, kerbs and grass are) and the renderer (what it looks like).

use serde::{Deserialize, Serialize};

/// Version tag every track file must carry.
pub const TRACK_FORMAT: &str = "apex-track/0.1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub format: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Asphalt width, m.
    pub width_m: f64,
    /// Kerb width outside each asphalt edge on corners, m.
    #[serde(default = "default_kerb")]
    pub kerb_width_m: f64,
    /// Corner points of the circuit in metres, in driving order. The centreline is a smooth curve through them
    /// (Catmull-Rom). The start line is at the first point, driving towards the second.
    pub control_points: Vec<[f64; 2]>,
    #[serde(default)]
    pub scenery: Scenery,
}

/// Decoration placed procedurally from a seed, so a track file stays small.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scenery {
    #[serde(default)]
    pub trees: u32,
    #[serde(default)]
    pub seed: u64,
}

fn default_kerb() -> f64 {
    0.9
}

/// A point on the smoothed centreline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CentrePoint {
    pub pos: [f64; 2],
    /// Unit direction of travel.
    pub dir: [f64; 2],
    /// Distance from the start line along the centreline, m.
    pub s: f64,
    /// Signed curvature, 1/m (positive turns left).
    pub curvature: f64,
}

impl Track {
    /// The centreline sampled about every `spacing` metres, closed (the last point connects back to the first).
    pub fn centreline(&self, spacing: f64) -> Vec<CentrePoint> {
        let cp = &self.control_points;
        let n = cp.len();
        if n < 3 {
            return Vec::new();
        }
        let at = |i: isize| cp[i.rem_euclid(n as isize) as usize];
        // Dense Catmull-Rom sampling, then resample at even spacing.
        let mut dense: Vec<[f64; 2]> = Vec::new();
        for i in 0..n as isize {
            let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
            let seg = ((p2[0] - p1[0]).hypot(p2[1] - p1[1]) / 0.5).ceil().max(1.0) as usize;
            for k in 0..seg {
                let t = k as f64 / seg as f64;
                let (t2, t3) = (t * t, t * t * t);
                let f = |a: f64, b: f64, c: f64, d: f64| {
                    0.5 * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                        + (3.0 * b - a - 3.0 * c + d) * t3)
                };
                dense.push([f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]);
            }
        }
        let total: f64 = (0..dense.len())
            .map(|i| dist(dense[i], dense[(i + 1) % dense.len()]))
            .sum();
        let count = (total / spacing.max(0.1)).round().max(3.0) as usize;
        let step = total / count as f64;
        let mut pts = Vec::with_capacity(count);
        let (mut seg, mut seg_start) = (0usize, 0.0);
        for k in 0..count {
            let s = k as f64 * step;
            while seg_start + dist(dense[seg], dense[(seg + 1) % dense.len()]) < s {
                seg_start += dist(dense[seg], dense[(seg + 1) % dense.len()]);
                seg += 1;
            }
            let (a, b) = (dense[seg], dense[(seg + 1) % dense.len()]);
            let t = (s - seg_start) / dist(a, b).max(1e-9);
            pts.push(([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t], s));
        }
        let m = pts.len();
        (0..m)
            .map(|i| {
                let prev = pts[(i + m - 1) % m].0;
                let next = pts[(i + 1) % m].0;
                let d = [next[0] - prev[0], next[1] - prev[1]];
                let len = d[0].hypot(d[1]).max(1e-9);
                let dir = [d[0] / len, d[1] / len];
                // Curvature from the turn between the incoming and outgoing segments.
                let (p, c, nx) = (prev, pts[i].0, next);
                let a1 = (c[1] - p[1]).atan2(c[0] - p[0]);
                let a2 = (nx[1] - c[1]).atan2(nx[0] - c[0]);
                let mut da = a2 - a1;
                while da > std::f64::consts::PI {
                    da -= std::f64::consts::TAU;
                }
                while da < -std::f64::consts::PI {
                    da += std::f64::consts::TAU;
                }
                let curvature = da / (0.5 * (dist(p, c) + dist(c, nx))).max(1e-9);
                CentrePoint {
                    pos: pts[i].0,
                    dir,
                    s: pts[i].1,
                    curvature,
                }
            })
            .collect()
    }

    /// Problems that make the track unusable, as readable messages. Empty means the track is fine.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.format != TRACK_FORMAT {
            out.push(format!(
                "format is \"{}\", expected \"{TRACK_FORMAT}\"",
                self.format
            ));
        }
        if !(4.0..=30.0).contains(&self.width_m) {
            out.push(format!("width_m {} is outside 4 to 30 m", self.width_m));
        }
        if !(0.0..=3.0).contains(&self.kerb_width_m) {
            out.push(format!(
                "kerb_width_m {} is outside 0 to 3 m",
                self.kerb_width_m
            ));
        }
        let n = self.control_points.len();
        if n < 4 {
            out.push(format!("{n} control points; a circuit needs at least 4"));
        }
        for i in 0..n {
            let (a, b) = (self.control_points[i], self.control_points[(i + 1) % n]);
            if !(a[0].is_finite() && a[1].is_finite())
                || a[0].abs() > 20_000.0
                || a[1].abs() > 20_000.0
            {
                out.push(format!(
                    "control point {i} is not within 20 km of the origin"
                ));
            } else if dist(a, b) < 2.0 {
                out.push(format!(
                    "control points {i} and {} are closer than 2 m",
                    (i + 1) % n
                ));
            }
        }
        if out.is_empty() {
            let len = self.length();
            if len > 50_000.0 {
                out.push("the circuit is longer than 50 km".into());
            } else if len < 200.0 {
                out.push(format!(
                    "the circuit is {len:.0} m long; it needs at least 200 m"
                ));
            } else if let Some(at) = self.crossing() {
                out.push(format!(
                    "the track runs into itself about {at:.0} m from the start line"
                ));
            }
        }
        out
    }

    /// Where the circuit crosses or touches itself (asphalt plus kerbs), as a distance from the start line, m.
    /// Two stretches count as touching when they are closer than the track's full width but far apart along the
    /// track (more than three times that, which no single corner can do). `None` when the circuit is clear.
    pub fn crossing(&self) -> Option<f64> {
        let pts = self.centreline(2.0);
        let n = pts.len();
        let total = self.length();
        let clear = self.width_m + 2.0 * self.kerb_width_m + 1.0;
        let along = 3.0 * clear;
        let cell = clear;
        let key = |p: [f64; 2]| ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
        let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> =
            std::collections::HashMap::new();
        for (i, p) in pts.iter().enumerate() {
            grid.entry(key(p.pos)).or_default().push(i);
        }
        for i in 0..n {
            let (cx, cy) = key(pts[i].pos);
            for gx in cx - 1..=cx + 1 {
                for gy in cy - 1..=cy + 1 {
                    for &j in grid.get(&(gx, gy)).map_or(&[][..], |v| v.as_slice()) {
                        if j <= i || dist(pts[i].pos, pts[j].pos) >= clear {
                            continue;
                        }
                        let ds = (pts[j].s - pts[i].s).abs();
                        if ds.min(total - ds) > along {
                            return Some(pts[i].s);
                        }
                    }
                }
            }
        }
        None
    }

    /// Length of the centreline, m.
    pub fn length(&self) -> f64 {
        let c = self.centreline(1.0);
        c.last().map_or(0.0, |p| p.s + dist(p.pos, c[0].pos))
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}
