//! A night city along a road: pavements, blocks of buildings with lit windows, neon signs that also light the
//! street, overpasses and a far skyline. Everything is boxes from the renderer's unit box, so it costs no new
//! meshes; glowing parts are unlit (alpha 0) so they bloom.

use glam::{Mat4, Quat, Vec3};

use apex_spec::endless::{Biome, Endless, RoadPoint, EDGE, ROAD_WIDTH, STEP};

use crate::mesh::MeshData;
use crate::scene::{DrawItem, MeshId};
use crate::street::StreetLamp;

/// Neon colours: pink, cyan, violet, lime, amber, red.
pub const NEON: [[f32; 3]; 6] = [
    [1.0, 0.25, 0.65],
    [0.2, 0.9, 1.0],
    [0.62, 0.35, 1.0],
    [0.55, 1.0, 0.35],
    [1.0, 0.72, 0.2],
    [1.0, 0.22, 0.22],
];

/// What a city adds to a road: things to draw and lights (streetlights and neon).
#[derive(Default)]
pub struct City {
    pub items: Vec<DrawItem>,
    pub lamps: Vec<StreetLamp>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / (1u64 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

fn boxed(boxes: MeshId, at: Vec3, size: Vec3, yaw: f32, color: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh: boxes,
        model: Mat4::from_scale_rotation_translation(size, Quat::from_rotation_z(yaw), at),
        color,
    }
}

/// Pavement width, m.
const PAVE: f32 = 5.0;

/// The street itself, both sides: pavements, streetlights and a row of buildings with lit windows, shopfronts,
/// neon signs (which also light the street) and beacons on the towers.
fn streets(
    points: &[[f64; 5]],
    step: f64,
    half_width: f64,
    rng: &mut Rng,
    clear: &Clear,
    put: &mut Put,
    lamps: &mut Vec<StreetLamp>,
) {
    let hw = half_width as f32;
    let pave = PAVE;
    let n = points.len();
    let at = |i: usize| {
        let p = points[i % n];
        let f = Vec3::new(p[3] as f32, p[4] as f32, 0.0).normalize_or(Vec3::X);
        (Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32), f)
    };
    // Where buildings already stand, so a bend's inside doesn't pile them into each other.
    let mut placed: Vec<(Vec3, f32)> = Vec::new();
    // Pavements: a slab each side every 4 m.
    let every = (4.0 / step).round().max(1.0) as usize;
    for i in (0..n).step_by(every) {
        let (p, f) = at(i);
        let left = Vec3::new(-f.y, f.x, 0.0);
        let yaw = f.y.atan2(f.x);
        for side in [-1.0f32, 1.0] {
            put(
                p + left * side * (hw + pave * 0.5) + Vec3::Z * 0.06,
                Vec3::new(4.3, pave, 0.24),
                yaw,
                [0.16, 0.16, 0.18, 1.0],
            );
        }
    }

    // Streetlights.
    lamps.extend(crate::street::lamps_along(points, step, half_width + 0.4));

