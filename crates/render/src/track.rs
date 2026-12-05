//! Turns a track file into a static mesh (grass, asphalt, kerbs, start line) and scenery items (trees, stands).

use apex_spec::{Terrain, Track};
use glam::{Mat4, Quat, Vec3};

use crate::mesh::MeshData;
use crate::scene::{DrawItem, MeshId};

/// Corners tighter than this radius get kerbs (matches the physics).
pub const KERB_RADIUS: f64 = apex_spec::KERB_RADIUS;

const GRASS_A: [f32; 3] = [0.30, 0.55, 0.25];
const GRASS_B: [f32; 3] = [0.27, 0.50, 0.22];
const ASPHALT: [f32; 3] = [0.30, 0.31, 0.34];
const LINE: [f32; 3] = [0.92, 0.92, 0.9];
const KERB_RED: [f32; 3] = [0.82, 0.18, 0.15];
const GRAVEL: [f32; 3] = [0.80, 0.71, 0.52];
const WALL: [f32; 3] = [0.66, 0.67, 0.70];
const WALL_TOP: [f32; 3] = [0.88, 0.88, 0.86];
const WALL_BLUE: [f32; 3] = [0.22, 0.38, 0.68];
const TYRE_RED: [f32; 3] = [0.78, 0.16, 0.14];
const TYRE_WHITE: [f32; 3] = [0.9, 0.9, 0.88];
const CONCRETE: [f32; 3] = [0.55, 0.55, 0.53];
/// Barrier height, m (tyre walls and Armco are about a metre).
const WALL_HEIGHT: f32 = 1.0;

