//! The ground a track file lays out: where the asphalt, kerbs and grass are, and how high the land is.
//!
//! The physics (`apex-sim`'s `TrackGround`) and the renderer both read this, so the car drives on exactly the
//! hills that are drawn. The road follows the centreline's height and is level across its width. Beyond the
//! kerbs the land eases back to the surrounding ground level (0 m) over [`SPREAD`] metres, so a raised track sits
//! on a hill and a lowered one runs through a cutting. Where two stretches of track are near each other the land
//! between them blends their heights.
//!
//! Barriers: unless the track is open (`runoff_m: null`), a wall runs along each side [`Track::runoff_m`] beyond
//! the asphalt edge, further out (over a gravel trap) on the outside of corners. Where two stretches of track
//! come close the wall sits halfway between them, so no one can cut across, and where one stretch crosses over
//! another on a bridge both run between close walls (parapets above, abutments below).
//!
//! Lookups that take a height (`*_at`) pick, where roads cross, the road surface just below that height: the
//! physics passes each wheel's height, so a car on the bridge drives on the bridge and a car below drives under.

use std::collections::HashMap;

use crate::{Track, BRIDGE_CLEARANCE};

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
    /// Gravel trap in the run-off on the outside of corners.
    Gravel,
}

/// A point along the barriers: where each side's wall is at one centreline segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verge {
    /// Centreline point and the road height there, m.
    pub pos: [f64; 2],
    pub z: f64,
    /// Unit vector to the left of the direction of travel.
    pub left: [f64; 2],
    /// Distance from the centreline to the wall face on the left and right, m.
    pub wall: [f64; 2],
    /// Whether the run-off on the left and right is a gravel trap.
    pub gravel: [bool; 2],
    /// Whether the stretch crosses over or under another one here.
    pub bridge: bool,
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
    /// Distance from the centreline to the wall, left and right, m (infinite on an open track).
    wall: [f64; 2],
    gravel: [bool; 2],
    bridge: bool,
}

/// Leaf capacity for the 2D segment BVH.
const BVH_LEAF_SIZE: usize = 8;

/// A node in the flat pre-order 2D bounding-volume hierarchy over centreline segments.
///
/// Leaves have `count > 0` and reference `order[first..first + count]`.
/// Internal nodes have `count == 0`, with left child at `idx + 1` and right child at `first`.
#[derive(Clone, Copy, Debug)]
struct BvhNode {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    first: u32,
    count: u32,
}

#[derive(Default)]
struct SegBvh {
    nodes: Vec<BvhNode>,
    order: Vec<u32>,
}

impl SegBvh {
    fn build(segs: &[Seg]) -> Self {
        if segs.is_empty() {
            return Self::default();
        }
        let mut order: Vec<u32> = (0..segs.len() as u32).collect();
        let mut nodes = Vec::with_capacity((segs.len() / BVH_LEAF_SIZE).max(1) * 2);
        build_bvh_node(segs, &mut order, &mut nodes, 0, segs.len());
        Self { nodes, order }
    }
}

fn build_bvh_node(
    segs: &[Seg],
    order: &mut [u32],
    nodes: &mut Vec<BvhNode>,
    start: usize,
    end: usize,
) -> usize {
    let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
    let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &i in &order[start..end] {
        let s = segs[i as usize];
        min_x = min_x.min(s.a[0]).min(s.b[0]);
        min_y = min_y.min(s.a[1]).min(s.b[1]);
        max_x = max_x.max(s.a[0]).max(s.b[0]);
        max_y = max_y.max(s.a[1]).max(s.b[1]);
    }
    let count = end - start;
    if count <= BVH_LEAF_SIZE {
        let idx = nodes.len();
        nodes.push(BvhNode {
            min_x,
            min_y,
            max_x,
            max_y,
            first: start as u32,
            count: count as u32,
        });
        return idx;
    }
    let axis = usize::from((max_y - min_y) > (max_x - min_x));
    let mid = count / 2;
    order[start..end].select_nth_unstable_by(mid, |&a, &b| {
        let sa = segs[a as usize];
        let sb = segs[b as usize];
        (sa.a[axis] + sa.b[axis]).total_cmp(&(sb.a[axis] + sb.b[axis]))
    });
    let idx = nodes.len();
    nodes.push(BvhNode {
        min_x,
        min_y,
        max_x,
        max_y,
        first: 0,
        count: 0,
    });
    build_bvh_node(segs, order, nodes, start, start + mid);
    let right = build_bvh_node(segs, order, nodes, start + mid, end);
    nodes[idx].first = right as u32;
    idx
}

