//! Junction dividers (see [`apex_spec::gore`]): the painted chevron gore where the legs' inner edges come apart,
//! the impact cushion and chevron board at the island's nose, and the low concrete barriers along the island.
//! Also the rule that keeps one leg's paint and roadside things off the other leg's asphalt.

use crate::mesh::MeshData;
use apex_spec::endless::{Endless, ROAD_WIDTH, STEP};
use apex_spec::gore::{Gore, Section, BARRIER_H, BARRIER_IN, BARRIER_W, CUSHION_LEN};
use glam::Vec3;

const PAINT: [f32; 3] = [0.92, 0.92, 0.88];
const CONCRETE: [f32; 3] = [0.6, 0.6, 0.57];
const YELLOW: [f32; 3] = [0.95, 0.75, 0.08];
const BLACK: [f32; 3] = [0.06, 0.06, 0.06];
const GRASS: [f32; 3] = [0.17, 0.22, 0.12];
/// How the chevrons and the cushion's reflective bands glow in headlights (drawn unlit, dim).
const SHINE: [f32; 3] = [0.75, 0.55, 0.06];

fn v(p: [f64; 2], z: f64) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, z as f32)
}

/// A solid slab on the footprint `foot` (four corners, counter-clockwise seen from above) from `z0` up to `z1`.
fn slab(m: &mut MeshData, mut foot: [Vec3; 4], mut z0: [f32; 4], mut z1: [f32; 4], col: [f32; 3]) {
    // Any corner order will do: turn it counter-clockwise.
    let area: f32 = (0..4)
        .map(|i| {
            let (p, q) = (foot[i], foot[(i + 1) % 4]);
            p.x * q.y - q.x * p.y
        })
        .sum();
    if area < 0.0 {
        foot.reverse();
        z0.reverse();
        z1.reverse();
    }
    let b = [0, 1, 2, 3].map(|i| foot[i].with_z(z0[i]));
    let t = [0, 1, 2, 3].map(|i| foot[i].with_z(z1[i]));
    m.quad(t, col);
    for i in 0..4 {
        let j = (i + 1) % 4;
        m.quad([b[i], b[j], t[j], t[i]], col);
    }
}

/// A flat quad facing up, whatever order its corners come in.
fn flat(m: &mut MeshData, c: [Vec3; 4], col: [f32; 3]) {
    let n = (c[1] - c[0]).cross(c[2] - c[0]);
    if n.z >= 0.0 {
        m.quad(c, col);
    } else {
        m.quad([c[3], c[2], c[1], c[0]], col);
    }
}

/// A strip across a section's gap: the point `u` m in from `a`'s edge (or from `b`'s, for negative `u`).
fn across(c: &Section, u: f64) -> ([f64; 2], f64) {
    let w = c.gap.max(1e-6);
    let t = if u >= 0.0 { u / w } else { 1.0 + u / w };
    c.lerp(t.clamp(0.0, 1.0))
}