/// The ground and track surface as one static mesh.
pub fn track_mesh(track: &Track) -> MeshData {
    let mut m = MeshData::default();
    let pts = track.centreline(2.0);
    let n = pts.len();
    if n < 3 {
        return m;
    }
    // Grass: mown stripes around the whole circuit. On a hilly track the land near it is a height grid that
    // follows the same terrain the physics drives on, and flat stripes cover the rest.
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in &pts {
        x0 = x0.min(p.pos[0]);
        x1 = x1.max(p.pos[0]);
        y0 = y0.min(p.pos[1]);
        y1 = y1.max(p.pos[1]);
    }
    let margin = 1200.0;
    let (bx0, bx1, by0, by1) = (x0, x1, y0, y1);
    let terrain = Terrain::new(track);
    if terrain.is_hilly() {
        // The height grid only needs to cover the stretches off level ground (on a big circuit with one bridge,
        // a small patch); flat stripes cover the rest.
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in pts.iter().filter(|p| p.z.abs() > 0.01) {
            x0 = x0.min(p.pos[0]);
            x1 = x1.max(p.pos[0]);
            y0 = y0.min(p.pos[1]);
            y1 = y1.max(p.pos[1]);
        }
        let reach = track.width_m / 2.0 + track.kerb_width_m + apex_spec::SPREAD + 8.0;
        let cell = 4.0;
        let snap = |v: f64, up: bool| {
            if up {
                (v / 8.0).ceil() * 8.0
            } else {
                (v / 8.0).floor() * 8.0
            }
        };
        let (hx0, hx1, hy0, hy1) = (
            snap(x0 - reach, false),
            snap(x1 + reach, true),
            snap(y0 - reach, false),
            snap(y1 + reach, true),
        );
        let (nx, ny) = (((hx1 - hx0) / cell) as usize, ((hy1 - hy0) / cell) as usize);
        // Sink the land a little under the road, so the asphalt (a separate surface) never shows grass through.
        let edge = track.width_m / 2.0 + track.kerb_width_m;
        let z: Vec<f32> = (0..=ny)
            .flat_map(|j| (0..=nx).map(move |i| (i, j)))
            .map(|(i, j)| {
                let (x, y) = (hx0 + i as f64 * cell, hy0 + j as f64 * cell);
                let sink = terrain
                    .offset(x, y)
                    .map_or(0.0, |d| 0.15 * (1.0 - ((d - edge) / 3.0).clamp(0.0, 1.0)));
                (terrain.height(x, y) - sink) as f32
            })
            .collect();
        for j in 0..ny {
            for i in 0..nx {
                let v = |a: usize, b: usize| {
                    Vec3::new(
                        (hx0 + a as f64 * cell) as f32,
                        (hy0 + b as f64 * cell) as f32,
                        z[b * (nx + 1) + a],
                    )
                };
                let col = if (i / 2) % 2 == 0 { GRASS_A } else { GRASS_B };
                m.quad([v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j + 1)], col);
            }
        }
        let (ox0, ox1, oy0, oy1) = (bx0 - margin, bx1 + margin, by0 - margin, by1 + margin);
        stripes(&mut m, ox0, ox1, oy0, hy0);
        stripes(&mut m, ox0, ox1, hy1, oy1);
        stripes(&mut m, ox0, hx0, hy0, hy1);
        stripes(&mut m, hx1, ox1, hy0, hy1);
    } else {
        stripes(&mut m, x0 - margin, x1 + margin, y0 - margin, y1 + margin);
    }
    let hw = (track.width_m / 2.0) as f32;
    let kw = track.kerb_width_m as f32;
    let at = |i: usize| {
        let p = pts[i % n];
        let pos = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32);
        let left = Vec3::new(-p.dir[1] as f32, p.dir[0] as f32, 0.0);
        (pos, left, p.curvature.abs() > 1.0 / KERB_RADIUS)
    };
    for i in 0..n {
        let (p, l, kerb_a) = at(i);
        let (q, lq, kerb_b) = at(i + 1);
        let up = Vec3::Z * 0.02;
        // Asphalt.
        m.quad(
            [
                p - l * hw + up,
                q - lq * hw + up,
                q + lq * hw + up,
                p + l * hw + up,
            ],
            ASPHALT,
        );
        // White edge lines, 0.25 m wide just inside the edge.
        let e = Vec3::Z * 0.025;
        for s in [-1.0f32, 1.0] {
            let (a0, a1) = (p + l * s * (hw - 0.45), p + l * s * (hw - 0.2));
            let (b0, b1) = (q + lq * s * (hw - 0.45), q + lq * s * (hw - 0.2));
            if s > 0.0 {
                m.quad([a0 + e, b0 + e, b1 + e, a1 + e], LINE);
            } else {
                m.quad([a1 + e, b1 + e, b0 + e, a0 + e], LINE);
            }
        }
        // Kerbs on corners, alternating red and white every 2 m.
        if kerb_a || kerb_b {
            let col = if i % 2 == 0 { KERB_RED } else { LINE };
            let k = Vec3::Z * 0.06;
            for s in [-1.0f32, 1.0] {
                let (a0, a1) = (p + l * s * hw, p + l * s * (hw + kw));
                let (b0, b1) = (q + lq * s * hw, q + lq * s * (hw + kw));
                if s > 0.0 {
                    m.quad([a0 + k, b0 + k, b1 + k, a1 + k], col);
                } else {
                    m.quad([a1 + k, b1 + k, b0 + k, a0 + k], col);
                }
            }
        }
    }
    barriers(&mut m, track, &terrain);
    // Chequered start line across the track at the first point.
    let (p, l, _) = at(0);
    let g = pts[0].grade as f32;
    let fwd = Vec3::new(l.y, -l.x, g).normalize();
    let cells = 12;
    for c in 0..cells {
        for r in 0..2 {
            let a = -hw + c as f32 * (2.0 * hw / cells as f32);
            let b = a + 2.0 * hw / cells as f32;
            let (f0, f1) = (r as f32 * 0.9 - 0.9, r as f32 * 0.9);
            let col = if (c + r) % 2 == 0 {
                LINE
            } else {
                [0.08, 0.08, 0.09]
            };
            let z = Vec3::Z * 0.03;
            m.quad(
                [
                    p + l * a + fwd * f0 + z,
                    p + l * a + fwd * f1 + z,
                    p + l * b + fwd * f1 + z,
                    p + l * b + fwd * f0 + z,
                ],
                col,
            );
        }
    }
    m
}

