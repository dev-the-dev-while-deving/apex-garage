//! The ground a track file lays out: where the asphalt, kerbs and grass are, and how high the land is.
//!
//! The physics (`apex-sim`'s `TrackGround`) and the renderer both read this, so the car drives on exactly the
//! hills that are drawn. The road follows the centreline's height and is level across its width. Beyond the
//! kerbs the land eases back to the surrounding ground level (0 m) over [`SPREAD`] metres, so a raised track sits
//! on a hill and a lowered one runs through a cutting. Where two stretches of track are near each other the land
//! between them blends their heights.

use std::collections::HashMap;

use crate::Track;

/// Corners tighter than this radius (m) get kerbs.
pub const KERB_RADIUS: f64 = 160.0;
/// How far beyond the kerbs a hill's slope reaches, m.
pub const SPREAD: f64 = 60.0;

/// What is under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patch {
    Asphalt,
    Kerb,
    Grass,
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: [f64; 2],
    b: [f64; 2],
    za: f64,
    zb: f64,
    /// Distance from the start line at `a`, m.
    s: f64,
    kerb: bool,
}

/// A track's ground, with spatial grids for fast lookups.
pub struct Terrain {
    segs: Vec<Seg>,
    half_width: f64,
    /// Half width plus kerbs: the level road.
    edge: f64,
    length: f64,
    /// Stretches closer than this along the track count as the same stretch when blending land heights, m.
    window: f64,
    hilly: bool,
    cell: f64,
    /// Segments within reach of the road, per cell.
    near: HashMap<(i64, i64), Vec<u32>>,
    /// Segments whose hill slope reaches the cell (only for hilly tracks).
    wide: HashMap<(i64, i64), Vec<u32>>,
}

/// Background weight: how firmly the land returns to 0 m away from the track (1 / (30 m)²).
const W_GROUND: f64 = 1.0 / 900.0;

impl Terrain {
    pub fn new(track: &Track) -> Self {
        let pts = track.centreline(2.0);
        let n = pts.len();
        let segs: Vec<Seg> = (0..n)
            .map(|i| {
                let (p, q) = (pts[i], pts[(i + 1) % n]);
                Seg {
                    a: p.pos,
                    b: q.pos,
                    za: p.z,
                    zb: q.z,
                    s: p.s,
                    kerb: p.curvature.abs().max(q.curvature.abs()) > 1.0 / KERB_RADIUS,
                }
            })
            .collect();
        let half_width = track.width_m / 2.0;
        let edge = half_width + track.kerb_width_m;
        let hilly = track.is_hilly();
        let cell = 16.0;
        let near = grid(&segs, cell, edge + 1.0);
        let wide = if hilly {
            grid(&segs, cell, edge + SPREAD)
        } else {
            HashMap::new()
        };
        let length = pts.last().map_or(0.0, |p| p.s + dist(p.pos, pts[0].pos));
        Self {
            segs,
            half_width,
            edge,
            length,
            window: 3.0 * (track.width_m + 2.0 * track.kerb_width_m + 1.0),
            hilly,
            cell,
            near,
            wide,
        }
    }

    fn key(&self, x: f64, y: f64) -> (i64, i64) {
        (
            (x / self.cell).floor() as i64,
            (y / self.cell).floor() as i64,
        )
    }

    /// Distance from the centreline, the height of the road there, and whether that stretch has kerbs.
    /// `None` when the point is beyond the kerbs (plus a metre).
    fn on_road(&self, x: f64, y: f64) -> Option<(f64, f64, bool)> {
        let mut best: Option<(f64, f64, bool)> = None;
        for &i in self.near.get(&self.key(x, y))? {
            let (d, _, z) = self.project(i, x, y);
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, z, self.segs[i as usize].kerb));
            }
        }
        best
    }

    /// Distance to segment `i`, distance along the track at the closest point, and the road height there.
    fn project(&self, i: u32, x: f64, y: f64) -> (f64, f64, f64) {
        let s = self.segs[i as usize];
        let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
        let len2 = (dx * dx + dy * dy).max(1e-12);
        let t = (((x - s.a[0]) * dx + (y - s.a[1]) * dy) / len2).clamp(0.0, 1.0);
        let d = (x - s.a[0] - t * dx).hypot(y - s.a[1] - t * dy);
        (d, s.s + t * len2.sqrt(), s.za + (s.zb - s.za) * t)
    }

    /// What is under `(x, y)`.
    pub fn patch(&self, x: f64, y: f64) -> Patch {
        match self.on_road(x, y) {
            Some((d, _, _)) if d <= self.half_width => Patch::Asphalt,
            Some((d, _, true)) if d <= self.edge => Patch::Kerb,
            _ => Patch::Grass,
        }
    }

    /// Distance from the nearest centreline, m, when within a metre of the kerbs.
    pub fn offset(&self, x: f64, y: f64) -> Option<f64> {
        self.on_road(x, y).map(|(d, _, _)| d)
    }

    /// Height of the ground at `(x, y)`, m.
    pub fn height(&self, x: f64, y: f64) -> f64 {
        if !self.hilly {
            return 0.0;
        }
        if let Some((d, z, _)) = self.on_road(x, y) {
            if d <= self.edge {
                return z;
            }
        }
        let Some(list) = self.wide.get(&self.key(x, y)) else {
            return 0.0;
        };
        // The closest point of each separate stretch of track nearby.
        let mut cands: Vec<(f64, f64, f64)> = list.iter().map(|&i| self.project(i, x, y)).collect();
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut reps: Vec<(f64, f64, f64)> = Vec::new();
        for c in cands {
            let separate = reps.iter().all(|r| {
                let ds = (c.1 - r.1).abs();
                ds.min(self.length - ds) > self.window
            });
            if separate {
                reps.push(c);
            }
        }
        // Each stretch pulls the land towards its height, strongly near its kerbs and not at all `SPREAD` beyond.
        let (mut num, mut den) = (0.0, W_GROUND);
        for (d, _, z) in reps {
            let beyond = (d - self.edge).max(1e-6);
            let fade = (1.0 - beyond / SPREAD).max(0.0);
            let w = fade * fade / (beyond * beyond);
            num += w * z;
            den += w;
        }
        num / den
    }

    /// Height and upward unit normal `[nx, ny, nz]` at `(x, y)`, the normal from central differences.
    pub fn height_normal(&self, x: f64, y: f64) -> (f64, [f64; 3]) {
        let h = self.height(x, y);
        if !self.hilly {
            return (h, [0.0, 0.0, 1.0]);
        }
        const E: f64 = 0.05;
        let dx = (self.height(x + E, y) - self.height(x - E, y)) / (2.0 * E);
        let dy = (self.height(x, y + E) - self.height(x, y - E)) / (2.0 * E);
        let len = (dx * dx + dy * dy + 1.0).sqrt();
        (h, [-dx / len, -dy / len, 1.0 / len])
    }

    pub fn is_hilly(&self) -> bool {
        self.hilly
    }
}

fn grid(segs: &[Seg], cell: f64, reach: f64) -> HashMap<(i64, i64), Vec<u32>> {
    let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        let (x0, x1) = (s.a[0].min(s.b[0]) - reach, s.a[0].max(s.b[0]) + reach);
        let (y0, y1) = (s.a[1].min(s.b[1]) - reach, s.a[1].max(s.b[1]) + reach);
        for cx in (x0 / cell).floor() as i64..=(x1 / cell).floor() as i64 {
            for cy in (y0 / cell).floor() as i64..=(y1 / cell).floor() as i64 {
                grid.entry((cx, cy)).or_default().push(i as u32);
            }
        }
    }
    grid
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}
