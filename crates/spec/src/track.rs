//! Track format (`apex-track/0.1`): a closed circuit described by control points, smoothed into a centreline.
//!
//! Tracks are data, like vehicles, so Sandbox players can make their own. The same file drives the physics
//! (where the asphalt, kerbs and grass are) and the renderer (what it looks like).

use serde::{Deserialize, Serialize};

/// Steepest slope a track may have, rise over run. Real circuits top out near 20% (Eau Rouge, the Corkscrew is
/// about 18%); 30% leaves room for silly Sandbox hills without cars sliding back down.
pub const MAX_GRADE: f64 = 0.30;

/// Version tag every track file must carry.
pub const TRACK_FORMAT: &str = "apex-track/0.1";

/// Run-off between the asphalt edge and the barrier when a file doesn't say, m. Estimated: modern circuits leave
/// 10 to 20 m on straights; more on the outside of corners (see [`crate::terrain`]).
pub const DEFAULT_RUNOFF: f64 = 12.0;

/// Two stretches of road this far apart in height may cross: one runs over the other on a bridge, m.
pub const BRIDGE_CLEARANCE: f64 = 5.0;

/// Most control points a track may have. Real circuits use under 200.
pub const MAX_CONTROL_POINTS: usize = 2_000;

/// Longest circuit allowed, m.
pub const MAX_LENGTH_M: f64 = 50_000.0;

/// Defensive ceiling on dense 0.5 m samples in [`Track::centreline`], well above a 50 km circuit (100,000 samples).
const MAX_DENSE_SAMPLES: usize = 200_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "TrackFile", into = "TrackFile")]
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
    /// Run-off from the asphalt edge to the barrier (walls, tyre walls) on straights, m; wider on the outside
    /// of corners. `None` (`null` in the file) leaves the circuit open, with no barriers.
    pub runoff_m: Option<f64>,
    /// Where the layout comes from, for real circuits (data source and licence).
    pub source: String,
    /// Corner points of the circuit in metres, in driving order. The centreline is a smooth curve through them
    /// (Catmull-Rom). The start line is at the first point, driving towards the second.
    /// In the file each point is `[x, y]` or `[x, y, height]`; the heights are kept in `heights_m`.
    pub control_points: Vec<[f64; 2]>,
    /// Height of each control point above the surrounding ground, m (missing points are at 0). The road follows
    /// a smooth curve through them, level across its width. Empty for a flat track.
    pub heights_m: Vec<f64>,
    pub scenery: Scenery,
}

/// The track as it is written in a file: points carry an optional third number, their height. Files without
/// heights (every track before hills) read as flat, and flat tracks are written without them.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct TrackFile {
    format: String,
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    width_m: f64,
    #[serde(default = "default_kerb")]
    kerb_width_m: f64,
    #[serde(default = "default_runoff")]
    runoff_m: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    source: String,
    control_points: Vec<Vec<f64>>,
    #[serde(default)]
    scenery: Scenery,
}

impl From<TrackFile> for Track {
    fn from(f: TrackFile) -> Self {
        let pick = |p: &Vec<f64>, i: usize| p.get(i).copied().unwrap_or(f64::NAN);
        let mut heights_m: Vec<f64> = f
            .control_points
            .iter()
            .map(|p| p.get(2).copied().unwrap_or(0.0))
            .collect();
        if heights_m.iter().all(|&h| h == 0.0) {
            heights_m.clear();
        }
        Track {
            format: f.format,
            id: f.id,
            name: f.name,
            description: f.description,
            width_m: f.width_m,
            kerb_width_m: f.kerb_width_m,
            runoff_m: f.runoff_m,
            source: f.source,
            // A point with fewer than two numbers becomes NaN, which `problems` reports.
            control_points: f
                .control_points
                .iter()
                .map(|p| [pick(p, 0), pick(p, 1)])
                .collect(),
            heights_m,
            scenery: f.scenery,
        }
    }
}

impl From<Track> for TrackFile {
    fn from(t: Track) -> Self {
        let hilly = t.is_hilly();
        TrackFile {
            control_points: (0..t.control_points.len())
                .map(|i| {
                    let [x, y] = t.control_points[i];
                    if hilly {
                        vec![x, y, t.height(i)]
                    } else {
                        vec![x, y]
                    }
                })
                .collect(),
            format: t.format,
            id: t.id,
            name: t.name,
            description: t.description,
            width_m: t.width_m,
            kerb_width_m: t.kerb_width_m,
            runoff_m: t.runoff_m,
            source: t.source,
            scenery: t.scenery,
        }
    }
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

fn default_runoff() -> Option<f64> {
    Some(DEFAULT_RUNOFF)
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
    /// Height of the road, m.
    pub z: f64,
    /// Slope along the road, rise over run (positive climbs).
    pub grade: f64,
    /// Vertical curvature, 1/m: d²z/ds², positive in a dip (compression), negative over a crest.
    pub vertical_curvature: f64,
}

impl Track {
    /// Height of control point `i`, m.
    pub fn height(&self, i: usize) -> f64 {
        self.heights_m.get(i).copied().unwrap_or(0.0)
    }

    /// Whether any point is off the ground level.
    pub fn is_hilly(&self) -> bool {
        self.heights_m.iter().any(|&h| h != 0.0)
    }