/// Gravel traps, barriers along both sides, and bridge decks where the track crosses itself.
fn barriers(m: &mut MeshData, track: &Track, terrain: &Terrain) {
    let v = terrain.verges();
    let n = v.len();
    if n < 3 {
        return;
    }
    let edge = track.width_m / 2.0 + track.kerb_width_m;
    let at = |i: usize, side: usize, d: f64| {
        let g = &v[i % n];
        let sign = if side == 0 { 1.0 } else { -1.0 };
        [
            g.pos[0] + g.left[0] * sign * d,
            g.pos[1] + g.left[1] * sign * d,
        ]
    };
    // Where each side's wall is drawn: not where its line folds inside the run-off of a tight corner or of
    // another stretch.
    let shown: Vec<[bool; 2]> = (0..n)
        .map(|i| {
            [0, 1].map(|side| {
                let q = at(i, side, v[i].wall[side]);
                terrain
                    .wall_margin(q[0], q[1], v[i].z + 0.5)
                    .is_some_and(|(over, _)| over > -0.8)
            })
        })
        .collect();
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (&v[i], &v[j]);
        for side in 0..2 {
            // Gravel from a metre past the kerb to the wall.
            if a.gravel[side]
                && b.gravel[side]
                && a.wall[side] > edge + 2.0
                && b.wall[side] > edge + 2.0
            {
                let p = |k: usize, d: f64| {
                    let q = at(k, side, d);
                    Vec3::new(
                        q[0] as f32,
                        q[1] as f32,
                        terrain.height(q[0], q[1]) as f32 + 0.04,
                    )
                };
                let (a0, a1) = (p(i, edge + 1.0), p(i, a.wall[side] - 0.3));
                let (b0, b1) = (p(j, edge + 1.0), p(j, b.wall[side] - 0.3));
                if side == 0 {
                    m.quad([a0, b0, b1, a1], GRAVEL);
                } else {
                    m.quad([a1, b1, b0, a0], GRAVEL);
                }
            }
            if !(shown[i][side] && shown[j][side]) {
                continue;
            }
            let (qa, qb) = (at(i, side, a.wall[side]), at(j, side, b.wall[side]));
            // Base: the deck on a bridge, otherwise the land. Walls beside a road that dips under a bridge rise to
            // the land above (the abutments).
            let ground = |q: [f64; 2], g: &apex_spec::Verge| {
                let land = terrain.height_at(q[0], q[1], g.z + 0.5);
                if g.bridge {
                    (
                        g.z,
                        (terrain.height(q[0], q[1]).max(g.z + WALL_HEIGHT as f64)) as f32,
                    )
                } else {
                    (land, (land + WALL_HEIGHT as f64) as f32)
                }
            };
            let ((za0, za1), (zb0, zb1)) = (ground(qa, a), ground(qb, b));
            let (za1, zb1) = (
                za1.max(za0 as f32 + WALL_HEIGHT),
                zb1.max(zb0 as f32 + WALL_HEIGHT),
            );
            let pa = Vec3::new(qa[0] as f32, qa[1] as f32, za0 as f32);
            let pb = Vec3::new(qb[0] as f32, qb[1] as f32, zb0 as f32);
            let ta = Vec3::new(pa.x, pa.y, za1);
            let tb = Vec3::new(pb.x, pb.y, zb1);
            // Tyre walls on the outside of corners (red and white every 4 m), concrete on bridges, blue and white
            // Armco-style panels elsewhere.
            let col = if a.bridge {
                CONCRETE
            } else if a.gravel[side] {
                if (i / 2) % 2 == 0 {
                    TYRE_RED
                } else {
                    TYRE_WHITE
                }
            } else if (i / 3) % 4 == 0 {
                WALL_BLUE
            } else {
                WALL
            };
            // Both faces, so the wall reads from either side, and a light top edge.
            m.quad([pa, pb, tb, ta], col);
            m.quad([pb, pa, ta, tb], col);
            let out = {
                let l = Vec3::new(a.left[0] as f32, a.left[1] as f32, 0.0);
                if side == 0 {
                    l * 0.35
                } else {
                    -l * 0.35
                }
            };
            m.quad([ta, tb, tb + out, ta + out], WALL_TOP);
        }
        // Bridge deck: girders under the road edges where the land falls away beneath.
        if a.bridge && b.bridge {
            for side in 0..2 {
                let (qa, qb) = (at(i, side, edge + 0.3), at(j, side, edge + 0.3));
                let below = terrain
                    .height(qa[0], qa[1])
                    .min(terrain.height(qb[0], qb[1]));
                if below < a.z - 2.0 {
                    let pa = Vec3::new(qa[0] as f32, qa[1] as f32, a.z as f32);
                    let pb = Vec3::new(qb[0] as f32, qb[1] as f32, b.z as f32);
                    let d = Vec3::Z * 1.2;
                    m.quad([pa - d, pb - d, pb, pa], CONCRETE);
                    m.quad([pb - d, pa - d, pa, pb], CONCRETE);
                }
            }
        }
    }
}