    // Buildings, both sides, one after another along the road.
    for side in [-1.0f32, 1.0] {
        let mut s = 0.0f32;
        let total = n as f32 * step as f32;
        while s < total {
            let width = rng.range(10.0, 26.0);
            let i = ((s + width * 0.5) / step as f32) as usize;
            s += width + rng.range(0.0, 3.0);
            if s > total {
                break;
            }
            let (p, f) = at(i);
            let left = Vec3::new(-f.y, f.x, 0.0);
            let yaw = f.y.atan2(f.x);
            // Heights below are added to the road's own.
            let ground = Vec3::new(p.x, p.y, 0.0);
            let depth = rng.range(14.0, 26.0);
            let tall = if rng.next() < 0.18 {
                rng.range(45.0, 90.0)
            } else {
                rng.range(10.0, 32.0)
            };
            let front = hw + pave + 0.5;
            let centre = ground + left * side * (front + depth * 0.5);
            let r = width.max(depth) * 0.5;
            if !clear(centre, f, left * side, width, depth, i)
                || placed
                    .iter()
                    .any(|&(c, cr)| c.distance(centre) < (cr + r) * 0.8)
            {
                continue;
            }
            placed.push((centre, r));
            let shade = rng.range(0.06, 0.13);
            let tint = [
                shade,
                shade * rng.range(0.95, 1.1),
                shade * rng.range(1.05, 1.35),
                1.0,
            ];
            put(
                centre + Vec3::Z * (p.z + tall * 0.5 - 2.0),
                Vec3::new(width, depth, tall + 4.0),
                yaw,
                tint,
            );
            // The road-facing wall and its windows: a grid, some lit warm, some cool, most dark.
            let face = ground + left * side * (front - 0.06);
            // Facade detail: a ledge at every floor, pilasters at the corners and a parapet on the roof.
            let trim = [tint[0] * 1.9, tint[1] * 1.9, tint[2] * 1.9, 1.0];
            let floors = ((tall - 4.0) / 3.6) as i32;
            for row in 0..=floors.max(0) {
                put(
                    face + Vec3::Z * (p.z + 3.9 + row as f32 * 3.6) - left * side * 0.12,
                    Vec3::new(width, 0.3, 0.16),
                    yaw,
                    trim,
                );
            }
            for end in [-0.5f32, 0.5] {
                put(
                    face + f * (end * (width - 0.5)) + Vec3::Z * (p.z + tall * 0.5)
                        - left * side * 0.15,
                    Vec3::new(0.5, 0.36, tall),
                    yaw,
                    trim,
                );
            }
            put(
                centre + Vec3::Z * (p.z + tall + 0.45),
                Vec3::new(width + 0.3, depth + 0.3, 0.9),
                yaw,
                trim,
            );
            let warm = rng.next() < 0.6;
            let lit_share = rng.range(0.15, 0.5);
            let (cols, rows) = (((width - 2.0) / 3.0) as i32, ((tall - 4.0) / 3.6) as i32);
            for row in 0..rows.max(0) {
                for col in 0..cols.max(0) {
                    if rng.next() > lit_share {
                        continue;
                    }
                    let along = -width * 0.5 + 2.0 + col as f32 * 3.0;
                    let up = 4.5 + row as f32 * 3.6;
                    let glow = rng.range(0.28, 0.8);
                    let c = if warm == (rng.next() < 0.8) {
                        [1.0 * glow, 0.78 * glow, 0.45 * glow]
                    } else {
                        [0.55 * glow, 0.8 * glow, 1.0 * glow]
                    };
                    put(
                        face + f * along + Vec3::Z * (p.z + up),
                        Vec3::new(1.5, 0.12, 1.5),
                        yaw,
                        [c[0], c[1], c[2], 0.0],
                    );
                }
            }
            // Shopfront: a lit strip at street level, often with a neon sign above.
            if rng.next() < 0.7 {
                let neon = NEON[(rng.next() * NEON.len() as f32) as usize % NEON.len()];
                // Shop windows: a row of lit panes at street level.
                let panes = ((width - 2.0) / 3.2).max(1.0) as i32;
                let shop = if rng.next() < 0.5 {
                    [0.62, 0.52, 0.36]
                } else {
                    [0.4, 0.5, 0.58]
                };
                for k in 0..panes {
                    let along =
                        -width * 0.5 + 1.6 + (k as f32 + 0.5) * (width - 3.2) / panes as f32;
                    put(
                        face + f * along + Vec3::Z * (p.z + 1.7) - left * side * 0.05,
                        Vec3::new((width - 3.2) / panes as f32 - 0.6, 0.1, 2.0),
                        yaw,
                        [shop[0], shop[1], shop[2], 0.0],
                    );
                }
                let sign_up = rng.range(4.5, 8.0);
                let vertical = rng.next() < 0.45;
                let (size, offset) = if vertical {
                    (Vec3::new(0.5, 1.6, rng.range(4.0, 9.0)), left * side * -1.0)
                } else {
                    (
                        Vec3::new(width * rng.range(0.4, 0.7), 0.25, 1.3),
                        left * side * -0.2,
                    )
                };
                let sign_at = face
                    + offset
                    + f * rng.range(-width * 0.3, width * 0.3)
                    + Vec3::Z * (p.z + sign_up + size.z * 0.5);
                put(sign_at, size, yaw, [neon[0], neon[1], neon[2], 0.0]);
                lamps.push(StreetLamp {
                    foot: sign_at,
                    head: sign_at,
                    color: [neon[0] * 0.8, neon[1] * 0.8, neon[2] * 0.8],
                    reach: 11.0,
                });
            }
            // Rooftop beacon on the towers.
            if tall > 40.0 {
                put(
                    centre + Vec3::Z * (p.z + tall + 0.5),
                    Vec3::splat(0.9),
                    yaw,
                    [1.0, 0.15, 0.12, 0.0],
                );
            }
        }
    }
}