    /// The centreline sampled about every `spacing` metres, closed (the last point connects back to the first).
    pub fn centreline(&self, spacing: f64) -> Vec<CentrePoint> {
        let cp = &self.control_points;
        let n = cp.len();
        if !(3..=MAX_CONTROL_POINTS).contains(&n) {
            return Vec::new();
        }
        let mut planned_dense: usize = 0;
        for i in 0..n {
            let p1 = cp[i];
            let p2 = cp[(i + 1) % n];
            if !(p1[0].is_finite() && p1[1].is_finite() && p2[0].is_finite() && p2[1].is_finite()) {
                return Vec::new();
            }
            let d = dist(p1, p2);
            if !d.is_finite() {
                return Vec::new();
            }
            let seg_f = (d / 0.5).ceil().max(1.0);
            if !seg_f.is_finite() || seg_f > MAX_DENSE_SAMPLES as f64 {
                return Vec::new();
            }
            planned_dense = planned_dense.saturating_add(seg_f as usize);
            if planned_dense > MAX_DENSE_SAMPLES {
                return Vec::new();
            }
        }
        let at = |i: isize| cp[i.rem_euclid(n as isize) as usize];
        let zat = |i: isize| self.height(i.rem_euclid(n as isize) as usize);
        // Dense Catmull-Rom sampling, then resample at even spacing.
        let mut dense: Vec<[f64; 2]> = Vec::with_capacity(planned_dense);
        let mut dense_z: Vec<f64> = Vec::with_capacity(planned_dense);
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
                dense_z.push(f(zat(i - 1), zat(i), zat(i + 1), zat(i + 2)));
            }
        }
        let total: f64 = (0..dense.len())
            .map(|i| dist(dense[i], dense[(i + 1) % dense.len()]))
            .sum();
        if !total.is_finite() {
            return Vec::new();
        }
        let count = (total / spacing.max(0.1)).round().max(3.0) as usize;
        let step = total / count as f64;
        let mut pts = Vec::with_capacity(count);
        let mut zs = Vec::with_capacity(count);
        let (mut seg, mut seg_start) = (0usize, 0.0);
        for k in 0..count {
            let s = k as f64 * step;
            while seg_start + dist(dense[seg], dense[(seg + 1) % dense.len()]) < s {
                seg_start += dist(dense[seg], dense[(seg + 1) % dense.len()]);
                seg += 1;
            }
            let (a, b) = (dense[seg], dense[(seg + 1) % dense.len()]);
            let t = (s - seg_start) / dist(a, b).max(1e-9);
            let (za, zb) = (dense_z[seg], dense_z[(seg + 1) % dense.len()]);
            pts.push(([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t], s));
            zs.push(za + (zb - za) * t);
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
                let (zp, zc, zn) = (zs[(i + m - 1) % m], zs[i], zs[(i + 1) % m]);
                CentrePoint {
                    pos: pts[i].0,
                    dir,
                    s: pts[i].1,
                    curvature,
                    z: zc,
                    grade: (zn - zp) / (2.0 * step),
                    vertical_curvature: (zn - 2.0 * zc + zp) / (step * step),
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
        if let Some(r) = self.runoff_m {
            if !(2.0..=60.0).contains(&r) {
                out.push(format!("runoff_m {r} is outside 2 to 60 m"));
            }
        }
        let n = self.control_points.len();
        if n < 4 {
            out.push(format!("{n} control points; a circuit needs at least 4"));
        } else if n > MAX_CONTROL_POINTS {
            out.push(format!(
                "{n} control points; a circuit may have at most {MAX_CONTROL_POINTS}"
            ));
        }
        if n <= MAX_CONTROL_POINTS {
            let mut chord_len = 0.0;
            let mut coords_ok = true;
            for i in 0..n {
                let (a, b) = (self.control_points[i], self.control_points[(i + 1) % n]);
                if !(a[0].is_finite() && a[1].is_finite())
                    || a[0].abs() > 20_000.0
                    || a[1].abs() > 20_000.0
                {
                    coords_ok = false;
                    out.push(format!(
                        "control point {i} is not within 20 km of the origin"
                    ));
                } else {
                    let d = dist(a, b);
                    if d < 2.0 {
                        out.push(format!(
                            "control points {i} and {} are closer than 2 m",
                            (i + 1) % n
                        ));
                    }
                    if d.is_finite() {
                        chord_len += d;
                    }
                }
            }
            if coords_ok && n >= 4 && chord_len > MAX_LENGTH_M {
                out.push("the circuit is longer than 50 km".into());
            }
            for (i, &h) in self.heights_m.iter().enumerate() {
                if !h.is_finite() || h.abs() > 200.0 {
                    out.push(format!(
                        "control point {i} height {h} is outside -200 to 200 m"
                    ));
                }
            }
            if self.heights_m.len() > n {
                out.push(format!(
                    "{} heights for {n} control points",
                    self.heights_m.len()
                ));
            }
        }
        if out.is_empty() {
            let len = self.length();
            if len > MAX_LENGTH_M {
                out.push("the circuit is longer than 50 km".into());
            } else if len < 200.0 {
                out.push(format!(
                    "the circuit is {len:.0} m long; it needs at least 200 m"
                ));
            } else if let Some(at) = self.crossing() {
                out.push(format!(
                    "the track runs into itself about {at:.0} m from the start line"
                ));
            } else if let Some(p) = self
                .centreline(2.0)
                .iter()
                .find(|p| p.grade.abs() > MAX_GRADE)
            {
                out.push(format!(
                    "the road is steeper than {:.0}% about {:.0} m from the start line ({:.0}%)",
                    MAX_GRADE * 100.0,
                    p.s,
                    p.grade.abs() * 100.0
                ));
            }
        }
        out
    }

    /// Where the circuit crosses or touches itself (asphalt plus kerbs), as a distance from the start line, m.
    /// Two stretches count as touching when they are closer than the track's full width but far apart along the
    /// track (more than three times that, which no single corner can do), unless one passes over the other at
    /// least [`BRIDGE_CLEARANCE`] higher. `None` when the circuit is clear.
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
                        let bridge = (pts[j].z - pts[i].z).abs() >= BRIDGE_CLEARANCE;
                        if ds.min(total - ds) > along && !bridge {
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