/// Flat mown stripes (8 m wide, along y) covering a rectangle at ground level, in pieces at most [`PIECE`] long:
/// kilometre-long slivers lose depth precision on some GPUs and show through the asphalt laid just above them.
fn stripes(m: &mut MeshData, x0: f64, x1: f64, y0: f64, y1: f64) {
    const PIECE: f64 = 128.0;
    let mut y = y0;
    while y < y1 {
        stripe_band(m, x0, x1, y, (y + PIECE).min(y1));
        y += PIECE;
    }
}

fn stripe_band(m: &mut MeshData, x0: f64, x1: f64, y0: f64, y1: f64) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let stripe = 8.0;
    let (y0, y1) = (y0 as f32, y1 as f32);
    for i in (x0 / stripe).floor() as i32..(x1 / stripe).ceil() as i32 {
        let a = (i as f64 * stripe).max(x0) as f32;
        let b = ((i + 1) as f64 * stripe).min(x1) as f32;
        let col = if i.rem_euclid(2) == 0 {
            GRASS_A
        } else {
            GRASS_B
        };
        m.quad(
            [
                Vec3::new(a, y0, 0.0),
                Vec3::new(b, y0, 0.0),
                Vec3::new(b, y1, 0.0),
                Vec3::new(a, y1, 0.0),
            ],
            col,
        );
    }
}