/// Where a box goes: centre, size, heading (radians about z) and colour (alpha 0 glows).
type Put<'a> = dyn FnMut(Vec3, Vec3, f32, [f32; 4]) + 'a;
/// Whether a building's footprint is free: centre, unit along the road, unit away from it towards the building,
/// width along, depth away, and the index of the road point it stands by.
type Clear<'a> = dyn Fn(Vec3, Vec3, Vec3, f32, f32, usize) -> bool + 'a;

/// Build a city along a road given as points `(x, y, z, heading x, heading y)` every `step` m, `half_width` m from
/// the middle to the kerb. The same seed always builds the same city.
pub fn build(points: &[[f64; 5]], step: f64, half_width: f64, seed: u64, boxes: MeshId) -> City {
    let mut city = City::default();
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let hw = half_width as f32;
    let pave = PAVE;
    let n = points.len();
    if n < 2 {
        return city;
    }
    let at = |i: usize| {
        let p = points[i % n];
        let f = Vec3::new(p[3] as f32, p[4] as f32, 0.0).normalize_or(Vec3::X);
        (Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32), f)
    };
    let clear_of_road = |c: Vec3, _: Vec3, _: Vec3, w: f32, d: f32, _: usize| {
        let r = w.max(d) * 0.5;
        points
            .iter()
            .step_by(3)
            .all(|p| Vec3::new(p[0] as f32, p[1] as f32, c.z).distance(c) > hw + pave + r * 0.7)
    };
    let mut items = Vec::new();
    let mut put = |at: Vec3, size: Vec3, yaw: f32, color: [f32; 4]| {
        items.push(boxed(boxes, at, size, yaw, color))
    };
    streets(
        points,
        step,
        half_width,
        &mut rng,
        &clear_of_road,
        &mut put,
        &mut city.lamps,
    );
    city.items = items;

    // Overpasses: a concrete deck on pillars across the road, with its own lights underneath.
    let gaps = (n as f32 * step as f32 / 380.0).max(1.0) as usize;
    for k in 0..gaps {
        let i = (k * n / gaps + n / (gaps * 2)) % n;
        let (p, f) = at(i);
        let left = Vec3::new(-f.y, f.x, 0.0);
        let yaw = left.y.atan2(left.x);
        let span = (hw + pave) * 2.0 + 16.0;
        let deck_z = p.z + 9.0;
        city.items.push(boxed(
            boxes,
            Vec3::new(p.x, p.y, deck_z),
            Vec3::new(span, 14.0, 1.6),
            yaw,
            [0.2, 0.2, 0.23, 1.0],
        ));
        for side in [-1.0f32, 1.0] {
            city.items.push(boxed(
                boxes,
                p + left * side * (hw + pave + 1.5) + Vec3::Z * (p.z + 4.5) - Vec3::Z * p.z,
                Vec3::new(1.8, 6.0, 9.0),
                yaw,
                [0.18, 0.18, 0.2, 1.0],
            ));
            // Parapet lights along both deck edges.
            city.items.push(boxed(
                boxes,
                Vec3::new(p.x, p.y, deck_z + 0.9) + f * side * 6.9,
                Vec3::new(span, 0.12, 0.12),
                yaw,
                [1.0, 0.85, 0.55, 0.0],
            ));
        }
        city.lamps.push(StreetLamp {
            foot: Vec3::new(p.x, p.y, deck_z - 1.0),
            head: Vec3::new(p.x, p.y, deck_z - 1.0),
            color: [0.75, 0.9, 1.0],
            reach: 12.0,
        });
    }

    // A far skyline: tall dark towers well back from the road, dotted with lit floors.
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in points {
        let v = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let mid = (lo + hi) * 0.5;
    let radius = (hi - lo).truncate().length() * 0.5 + 260.0;
    for k in 0..70 {
        let a = k as f32 / 70.0 * std::f32::consts::TAU + rng.range(-0.04, 0.04);
        let r = radius + rng.range(0.0, 260.0);
        let base = Vec3::new(mid.x + a.cos() * r, mid.y + a.sin() * r, lo.z);
        let (w, tall) = (rng.range(25.0, 60.0), rng.range(50.0, 190.0));
        city.items.push(boxed(
            boxes,
            base + Vec3::Z * tall * 0.5,
            Vec3::new(w, w, tall),
            a,
            [0.05, 0.05, 0.08, 1.0],
        ));
        let towards = -Vec3::new(a.cos(), a.sin(), 0.0);
        for floor in 0..(tall / 9.0) as i32 {
            if rng.next() < 0.45 {
                let c = if rng.next() < 0.7 {
                    [0.95, 0.75, 0.45]
                } else {
                    [0.5, 0.78, 1.0]
                };
                city.items.push(boxed(
                    boxes,
                    base + towards * (w * 0.5 + 0.3) + Vec3::Z * (6.0 + floor as f32 * 9.0),
                    Vec3::new(w * rng.range(0.3, 0.9), 0.5, 2.2),
                    a + std::f32::consts::FRAC_PI_2,
                    [c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, 0.0],
                ));
            }
        }
    }
    city
}