/// Draw the parts of junction divider `g` that lie between `s0` and `s1` along the road: the painted gore and
/// marks into `paint` (drawn over the road), the cushion, board and barriers into `m`, the shine into `glow`.
pub fn draw(
    g: &Gore,
    s0: f64,
    s1: f64,
    paint: &mut MeshData,
    m: &mut MeshData,
    glow: &mut MeshData,
) {
    let within = |s: f64| s >= s0 && s < s1;
    // The painted gore: chevrons pointing back at the traffic across the V, from where the edges meet to the nose.
    let mut t = g.touch + 1.0;
    while t + 1.8 < g.nose {
        if within(t) {
            if let (Some(c), Some(d)) = (g.at(t), g.at(t + 1.8)) {
                let (tip, zt) = c.lerp(0.5);
                let (tip2, _) = g.at(t + 0.5).map_or((tip, zt), |e| e.lerp(0.5));
                for arm in [0.0, 1.0] {
                    let (end, ze) = d.lerp(if arm == 0.0 { 0.06 } else { 0.94 });
                    let (end2, _) = g
                        .at(t + 2.3)
                        .map_or((end, ze), |e| e.lerp(if arm == 0.0 { 0.06 } else { 0.94 }));
                    let lift = 0.035;
                    let q = [
                        v(tip, zt + lift),
                        v(end, ze + lift),
                        v(end2, ze + lift),
                        v(tip2, zt + lift),
                    ];
                    flat(paint, q, PAINT);
                }
            }
        }
        t += 3.5;
    }
    // Outline of the gore: a solid line along each leg's inner edge, from the touch to the nose.
    let mut s = (g.touch / STEP).floor() * STEP;
    while s < g.nose {
        if within(s) {
            if let (Some(c), Some(d)) = (g.at(s.max(g.touch)), g.at((s + STEP).min(g.nose))) {
                for (u0, u1) in [(0.05, 0.3), (-0.3, -0.05)] {
                    let (a0, z0) = across(&c, u0);
                    let (a1, _) = across(&c, u1);
                    let (b0, z1) = across(&d, u0);
                    let (b1, _) = across(&d, u1);
                    let lift = 0.035;
                    flat(
                        paint,
                        [
                            v(a0, z0 + lift),
                            v(b0, z1 + lift),
                            v(b1, z1 + lift),
                            v(a1, z0 + lift),
                        ],
                        PAINT,
                    );
                }
            }
        }
        s += STEP;
    }
    // The impact cushion at the nose: striped yellow and black, with reflective bands on its face.
    if within(g.nose) {
        if let (Some(c), Some(d)) = (g.at(g.nose), g.at(g.nose + CUSHION_LEN)) {
            let bands = 4;
            for i in 0..bands {
                let (f0, f1) = (i as f64 / bands as f64, (i + 1) as f64 / bands as f64);
                let col = if i % 2 == 0 { YELLOW } else { BLACK };
                let (p, q) = (
                    g.at(g.nose + CUSHION_LEN * f0).unwrap_or(c),
                    g.at(g.nose + CUSHION_LEN * f1).unwrap_or(d),
                );
                let (pa, za) = across(&p, BARRIER_IN);
                let (pb, _) = across(&p, -BARRIER_IN);
                let (qa, _) = across(&q, BARRIER_IN);
                let (qb, _) = across(&q, -BARRIER_IN);
                let z = za as f32;
                slab(
                    m,
                    [v(pa, 0.0), v(qa, 0.0), v(qb, 0.0), v(pb, 0.0)],
                    [z - 0.2; 4],
                    [z + 0.95; 4],
                    col,
                );
            }
            // Reflective chevrons on its face and the board behind it: two arrows, one pointing out onto each leg.
            let (fa, za) = across(&c, BARRIER_IN);
            let (fb, _) = across(&c, -BARRIER_IN);
            let face = |u: f64, h: f64| {
                let p = [fa[0] + (fb[0] - fa[0]) * u, fa[1] + (fb[1] - fa[1]) * u];
                Vec3::new(
                    (p[0] - c.dir[0] * 0.03) as f32,
                    (p[1] - c.dir[1] * 0.03) as f32,
                    (za + h) as f32,
                )
            };
            for (lo, hi) in [(0.2, 0.35), (0.55, 0.7)] {
                glow.quad(
                    [face(1.0, lo), face(0.0, lo), face(0.0, hi), face(1.0, hi)],
                    SHINE,
                );
            }
            // The board: on two posts just behind the cushion, black with a yellow chevron each way.
            let b = g.at(g.nose + CUSHION_LEN + 0.4).unwrap_or(d);
            let (ba, zb) = across(&b, BARRIER_IN + 0.1);
            let (bb, _) = across(&b, -(BARRIER_IN + 0.1));
            let mid = [(ba[0] + bb[0]) / 2.0, (ba[1] + bb[1]) / 2.0];
            let side = {
                let (dx, dy) = (bb[0] - ba[0], bb[1] - ba[1]);
                let n = dx.hypot(dy).max(1e-6);
                [dx / n, dy / n]
            };
            let half = 0.9f64;
            let at = |u: f64, h: f64, out: f64| {
                Vec3::new(
                    (mid[0] + side[0] * u - b.dir[0] * out) as f32,
                    (mid[1] + side[1] * u - b.dir[1] * out) as f32,
                    (zb + h) as f32,
                )
            };
            for u in [-0.5, 0.5] {
                slab(
                    m,
                    [
                        at(u - 0.05, 0.0, -0.05),
                        at(u + 0.05, 0.0, -0.05),
                        at(u + 0.05, 0.0, 0.05),
                        at(u - 0.05, 0.0, 0.05),
                    ],
                    [zb as f32 - 0.2; 4],
                    [zb as f32 + 1.0; 4],
                    [0.3, 0.3, 0.3],
                );
            }
            slab(
                m,
                [
                    at(-half, 0.0, -0.04),
                    at(half, 0.0, -0.04),
                    at(half, 0.0, 0.04),
                    at(-half, 0.0, 0.04),
                ],
                [zb as f32 + 1.0; 4],
                [zb as f32 + 1.9; 4],
                BLACK,
            );
            // Chevrons: on the a side pointing towards a, on the b side towards b.
            for sgn in [-1.0f64, 1.0] {
                for k in 0..2 {
                    let u0 = sgn * (0.25 + 0.3 * k as f64);
                    let tip = u0 + sgn * 0.22;
                    for (h0, h1, from, to) in [(1.15, 1.45, u0, tip), (1.45, 1.75, tip, u0)] {
                        let w = 0.09 * sgn;
                        let q = [
                            at(from - w, h0, 0.06),
                            at(to - w, h1, 0.06),
                            at(to + w, h1, 0.06),
                            at(from + w, h0, 0.06),
                        ];
                        glow.quad(
                            if sgn > 0.0 {
                                [q[3], q[2], q[1], q[0]]
                            } else {
                                q
                            },
                            YELLOW,
                        );
                    }
                }
            }
        }
    }
    // The barriers along both sides of the island, and its grass between.
    let mut s = (g.nose / STEP).floor() * STEP;
    while s < g.end {
        let (from, to) = ((s).max(g.nose + CUSHION_LEN), (s + STEP).min(g.end));
        if within(s) && to > from {
            if let (Some(c), Some(d)) = (g.at(from), g.at(to)) {
                for side in [1.0f64, -1.0] {
                    let u0 = side * BARRIER_IN;
                    let u1 = side * (BARRIER_IN + BARRIER_W);
                    let (c0, zc) = across(&c, u0);
                    let (c1, _) = across(&c, u1);
                    let (d0, zd) = across(&d, u0);
                    let (d1, _) = across(&d, u1);
                    let foot = [v(c0, 0.0), v(d0, 0.0), v(d1, 0.0), v(c1, 0.0)];
                    let (zc, zd) = (zc as f32, zd as f32);
                    let z0 = [zc, zd, zd, zc];
                    slab(
                        m,
                        foot,
                        z0.map(|z| z - 0.2),
                        z0.map(|z| z + BARRIER_H as f32),
                        CONCRETE,
                    );
                }
                if c.gap < 12.0 {
                    let w = BARRIER_IN + BARRIER_W;
                    let (c0, zc) = across(&c, w);
                    let (c1, _) = across(&c, -w);
                    let (d0, zd) = across(&d, w);
                    let (d1, _) = across(&d, -w);
                    let lift = 0.12;
                    m.quad(
                        [
                            v(c0, zc + lift),
                            v(d0, zd + lift),
                            v(d1, zd + lift),
                            v(c1, zc + lift),
                        ],
                        GRASS,
                    );
                }
            }
        }
        s += STEP;
    }
}

/// Whether `(x, y)` is on the asphalt of any road other than road number `own` (as [`Endless::nearest`] numbers
/// them), `inset` m in from its edge: one leg's paint, kerbs and roadside things must keep off the other's.
pub fn on_other_road(e: &Endless, own: usize, x: f64, y: f64, inset: f64) -> bool {
    e.distance_to_road_except(own, x, y, ROAD_WIDTH / 2.0 - inset)
        .is_some()
}

/// Drop the triangles of `m` (a road's paint and kerbs) whose middle lies on another road's asphalt.
pub fn clip_paint(e: &Endless, own: usize, m: &mut MeshData) {
    let mut keep = Vec::with_capacity(m.indices.len());
    for t in m.indices.chunks(3) {
        let c = t.iter().fold(Vec3::ZERO, |a, &i| {
            a + Vec3::from(m.vertices[i as usize].pos)
        }) / 3.0;
        if !on_other_road(e, own, c.x as f64, c.y as f64, 0.05) {
            keep.extend_from_slice(t);
        }
    }
    m.indices = keep;
}