/// Trees, a grandstand and a start gantry, placed from the track's scenery seed.
pub fn scenery_items(track: &Track, boxes: MeshId, cones: MeshId) -> Vec<DrawItem> {
    let pts = track.centreline(2.0);
    let terrain = Terrain::new(track);
    let mut items = Vec::new();
    if pts.len() < 3 {
        return items;
    }
    let clearance =
        track.width_m / 2.0 + track.runoff_m.map_or(14.0, |r| (1.6 * r + 4.0).max(14.0));
    let near_track = |x: f64, y: f64| {
        pts.iter()
            .any(|p| (p.pos[0] - x).hypot(p.pos[1] - y) < clearance)
    };
    let mut rng = track.scenery.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || {
        // xorshift64*
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        (rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    };
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in &pts {
        x0 = x0.min(p.pos[0]);
        x1 = x1.max(p.pos[0]);
        y0 = y0.min(p.pos[1]);
        y1 = y1.max(p.pos[1]);
    }
    let pad = 120.0;
    let mut placed = 0;
    let mut tries = 0;
    while placed < track.scenery.trees && tries < track.scenery.trees * 20 {
        tries += 1;
        let x = x0 - pad + next() * (x1 - x0 + 2.0 * pad);
        let y = y0 - pad + next() * (y1 - y0 + 2.0 * pad);
        if near_track(x, y) {
            continue;
        }
        let h = 5.0 + next() as f32 * 6.0;
        let r = h * (0.35 + next() as f32 * 0.15);
        let shade = 0.8 + next() as f32 * 0.3;
        let pos = Vec3::new(x as f32, y as f32, terrain.height(x, y) as f32);
        items.push(DrawItem {
            mesh: boxes,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(0.5, 0.5, h * 0.3),
                Quat::IDENTITY,
                pos + Vec3::Z * h * 0.15,
            ),
            color: [0.4, 0.28, 0.18, 1.0],
        });
        items.push(DrawItem {
            mesh: cones,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(r * 2.0, r * 2.0, h * 0.85),
                Quat::IDENTITY,
                pos + Vec3::Z * h * 0.2,
            ),
            color: [0.16 * shade, 0.42 * shade, 0.2 * shade, 1.0],
        });
        placed += 1;
    }
    // Grandstand beside the start, on the left, and a gantry over the line.
    let p = pts[0];
    let fwd = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
    let left = Vec3::new(-fwd.y, fwd.x, 0.0);
    let yaw = fwd.y.atan2(fwd.x);
    let rot = Quat::from_rotation_z(yaw);
    let behind = track.runoff_m.map_or(12.0, |r| r + 4.0) as f32;
    let mut base = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, 0.0)
        + left * (track.width_m as f32 / 2.0 + behind);
    base.z = terrain.height(base.x as f64, base.y as f64) as f32;
    for step in 0..4 {
        let s = step as f32;
        items.push(DrawItem {
            mesh: boxes,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(40.0, 2.0, 1.0 + s * 1.2),
                rot,
                base + left * (s * 2.0) + Vec3::Z * (0.5 + s * 0.6) - fwd * 25.0,
            ),
            color: if step % 2 == 0 {
                [0.7, 0.72, 0.78, 1.0]
            } else {
                [0.24, 0.42, 0.7, 1.0]
            },
        });
    }
    items.push(DrawItem {
        mesh: boxes,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(42.0, 1.0, 0.6),
            rot,
            base + left * 9.0 + Vec3::Z * 6.0 - fwd * 25.0,
        ),
        color: [0.85, 0.2, 0.15, 1.0],
    });
    let hw = track.width_m as f32 / 2.0 + 1.5;
    let line = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32);
    for s in [-1.0f32, 1.0] {
        items.push(DrawItem {
            mesh: boxes,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(0.5, 0.5, 6.0),
                rot,
                line + left * s * hw + Vec3::Z * 3.0,
            ),
            color: [0.2, 0.2, 0.22, 1.0],
        });
    }
    items.push(DrawItem {
        mesh: boxes,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.6, hw * 2.0 + 0.5, 1.2),
            rot,
            line + Vec3::Z * 6.2,
        ),
        color: [0.95, 0.95, 0.92, 1.0],
    });
    items
}

/// Colours of the racing line: accelerate, hold (at the cornering limit), brake.
const LINE_GO: [f32; 3] = [0.55, 1.0, 0.2];
const LINE_HOLD: [f32; 3] = [0.98, 0.78, 0.15];
const LINE_BRAKE: [f32; 3] = [0.92, 0.15, 0.12];

/// The racing line painted on the asphalt, from `[x, y, speed, phase, ...]` (phase 1 accelerate, 0 hold, -1 brake),
/// as a closed loop, lying on the road surface `height(x, y)`. Drawn as short dashes so the track still reads
/// underneath.
pub fn racing_line_mesh(points: &[f32], height: impl Fn(f32, f32) -> f32) -> MeshData {
    let mut m = MeshData::default();
    let n = points.len() / 4;
    if n < 3 {
        return m;
    }
    let at = |i: usize| {
        let o = (i % n) * 4;
        let (x, y) = (points[o], points[o + 1]);
        (Vec3::new(x, y, height(x, y) + 0.035), points[o + 3])
    };
    let half = 0.35;
    for i in 0..n {
        // Every third segment is a gap.
        if i % 3 == 2 {
            continue;
        }
        let ((a, phase), (b, _), (c, _)) = (at(i + n - 1), at(i), at(i + 1));
        let (p, q) = (b, c);
        let d0 = (b - a).normalize_or_zero();
        let d1 = (c - b).normalize_or_zero();
        let l0 = Vec3::new(-d0.y, d0.x, 0.0).normalize_or_zero() * half;
        let l1 = Vec3::new(-d1.y, d1.x, 0.0).normalize_or_zero() * half;
        let col = if phase > 0.5 {
            LINE_GO
        } else if phase < -0.5 {
            LINE_BRAKE
        } else {
            LINE_HOLD
        };
        m.quad([p - l0, q - l1, q + l1, p + l0], col);
    }
    m
}