#[inline]
fn bbox_dist2(n: &BvhNode, x: f64, y: f64) -> f64 {
    let dx = (n.min_x - x).max(0.0).max(x - n.max_x);
    let dy = (n.min_y - y).max(0.0).max(y - n.max_y);
    dx * dx + dy * dy
}

/// A track's ground, with spatial indices for fast lookups.
pub struct Terrain {
    segs: Vec<Seg>,
    half_width: f64,
    /// Half width plus kerbs: the level road.
    edge: f64,
    length: f64,
    /// Stretches closer than this along the track count as the same stretch when blending land heights, m.
    window: f64,
    hilly: bool,
    max_grade: f64,
    cell: f64,
    /// Segments within reach of the road, per cell.
    near: HashMap<(i64, i64), Vec<u32>>,
    /// Segments whose hill slope reaches the cell (only for hilly tracks).
    wide: HashMap<(i64, i64), Vec<u32>>,
    /// Compact 2D BVH over all segments for barrier and gravel lookups (only populated when walled).
    reach: SegBvh,
    /// Maximum query distance for barrier and gravel lookups, m.
    reach_radius: f64,
    walled: bool,
}

/// Share of the straight-line run-off added on the outside of corners, over a gravel trap.
const CORNER_RUNOFF: f64 = 0.6;
/// How far before and after a corner its wider run-off reaches, in 2 m segments.
const CORNER_SPREAD: usize = 15;
/// Fastest a wall may step in or out from one 2 m segment to the next, m.
const TAPER: f64 = 0.6;
/// How far before and after a crossing the bridge walls reach, in 2 m segments.
const BRIDGE_SPREAD: usize = 12;
/// Deepest a barrier acts, m: a car moves at most a few centimetres a step, so anything further through was put
/// there.
pub const WALL_DEPTH: f64 = 3.0;
/// A wheel or body this far above a road surface (m) is taken to be on it; roads higher up are overhead.
const ABOVE: f64 = 1.0;
/// ...and this far below it (m) is taken to be on a road further down.
const BELOW: f64 = 4.0;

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
                    wall: [f64::INFINITY; 2],
                    gravel: [false; 2],
                    bridge: false,
                }
            })
            .collect();
        let half_width = track.width_m / 2.0;
        let edge = half_width + track.kerb_width_m;
        let hilly = track.is_hilly();
        let max_grade = if hilly {
            let mut g = 0.0f64;
            for s in &segs {
                let len = (s.b[0] - s.a[0]).hypot(s.b[1] - s.a[1]);
                if len > 1e-6 {
                    g = g.max((s.zb - s.za).abs() / len);
                }
            }
            g
        } else {
            0.0
        };
        let cell = 16.0;
        let near = grid(&segs, cell, edge + 1.0);
        let wide = if hilly {
            grid(&segs, cell, edge + SPREAD)
        } else {
            HashMap::new()
        };
        let length = pts.last().map_or(0.0, |p| p.s + dist(p.pos, pts[0].pos));
        let mut t = Self {
            segs,
            half_width,
            edge,
            length,
            window: 3.0 * (track.width_m + 2.0 * track.kerb_width_m + 1.0),
            hilly,
            max_grade,
            cell,
            near,
            wide,
            reach: SegBvh::default(),
            reach_radius: 0.0,
            walled: false,
        };
        t.find_crossings();
        if let Some(runoff) = track.runoff_m {
            t.build_walls(&pts, runoff);
        }
        t
    }

    /// Mark the stretches that pass over or under another (and a little either side), where lookups go by height.
    fn find_crossings(&mut self) {
        let n = self.segs.len();
        let span = 2.0 * self.edge + 4.0;
        if n < 3 || !self.hilly {
            return;
        }
        let near = grid(&self.segs, self.cell, span);
        let crossing: Vec<bool> = (0..n)
            .map(|i| {
                let s = self.segs[i];
                let m = mid(&s);
                let z = 0.5 * (s.za + s.zb);
                near.get(&self.key(m[0], m[1])).is_some_and(|list| {
                    list.iter().any(|&j| {
                        let (d, _, zj) = self.project(j, m[0], m[1]);
                        d < span && (zj - z).abs() >= BRIDGE_CLEARANCE - 1.0
                    })
                })
            })
            .collect();
        for i in (0..n).filter(|&i| crossing[i]) {
            for k in 0..=2 * BRIDGE_SPREAD {
                self.segs[(i + n + k - BRIDGE_SPREAD) % n].bridge = true;
            }
        }
    }

    /// Place the barriers: [`Track::runoff_m`] out on straights, more over gravel on the outside of corners,
    /// halfway to any other stretch that comes closer, and close in where the track crosses itself.
    fn build_walls(&mut self, pts: &[crate::CentrePoint], runoff: f64) {
        let n = self.segs.len();
        if n < 3 {
            return;
        }
        let base = self.half_width + runoff;
        let wide = base + CORNER_RUNOFF * runoff;
        // Outside of corners: the right side when turning left. Spread each corner's gravel trap before and after.
        let mut outside = [vec![false; n], vec![false; n]];
        for i in 0..n {
            if self.segs[i].kerb {
                let side = if pts[i].curvature > 0.0 { 1 } else { 0 };
                for k in 0..=2 * CORNER_SPREAD {
                    outside[side][(i + n + k - CORNER_SPREAD) % n] = true;
                }
            }
        }
        // Ease the wall between the straight and corner distances over a few segments.
        for side in 0..2 {
            let raw: Vec<f64> = (0..n)
                .map(|i| if outside[side][i] { wide } else { base })
                .collect();
            for i in 0..n {
                let w: f64 = (0..=10).map(|k| raw[(i + n + k - 5) % n]).sum::<f64>() / 11.0;
                self.segs[i].wall[side] = w;
                self.segs[i].gravel[side] = outside[side][i];
            }
        }
        self.walled = true;
        self.reach_radius = wide + WALL_DEPTH + 1.0;
        self.reach = SegBvh::build(&self.segs);
        // Where the track crosses itself, both stretches run between close walls.
        for seg in self.segs.iter_mut().filter(|s| s.bridge) {
            seg.wall = [self.edge + 0.3; 2];
            seg.gravel = [false; 2];
        }
        // Other stretches close by (at about the same height): the wall stops halfway to them.
        for i in 0..n {
            let s = self.segs[i];
            let (m, z) = (mid(&s), 0.5 * (s.za + s.zb));
            let left = left_of(&s);
            for side in 0..2 {
                let sign = if side == 0 { 1.0 } else { -1.0 };
                let mut t = self.edge + 0.5;
                while t < s.wall[side] {
                    let q = [m[0] + left[0] * sign * t, m[1] + left[1] * sign * t];
                    if let Some(j) = self.nearest_in_bvh(q[0], q[1], Some(z + 0.5), t + 1e-6) {
                        if self.separate(i as u32, j) {
                            self.segs[i].wall[side] = (t - 1.0).max(self.edge + 0.3);
                            break;
                        }
                    }
                    t += 1.0;
                }
            }
        }
        // Taper every narrowing, so the wall never steps in faster than [`TAPER`] per segment: a car alongside
        // meets a slanted wall rather than an edge it could slip past.
        for side in 0..2 {
            for _ in 0..2 {
                for i in 0..2 * n {
                    let (a, b) = (i % n, (i + 1) % n);
                    let w = self.segs[a].wall[side] + TAPER;
                    if self.segs[b].wall[side] > w {
                        self.segs[b].wall[side] = w;
                    }
                }
                for i in (0..2 * n).rev() {
                    let (a, b) = ((i + 1) % n, i % n);
                    let w = self.segs[a].wall[side] + TAPER;
                    if self.segs[b].wall[side] > w {
                        self.segs[b].wall[side] = w;
                    }
                }
            }
        }
    }

    /// Whether segments `i` and `j` are on different stretches of the track (far apart along it).
    fn separate(&self, i: u32, j: u32) -> bool {
        let ds = (self.segs[i as usize].s - self.segs[j as usize].s).abs();
        ds.min(self.length - ds) > self.window
    }

    /// The nearest segment to `(x, y)` among a grid's candidates. With a height `z`, where the track crosses
    /// itself only the road a thing at that height is on counts (not the one overhead or far below).
    fn nearest_in(
        &self,
        grid: &HashMap<(i64, i64), Vec<u32>>,
        x: f64,
        y: f64,
        z: Option<f64>,
    ) -> Option<u32> {
        let list = grid.get(&self.key(x, y))?;
        let mut best: Option<(f64, u32)> = None;
        let mut any: Option<(f64, u32)> = None;
        for &i in list {
            let (d, _, rz) = self.project(i, x, y);
            if any.is_none_or(|(bd, _)| d < bd) {
                any = Some((d, i));
            }
            let fits = !self.segs[i as usize].bridge
                || z.is_none_or(|z| rz <= z + ABOVE && rz >= z - BELOW);
            if fits && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, i));
            }
        }
        best.or(any).map(|(_, i)| i)
    }

    /// The nearest segment to `(x, y)` within `max_dist`, using the compact 2D BVH. Preserves height-aware
    /// bridge filtering (`ABOVE`/`BELOW`) and `best.or(any)` fallback semantics.
    fn nearest_in_bvh(&self, x: f64, y: f64, z: Option<f64>, max_dist: f64) -> Option<u32> {
        if self.reach.nodes.is_empty() || !(x.is_finite() && y.is_finite()) {
            return None;
        }
        let max_d2 = max_dist * max_dist;
        let root_d2 = bbox_dist2(&self.reach.nodes[0], x, y);
        if root_d2 > max_d2 {
            return None;
        }
        let mut stack = [(0u32, 0.0f64); 64];
        let mut sp = 1usize;
        stack[0] = (0, root_d2);
        let mut best: Option<(f64, u32)> = None;
        let mut any: Option<(f64, u32)> = None;
        while sp > 0 {
            sp -= 1;
            let (idx, d2) = stack[sp];
            let limit = best.map_or(max_dist, |(bd, _)| bd);
            if d2 > limit * limit {
                continue;
            }
            let node = self.reach.nodes[idx as usize];
            if node.count > 0 {
                let start = node.first as usize;
                let end = start + node.count as usize;
                for &i in &self.reach.order[start..end] {
                    let (d, _, rz) = self.project(i, x, y);
                    if d > max_dist {
                        continue;
                    }
                    if any.is_none_or(|(bd, _)| d < bd) {
                        any = Some((d, i));
                    }
                    let fits = !self.segs[i as usize].bridge
                        || z.is_none_or(|z| rz <= z + ABOVE && rz >= z - BELOW);
                    if fits && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, i));
                    }
                }
            } else {
                let left = idx + 1;
                let right = node.first;
                let dl = bbox_dist2(&self.reach.nodes[left as usize], x, y);
                let dr = bbox_dist2(&self.reach.nodes[right as usize], x, y);
                let limit2 = limit * limit;
                // Push farther child first so the closer child is visited first.
                if dl <= dr {
                    if dr <= limit2 {
                        stack[sp] = (right, dr);
                        sp += 1;
                    }
                    if dl <= limit2 {
                        stack[sp] = (left, dl);
                        sp += 1;
                    }
                } else {
                    if dl <= limit2 {
                        stack[sp] = (left, dl);
                        sp += 1;
                    }
                    if dr <= limit2 {
                        stack[sp] = (right, dr);
                        sp += 1;
                    }
                }
            }
        }
        best.or(any).map(|(_, i)| i)
    }

    /// Whether the track has barriers.
    pub fn has_walls(&self) -> bool {
        self.walled
    }

    /// How far a point at height `z` is through a barrier, m, and the unit direction back in, `[x, y]`.
    /// `None` when it is inside, on an open track, or far beyond the barriers (more than [`WALL_DEPTH`]: a car
    /// put there on purpose, such as a retired one parked out of the way).
    pub fn wall(&self, x: f64, y: f64, z: f64) -> Option<(f64, [f64; 2])> {
        let (over, back) = self.wall_margin(x, y, z)?;
        (over > 0.0 && over < WALL_DEPTH).then_some((over, back))
    }

    /// Signed distance of a point past the nearest barrier, m (negative inside), and the unit direction back
    /// towards the road. `None` far from the track or on an open track.
    pub fn wall_margin(&self, x: f64, y: f64, z: f64) -> Option<(f64, [f64; 2])> {
        if !self.walled {
            return None;
        }
        let i = self.nearest_in_bvh(x, y, Some(z), self.reach_radius)?;
        let s = self.segs[i as usize];
        let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
        let len2 = (dx * dx + dy * dy).max(1e-12);
        let t = (((x - s.a[0]) * dx + (y - s.a[1]) * dy) / len2).clamp(0.0, 1.0);
        let (px, py) = (s.a[0] + t * dx, s.a[1] + t * dy);
        let (ox, oy) = (x - px, y - py);
        let d = ox.hypot(oy);
        let side = if ox * -dy + oy * dx >= 0.0 { 0 } else { 1 };
        let back = if d > 1e-9 {
            [-ox / d, -oy / d]
        } else {
            [0.0, 0.0]
        };
        Some((d - s.wall[side], back))
    }

    /// The barriers along every centreline segment, in driving order (empty on an open track).
    pub fn verges(&self) -> Vec<Verge> {
        if !self.walled {
            return Vec::new();
        }
        self.segs
            .iter()
            .map(|s| Verge {
                pos: s.a,
                z: s.za,
                left: left_of(s),
                wall: s.wall,
                gravel: s.gravel,
                bridge: s.bridge,
            })
            .collect()
    }

    fn key(&self, x: f64, y: f64) -> (i64, i64) {
        (
            (x / self.cell).floor() as i64,
            (y / self.cell).floor() as i64,
        )
    }

    /// Distance from the centreline, the height of the road there, and the segment. `None` when the point is
    /// beyond the kerbs (plus a metre). With a height, the road at that height (see [`Terrain::nearest_in`]);
    /// without, where roads cross, the lowest one (the land under a bridge follows the road beneath).
    fn on_road(&self, x: f64, y: f64, z: Option<f64>) -> Option<(f64, f64, u32)> {
        let i = self.nearest_in(&self.near, x, y, z)?;
        let (d, _, rz) = self.project(i, x, y);
        let mut best = (d, rz, i);
        if z.is_none() {
            for &j in self.near.get(&self.key(x, y))? {
                let (dj, _, zj) = self.project(j, x, y);
                if dj <= self.edge && zj < best.1 - BRIDGE_CLEARANCE + 1.0 {
                    best = (dj, zj, j);
                }
            }
        }
        Some(best)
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
        self.patch_on(x, y, None)
    }

    /// What is under `(x, y)` for a wheel at height `z` (see [`Terrain::height_at`]).
    pub fn patch_at(&self, x: f64, y: f64, z: f64) -> Patch {
        self.patch_on(x, y, Some(z))
    }

    fn patch_on(&self, x: f64, y: f64, z: Option<f64>) -> Patch {
        let road = self.on_road(x, y, z);
        self.patch_from_road(x, y, z, road)
    }

    fn patch_from_road(
        &self,
        x: f64,
        y: f64,
        z: Option<f64>,
        road: Option<(f64, f64, u32)>,
    ) -> Patch {
        match road {
            Some((d, _, _)) if d <= self.half_width => return Patch::Asphalt,
            Some((d, _, i)) if self.segs[i as usize].kerb && d <= self.edge => return Patch::Kerb,
            _ => {}
        }
        if self.walled {
            let zz = z.unwrap_or(f64::INFINITY);
            if let Some(i) = self.nearest_in_bvh(x, y, z, self.reach_radius) {
                let s = self.segs[i as usize];
                let (d, _, rz) = self.project(i, x, y);
                let side = if (x - s.a[0]) * -(s.b[1] - s.a[1]) + (y - s.a[1]) * (s.b[0] - s.a[0])
                    >= 0.0
                {
                    0
                } else {
                    1
                };
                if s.gravel[side] && d > self.edge + 1.0 && d <= s.wall[side] && rz <= zz + ABOVE {
                    return Patch::Gravel;
                }
            }
        }
        Patch::Grass
    }

    /// Distance from the nearest centreline, m, when within a metre of the kerbs.
    pub fn offset(&self, x: f64, y: f64) -> Option<f64> {
        self.on_road(x, y, None).map(|(d, _, _)| d)
    }

    /// Height of the ground at `(x, y)` under something at height `z`: where roads cross, the road at that
    /// height rather than the lowest.
    pub fn height_at(&self, x: f64, y: f64, z: f64) -> f64 {
        if !self.hilly {
            return 0.0;
        }
        match self.on_road(x, y, Some(z)) {
            Some((d, rz, _)) if d <= self.edge => rz,
            _ => self.height(x, y),
        }
    }

    /// [`Terrain::height_normal`] under something at height `z` (see [`Terrain::height_at`]).
    pub fn height_normal_at(&self, x: f64, y: f64, z: f64) -> (f64, [f64; 3]) {
        let h = self.height_at(x, y, z);
        if !self.hilly {
            return (h, [0.0, 0.0, 1.0]);
        }
        const E: f64 = 0.05;
        let dx = (self.height_at(x + E, y, z) - self.height_at(x - E, y, z)) / (2.0 * E);
        let dy = (self.height_at(x, y + E, z) - self.height_at(x, y - E, z)) / (2.0 * E);
        let len = (dx * dx + dy * dy + 1.0).sqrt();
        (h, [-dx / len, -dy / len, 1.0 / len])
    }

    /// Height, upward unit normal `[nx, ny, nz]`, and surface patch at `(x, y)`, reusing one road lookup.
    pub fn sample(&self, x: f64, y: f64) -> (f64, [f64; 3], Patch) {
        let road = self.on_road(x, y, None);
        let patch = self.patch_from_road(x, y, None, road);
        if !self.hilly {
            return (0.0, [0.0, 0.0, 1.0], patch);
        }
        let h = match road {
            Some((d, z, _)) if d <= self.edge => z,
            _ => self.height_off_road(x, y),
        };
        const E: f64 = 0.05;
        let dx = (self.height(x + E, y) - self.height(x - E, y)) / (2.0 * E);
        let dy = (self.height(x, y + E) - self.height(x, y - E)) / (2.0 * E);
        let len = (dx * dx + dy * dy + 1.0).sqrt();
        (h, [-dx / len, -dy / len, 1.0 / len], patch)
    }

    /// [`Terrain::sample`] under something at height `z` (see [`Terrain::height_at`]).
    pub fn sample_at(&self, x: f64, y: f64, z: f64) -> (f64, [f64; 3], Patch) {
        let road = self.on_road(x, y, Some(z));
        let patch = self.patch_from_road(x, y, Some(z), road);
        if !self.hilly {
            return (0.0, [0.0, 0.0, 1.0], patch);
        }
        let h = match road {
            Some((d, rz, _)) if d <= self.edge => rz,
            _ => self.height(x, y),
        };
        const E: f64 = 0.05;
        let dx = (self.height_at(x + E, y, z) - self.height_at(x - E, y, z)) / (2.0 * E);
        let dy = (self.height_at(x, y + E, z) - self.height_at(x, y - E, z)) / (2.0 * E);
        let len = (dx * dx + dy * dy + 1.0).sqrt();
        (h, [-dx / len, -dy / len, 1.0 / len], patch)
    }

    /// Height of the ground at `(x, y)`, m. Where roads cross, the lower road (the bridge stands above it).
    pub fn height(&self, x: f64, y: f64) -> f64 {
        if !self.hilly {
            return 0.0;
        }
        if let Some((d, z, _)) = self.on_road(x, y, None) {
            if d <= self.edge {
                return z;
            }
        }
        self.height_off_road(x, y)
    }

    fn height_off_road(&self, x: f64, y: f64) -> f64 {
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

    /// Steepest road grade (rise over run) along the centreline, 0 on flat tracks.
    pub fn max_grade(&self) -> f64 {
        self.max_grade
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

fn mid(s: &Seg) -> [f64; 2] {
    [0.5 * (s.a[0] + s.b[0]), 0.5 * (s.a[1] + s.b[1])]
}

/// Unit vector to the left of a segment's direction.
fn left_of(s: &Seg) -> [f64; 2] {
    let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
    let l = dx.hypot(dy).max(1e-12);
    [-dy / l, dx / l]
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Track, TRACK_FORMAT};

    fn serpentine_track(pairs: usize, len: f64, spacing: f64) -> Track {
        let mut pts = Vec::new();
        let r = spacing * 0.5;
        let segs = (len / 30.0).round().max(1.0) as usize;
        for k in 0..pairs {
            let y0 = (2 * k) as f64 * spacing;
            let y1 = (2 * k + 1) as f64 * spacing;
            for j in 0..=segs {
                pts.push([len * (j as f64 / segs as f64), y0]);
            }
            pts.push([len + r, y0 + r]);
            for j in (0..=segs).rev() {
                pts.push([len * (j as f64 / segs as f64), y1]);
            }
            if k + 1 < pairs {
                pts.push([-r, y1 + r]);
            }
        }
        let x_ret = -spacing * 3.0;
        let y_top = (2 * pairs - 1) as f64 * spacing;
        pts.push([x_ret, y_top]);
        let ret_segs = (y_top / 30.0).round().max(1.0) as usize;
        for j in (1..ret_segs).rev() {
            pts.push([x_ret, y_top * (j as f64 / ret_segs as f64)]);
        }
        pts.push([x_ret, 0.0]);
        let json = serde_json::json!({
            "format": TRACK_FORMAT,
            "id": "serpentine",
            "name": "Serpentine",
            "width_m": 4.0,
            "kerb_width_m": 0.0,
            "runoff_m": 60.0,
            "control_points": pts,
        })
        .to_string();
        crate::parse_track(&json).unwrap()
    }

    #[test]
    fn dense_serpentine_wall_build_is_fast_and_bounded() {
        let track = serpentine_track(55, 240.0, 8.0);
        assert!(track.problems().is_empty(), "{:?}", track.problems());
        assert!(track.length() > 25_000.0, "length {}", track.length());

        let t0 = std::time::Instant::now();
        let terrain = Terrain::new(&track);
        let elapsed = t0.elapsed();

        assert!(terrain.has_walls());
        assert_eq!(terrain.reach.order.len(), terrain.segs.len());
        assert!(
            elapsed.as_millis() < 2_000,
            "Terrain::new on dense serpentine took {} ms",
            elapsed.as_millis()
        );
        // Interior lane midpoints are clear of walls; halfway between lanes (4 m) is near a wall.
        let p = &track.centreline(2.0)[60];
        assert!(terrain.wall(p.pos[0], p.pos[1], 0.5).is_none());
    }

    #[test]
    fn sample_and_sample_at_match_separate_queries() {
        for path in ["../../tracks/test-loop.json", "../../tracks/suzuka.json"] {
            let text =
                std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let track = crate::parse_track(&text).unwrap();
            let terrain = Terrain::new(&track);
            let line = track.centreline(2.0);
            for p in line.iter().step_by(11) {
                let left = [-p.dir[1], p.dir[0]];
                for &lat in &[0.0, 4.0, 6.2, 10.0, -7.0] {
                    let (x, y) = (p.pos[0] + left[0] * lat, p.pos[1] + left[1] * lat);
                    let (h, n, patch) = terrain.sample(x, y);
                    let (eh, en) = terrain.height_normal(x, y);
                    let ep = terrain.patch(x, y);
                    assert_eq!(h, eh);
                    assert_eq!(n, en);
                    assert_eq!(patch, ep);

                    for &z in &[p.z, p.z + 7.0, p.z - 7.0] {
                        let (hz, nz, pz) = terrain.sample_at(x, y, z);
                        let (ehz, enz) = terrain.height_normal_at(x, y, z);
                        let epz = terrain.patch_at(x, y, z);
                        assert_eq!(hz, ehz);
                        assert_eq!(nz, enz);
                        assert_eq!(pz, epz);
                    }
                }
            }
        }
    }
}