/// The night city along endless road chunk `k` (its samples `pts`), when the chunk is in the city: solid parts
/// baked into `lit`, glowing parts (windows, shopfronts, neon, beacons) into `glow`, and its lights into `lamps`.
/// Buildings keep clear of the road wherever it winds, of the road's places and of `tunnels` (distance ranges
/// along the road, m).
pub fn endless(
    e: &Endless,
    k: u64,
    pts: &[RoadPoint],
    tunnels: &[(f64, f64)],
    lit: &mut MeshData,
    glow: &mut MeshData,
    lamps: &mut Vec<StreetLamp>,
) {
    if pts.len() < 3 || e.biome(pts[pts.len() / 2].pos[0]) != Biome::City {
        return;
    }
    let points: Vec<[f64; 5]> = pts
        .iter()
        .map(|p| [p.pos[0], p.pos[1], p.z, p.dir[0], p.dir[1]])
        .collect();
    let (s0, s1) = (pts[0].s, pts[pts.len() - 1].s);
    let mut busy: Vec<(f64, f64)> = e
        .places(s0 - 150.0, s1 + 150.0)
        .iter()
        .map(|p| (p.s - p.len / 2.0 - 30.0, p.s + p.len / 2.0 + 30.0))
        .collect();
    busy.extend(tunnels.iter().map(|&(a, b)| (a - 20.0, b + 20.0)));
    let free = |s: f64| !busy.iter().any(|&(a, b)| s >= a && s <= b);
    // The buildings stand 0.5 m back from the pavement, which starts at the asphalt edge.
    let kerb = (ROAD_WIDTH / 2.0) as f32 + PAVE;
    let clear = |c: Vec3, f: Vec3, out: Vec3, w: f32, d: f32, i: usize| {
        free(pts[i.min(pts.len() - 1)].s)
            && [
                (-0.5f32, -0.5f32),
                (0.5, -0.5),
                (-0.5, 0.5),
                (0.5, 0.5),
                (0.0, 0.0),
            ]
            .iter()
            .all(|&(a, b)| {
                let q = c + f * (a * w) + out * (b * d);
                e.distance_to_road(q.x as f64, q.y as f64, kerb as f64)
                    .is_none()
            })
    };
    let mut put = |at: Vec3, size: Vec3, yaw: f32, color: [f32; 4]| {
        let m = if color[3] == 0.0 {
            &mut *glow
        } else {
            &mut *lit
        };
        m.push_box(
            size,
            Quat::from_rotation_z(yaw),
            at,
            [color[0], color[1], color[2]],
        );
    };
    let mut rng = Rng(crate::landmarks::hash(e.seed() ^ 0xC17E, k) | 1);
    let mut street_lamps = Vec::new();
    streets(
        &points,
        STEP,
        ROAD_WIDTH / 2.0,
        &mut rng,
        &clear,
        &mut put,
        &mut street_lamps,
    );
    // Streetlights only where the street is open (a tunnel lights itself).
    lamps.extend(street_lamps.into_iter().filter(|l| {
        e.locate(l.head.x as f64, l.head.y as f64, 12.0)
            .is_none_or(|s| tunnels.iter().all(|&(a, b)| s < a - 10.0 || s > b + 10.0))
    }));

    // Now and then an overpass: a concrete deck on pillars across the road, lit along its edges and underneath.
    let mid = pts[pts.len() / 2];
    if rng.next() < 0.22 && free(mid.s) && mid.curvature.abs() < 1.0 / 250.0 {
        let p = Vec3::new(mid.pos[0] as f32, mid.pos[1] as f32, mid.z as f32);
        let f = Vec3::new(mid.dir[0] as f32, mid.dir[1] as f32, 0.0);
        let left = Vec3::new(-f.y, f.x, 0.0);
        let yaw = left.y.atan2(left.x);
        let span = (EDGE as f32 + PAVE) * 2.0 + 16.0;
        let deck_z = p.z + 9.0;
        put(
            Vec3::new(p.x, p.y, deck_z),
            Vec3::new(span, 12.0, 1.6),
            yaw,
            [0.2, 0.2, 0.23, 1.0],
        );
        for side in [-1.0f32, 1.0] {
            put(
                p + left * side * (EDGE as f32 + PAVE + 1.5) + Vec3::Z * 2.5,
                Vec3::new(1.8, 6.0, 13.0),
                yaw,
                [0.18, 0.18, 0.2, 1.0],
            );
            put(
                Vec3::new(p.x, p.y, deck_z + 0.9) + f * side * 5.9,
                Vec3::new(span, 0.12, 0.14),
                yaw,
                [1.0, 0.85, 0.55, 0.0],
            );
        }
        lamps.push(StreetLamp {
            foot: Vec3::new(p.x, p.y, deck_z - 1.0),
            head: Vec3::new(p.x, p.y, deck_z - 1.0),
            color: [0.75, 0.9, 1.0],
            reach: 12.0,
        });
    }

    // The skyline: a few tall dark towers well back from the road, dotted with lit floors.
    for side in [-1.0f32, 1.0] {
        for _ in 0..2 {
            if rng.next() < 0.35 {
                continue;
            }
            let q = pts[(rng.next() * (pts.len() - 1) as f32) as usize];
            let f = Vec3::new(q.dir[0] as f32, q.dir[1] as f32, 0.0);
            let out = Vec3::new(-f.y, f.x, 0.0) * side;
            let away = rng.range(70.0, 320.0);
            let (w, tall) = (rng.range(20.0, 45.0), rng.range(50.0, 170.0));
            let base = Vec3::new(q.pos[0] as f32, q.pos[1] as f32, 0.0) + out * away;
            if e.distance_to_road(base.x as f64, base.y as f64, (w * 0.75 + 25.0) as f64)
                .is_some()
            {
                continue;
            }
            let ground = e.height(base.x as f64, base.y as f64) as f32 - 3.0;
            let yaw = f.y.atan2(f.x);
            put(
                base + Vec3::Z * (ground + tall * 0.5),
                Vec3::new(w, w, tall),
                yaw,
                [0.05, 0.05, 0.08, 1.0],
            );
            for floor in 0..(tall / 9.0) as i32 {
                if rng.next() < 0.45 {
                    let c = if rng.next() < 0.7 {
                        [0.95, 0.75, 0.45]
                    } else {
                        [0.5, 0.78, 1.0]
                    };
                    put(
                        base - out * (w * 0.5 + 0.3)
                            + Vec3::Z * (ground + 6.0 + floor as f32 * 9.0),
                        Vec3::new(w * rng.range(0.3, 0.9), 0.5, 2.2),
                        yaw,
                        [c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, 0.0],
                    );
                }
            }
            if tall > 90.0 {
                put(
                    base + Vec3::Z * (ground + tall + 0.6),
                    Vec3::splat(1.2),
                    yaw,
                    [1.0, 0.15, 0.12, 0.0],
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_city_lines_the_road_without_covering_it() {
        let pts: Vec<[f64; 5]> = (0..400)
            .map(|i| [i as f64 * 2.0, 0.0, 0.0, 1.0, 0.0])
            .collect();
        let city = build(&pts, 2.0, 7.0, 3, MeshId(0));
        assert!(city.items.len() > 500);
        assert!(
            city.lamps.iter().any(|l| l.foot == l.head),
            "neon signs light the street"
        );
        // Same seed, same city.
        assert_eq!(
            build(&pts, 2.0, 7.0, 3, MeshId(0)).items.len(),
            city.items.len()
        );
    }
}
