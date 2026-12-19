//! The postcard places of the open world ([`apex_spec::endless::Postcard`]): one-of-a-kind set pieces on or over
//! the road, about one every two minutes of driving, so the island keeps showing you something new. Built from the
//! spot alone, so the same road always shows the same postcard. Scenery only: anything over the road clears it by
//! 6 m or more and stands its legs beyond the verges.

use apex_spec::endless::{Endless, Postcard, Spot};
use glam::{Quat, Vec3};

use crate::landmarks::{Kit, DARK, STONE, WHITE};
use crate::mesh::MeshData;
use crate::props::Prop;
use crate::street::{StreetLamp, LAMP_REACH, SODIUM};

const RED_ROCK: [f32; 3] = [0.66, 0.34, 0.19];
const VERMILION: [f32; 3] = [0.78, 0.16, 0.08];
const WARM: [f32; 3] = [1.4, 0.95, 0.45];
const LAVA: [f32; 3] = [1.3, 0.42, 0.08];
const BULBS: [[f32; 3]; 4] = [
    [1.4, 0.95, 0.45],
    [1.3, 0.45, 0.3],
    [0.55, 1.0, 0.6],
    [0.6, 0.8, 1.5],
];

/// What a postcard place is made of: lit and glowing meshes, and its lamps.
#[derive(Default)]
pub struct Built {
    pub lit: MeshData,
    pub glow: MeshData,
    pub lamps: Vec<StreetLamp>,
}

fn mix(h: u64, k: u64) -> u64 {
    let mut x = h ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ (x >> 29)
}

fn unit(h: u64, k: u64) -> f32 {
    (mix(h, k) >> 40) as f32 / (1u64 << 24) as f32
}

/// The frame of a spot: x along the road, y to its left, z up, origin on the road's centre.
struct Frame<'a> {
    e: &'a Endless,
    origin: Vec3,
    yaw: Quat,
}

impl Frame<'_> {
    fn world(&self, p: Vec3) -> Vec3 {
        self.origin + self.yaw * p
    }
    /// The ground's height under a point of the frame, relative to the road's centre.
    fn ground(&self, x: f32, y: f32) -> f32 {
        let w = self.world(Vec3::new(x, y, 0.0));
        self.e.height(w.x as f64, w.y as f64) as f32 - self.origin.z
    }
    fn lamp(&self, head: Vec3, color: [f32; 3], reach: f32) -> StreetLamp {
        let h = self.world(head);
        StreetLamp {
            foot: Vec3::new(h.x, h.y, self.origin.z + self.ground(head.x, head.y)),
            head: h,
            color,
            reach,
        }
    }
}

/// Build postcard `s`.
pub fn postcard(e: &Endless, s: &Spot) -> Built {
    let p = s.at;
    let f = Frame {
        e,
        origin: Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32),
        yaw: Quat::from_rotation_z((p.dir[1] as f32).atan2(p.dir[0] as f32)),
    };
    let h = mix(s.key.0 as u64, s.key.1 as u64);
    let mut out = Built::default();
    {
        let mut k = Kit {
            m: &mut out.lit,
            origin: f.origin,
            yaw: f.yaw,
            cube: MeshData::unit_box(),
        };
        let mut g = Kit {
            m: &mut out.glow,
            origin: f.origin,
            yaw: f.yaw,
            cube: MeshData::unit_box(),
        };
        let side = s.side as f32;
        let out_m = s.out as f32;
        let lamps = &mut out.lamps;
        match s.kind {
            Postcard::Lighthouse => lighthouse(&f, &mut k, &mut g, lamps, side, out_m),
            Postcard::RockArch => rock_arch(&f, &mut k, h),
            Postcard::Lanterns => lanterns(&f, &mut k, &mut g, lamps, side, h),
            Postcard::LavaBridge => lava_bridge(&f, &mut k, &mut g, lamps),
            Postcard::Gates => gates(&f, &mut k, &mut g, lamps),
            Postcard::Canopy => canopy(&f, &mut k, &mut g, h),
            Postcard::SnowShed => snow_shed(&f, &mut k, &mut g, lamps, side),
            Postcard::Diner => diner(&f, &mut k, &mut g, lamps, side, out_m, h),
            Postcard::Turbines => turbines(&f, &mut k, &mut g, side, out_m, h),
            Postcard::Aqueduct => aqueduct(&f, &mut k),
            Postcard::NeonGate => neon_gate(&f, &mut k, &mut g, lamps, h),
        }
    }
    out
}

fn lighthouse(
    f: &Frame,
    k: &mut Kit,
    g: &mut Kit,
    lamps: &mut Vec<StreetLamp>,
    side: f32,
    out: f32,
) {
    let (x, y) = (0.0f32, side * out);
    let z0 = f.ground(x, y) - 1.0;
    let rings = 14;
    for r in 0..rings {
        let t = r as f32 / rings as f32;
        let w = 4.6 - 1.8 * t;
        let col = if (r / 2) % 2 == 0 {
            WHITE
        } else {
            [0.72, 0.12, 0.1]
        };
        k.block([w, w, 2.05], [x, y, z0 + r as f32 * 2.0], col);
    }
    let top = z0 + rings as f32 * 2.0;
    k.block([4.4, 4.4, 0.4], [x, y, top], DARK);
    g.block([2.4, 2.4, 2.6], [x, y, top + 0.4], [1.6, 1.35, 0.8]);
    k.block([2.9, 2.9, 0.9], [x, y, top + 3.0], DARK);
    // The keeper's cottage, lit, at the tower's foot.
    let cz = f.ground(x - 12.0, y - side * 4.0) - 0.5;
    k.block([8.0, 5.0, 3.6], [x - 12.0, y - side * 4.0, cz], WHITE);
    k.block(
        [8.6, 5.6, 0.6],
        [x - 12.0, y - side * 4.0, cz + 3.6],
        [0.3, 0.22, 0.2],
    );
    g.block([1.0, 5.2, 0.8], [x - 10.0, y - side * 4.0, cz + 1.4], WARM);
    let head = Vec3::new(x, y, top + 1.7);
    lamps.push(f.lamp(head, [1.0, 0.85, 0.55], LAMP_REACH * 2.5));
    // The beam: a long wedge out to sea (away from the road), fading.
    let o = f.world(head);
    let dir = (f.yaw * Vec3::new(0.35, side, -0.03)).normalize();
    let across = dir.cross(Vec3::Z).normalize();
    let far = o + dir * 300.0;
    let (bright, dim) = ([0.8, 0.68, 0.44], [0.04, 0.035, 0.08]);
    for up in [across, Vec3::Z] {
        for flip in [1.0f32, -1.0] {
            let u = up * flip;
            g.m.quad_colored(
                [o - u * 0.9, o + u * 0.9, far + u * 10.0, far - u * 10.0],
                [bright, bright, dim, dim],
            );
        }
    }
}

fn rock_arch(f: &Frame, k: &mut Kit, h: u64) {
    let (r_in, thick) = (14.0f32 + 3.0 * unit(h, 1), 6.0f32);
    let n = 70;
    let lift = 1.15 + 0.2 * unit(h, 2);
    for i in 0..=n {
        let a = std::f32::consts::PI * i as f32 / n as f32;
        let rr = r_in + thick * 0.5 + 1.4 * (a * 5.0).sin();
        let (y, z) = (rr * a.cos(), rr * a.sin() * lift);
        let band = 0.9 + 0.12 * (z * 0.7).sin();
        let deep = 10.0 + 3.0 * (a * 3.0).cos();
        k.block(
            [deep, thick * 0.6, thick * 0.9],
            [0.0, y, z - thick * 0.45],
            RED_ROCK.map(|v| v * band),
        );
    }
    for s in [-1.0f32, 1.0] {
        for j in 0..4 {
            let y = s * (r_in + thick * 0.5 + j as f32 * 2.5);
            let z = f.ground(0.0, y).min(0.0) - 2.0;
            k.block(
                [14.0, thick + 3.0, 8.0 + j as f32 - z],
                [0.0, y, z],
                [0.62, 0.33, 0.18],
            );
        }
    }
}

fn lanterns(f: &Frame, k: &mut Kit, g: &mut Kit, lamps: &mut Vec<StreetLamp>, side: f32, h: u64) {
    for (n, x) in (-5..=5).map(|i| i as f32 * 14.0).enumerate() {
        for y in [-7.5f32, 7.5] {
            let z = f.ground(x, y);
            k.block(
                [0.2, 0.2, 6.6 - z.min(0.0)],
                [x, y, z.min(0.0)],
                [0.25, 0.2, 0.15],
            );
        }
        for b in 0..=14 {
            let t = b as f32 / 14.0;
            let z = 6.4 - 1.4 * 4.0 * t * (1.0 - t);
            g.block(
                [0.32, 0.32, 0.32],
                [x, -7.5 + 15.0 * t, z],
                BULBS[(b + n) % 4],
            );
        }
    }
    for x in [-50.0f32, 0.0, 50.0] {
        lamps.push(f.lamp(Vec3::new(x, 0.0, 6.0), [1.0, 0.75, 0.45], LAMP_REACH * 1.6));
    }
    // Market stalls: striped roofs over lit counters.
    for (i, x) in [-55.0f32, -30.0, -5.0, 25.0, 50.0].into_iter().enumerate() {
        let y = side * 14.0;
        let z = f.ground(x, y) - 0.3;
        let roof = BULBS[(i + h as usize) % 4].map(|v| (v * 0.45).min(0.9));
        k.block([6.0, 4.0, 1.1], [x, y, z], [0.42, 0.3, 0.2]);
        for c in [-2.8f32, 2.8] {
            k.block([0.15, 0.15, 2.6], [x + c, y - side * 1.8, z], DARK);
        }
        k.block([6.6, 4.6, 0.3], [x, y, z + 2.6], roof);
        g.block([5.4, 0.3, 0.3], [x, y - side * 2.1, z + 2.3], BULBS[i % 4]);
    }
    // The big wheel in the field beyond.
    let (cx, cy) = (20.0f32, side * 48.0);
    let gz = f.ground(cx, cy);
    let (rad, hub) = (15.0f32, gz + 18.0);
    for leg in [-1.0f32, 1.0] {
        for s in [-1.0f32, 1.0] {
            for n in 0..8 {
                let t = n as f32 / 8.0;
                k.block(
                    [0.5, 0.5, 2.6],
                    [
                        cx + leg * 7.0 * (1.0 - t),
                        cy + s * 2.0,
                        gz + (hub - gz) * t - 1.3,
                    ],
                    [0.5, 0.52, 0.55],
                );
            }
        }
    }
    let segs = 40;
    for i in 0..segs {
        let a = i as f32 / segs as f32 * std::f32::consts::TAU;
        let (x, z) = (cx + rad * a.cos(), hub + rad * a.sin());
        let col = if i % 2 == 0 {
            [1.5, 0.4, 0.6]
        } else {
            [0.5, 0.9, 1.5]
        };
        g.block([0.9, 0.35, 0.9], [x, cy, z - 0.45], col);
        if i % 5 == 0 {
            for n in 1..8 {
                let t = n as f32 / 8.0;
                k.block(
                    [0.35, 0.35, 0.35],
                    [cx + rad * t * a.cos(), cy, hub + rad * t * a.sin()],
                    [0.6, 0.62, 0.65],
                );
            }
            g.block([1.4, 1.2, 1.4], [x, cy, z - 2.3], [1.3, 1.0, 0.55]);
        }
    }
    g.block([1.2, 1.2, 1.2], [cx, cy, hub - 0.6], [1.6, 1.4, 1.0]);
    lamps.push(f.lamp(Vec3::new(cx, cy, hub), [1.0, 0.55, 0.7], LAMP_REACH * 3.0));
}

fn lava_bridge(f: &Frame, k: &mut Kit, g: &mut Kit, lamps: &mut Vec<StreetLamp>) {
    // The river: a wandering glowing ribbon across the plain, passing under the road at x = 0.
    let wob = |y: f32| {
        14.0 * (y / 70.0).sin() * (y.abs() / 40.0).min(1.0)
            + 6.0 * (y / 23.0).sin() * (y.abs() / 40.0).min(1.0)
    };
    let mut y = -320.0f32;
    while y < 320.0 {
        let y1 = y + 3.0;
        if y.abs() > 7.0 && y1.abs() > 7.0 {
            let w = 4.0 + 1.5 * (y / 41.0).sin();
            for (a, b, glow) in [(-w, w, 1.0f32), (-w * 1.8, -w, 0.35), (w, w * 1.8, 0.35)] {
                let pt = |x: f32, yy: f32| f.world(Vec3::new(x, yy, f.ground(x, yy) + 0.2));
                let c = LAVA.map(|v| v * glow * (0.8 + 0.3 * (y * 0.37).sin()));
                g.m.quad(
                    [
                        pt(wob(y) + a, y),
                        pt(wob(y) + b, y),
                        pt(wob(y1) + b, y1),
                        pt(wob(y1) + a, y1),
                    ],
                    c,
                );
            }
        }
        y = y1;
    }
    g.block([8.0, 12.0, 0.2], [0.0, 0.0, -6.0], LAVA);
    let mut x = -22.0f32;
    while x <= 22.0 {
        for s in [-1.0f32, 1.0] {
            k.block([2.1, 0.7, 1.0], [x, s * 5.6, 0.0], [0.2, 0.19, 0.19]);
            k.block([2.1, 0.8, 7.0], [x, s * 5.6, -7.0], [0.16, 0.15, 0.15]);
        }
        x += 2.0;
    }
    for x in [-24.0f32, 24.0] {
        lamps.push(f.lamp(Vec3::new(x, 6.0, 5.0), SODIUM, LAMP_REACH));
        k.block([0.25, 0.25, 5.0], [x, 6.0, 0.0], DARK);
        g.block([0.6, 0.6, 0.4], [x, 6.0, 4.8], SODIUM.map(|v| v * 1.4));
    }
}

fn gates(f: &Frame, k: &mut Kit, g: &mut Kit, lamps: &mut Vec<StreetLamp>) {
    for i in 0..15 {
        let x = -63.0 + i as f32 * 9.0;
        for y in [-6.6f32, 6.6] {
            let z = f.ground(x, y).min(0.0) - 0.5;
            k.block([0.9, 0.9, 8.6 - z], [x, y, z], VERMILION);
            k.block([1.3, 1.3, 0.8], [x, y, z], DARK);
            g.block([0.5, 0.5, 0.7], [x - 0.8, y, 2.4], WARM);
        }
        k.block([1.2, 17.0, 0.8], [x, 0.0, 8.1], DARK);
        k.block([1.0, 15.6, 0.6], [x, 0.0, 6.8], VERMILION);
        if i % 4 == 1 {
            lamps.push(f.lamp(Vec3::new(x, 0.0, 6.0), [1.0, 0.6, 0.35], LAMP_REACH * 1.2));
        }
    }
}

fn canopy(f: &Frame, k: &mut Kit, g: &mut Kit, h: u64) {
    const BARK: [f32; 3] = [0.28, 0.19, 0.12];
    const LEAF: [f32; 3] = [0.1, 0.26, 0.11];
    for i in 0..16 {
        let x = -90.0 + i as f32 * 12.0 + 3.0 * unit(h, i);
        for (n, y) in [-9.5f32, 9.5].into_iter().enumerate() {
            let s = y.signum();
            let z = f.ground(x, y).min(0.0) - 1.0;
            let tall = 15.0 + 5.0 * unit(h, i * 2 + n as u64 + 40);
            k.block([1.6, 1.6, 6.0], [x, y, z], BARK);
            let big = Prop::BroadleafLarge.size().z.max(1.0);
            k.prop(
                Prop::BroadleafLarge,
                [x, y - s * 1.5, z + 1.0],
                unit(h, i + 70) * 6.0,
                tall / big,
            );
            k.block([1.0, 5.0, 1.0], [x, y - s * 3.0, tall * 0.65], BARK);
            k.block([8.0, 9.0, 3.5], [x + 1.0, y - s * 6.0, tall * 0.7], LEAF);
        }
        // Fireflies in the dark between the trunks.
        for j in 0..3 {
            let y = (unit(h, i * 9 + j + 100) - 0.5) * 40.0;
            if y.abs() < 6.0 {
                continue;
            }
            let z = f.ground(x, y) + 0.8 + 2.0 * unit(h, i * 9 + j + 200);
            g.block([0.15, 0.15, 0.15], [x + 4.0, y, z], [0.9, 1.4, 0.5]);
        }
    }
}

fn snow_shed(f: &Frame, k: &mut Kit, g: &mut Kit, lamps: &mut Vec<StreetLamp>, side: f32) {
    const CONCRETE: [f32; 3] = [0.6, 0.6, 0.58];
    let (half, wall) = (70.0f32, side * 7.2);
    k.block([2.0 * half, 15.6, 1.0], [0.0, 0.0, 6.8], CONCRETE);
    k.block(
        [2.0 * half + 1.0, 16.4, 0.9],
        [0.0, 0.0, 7.8],
        [0.9, 0.92, 0.96],
    );
    k.block(
        [2.0 * half, 1.0, 7.4],
        [0.0, wall, -0.6],
        CONCRETE.map(|v| v * 0.85),
    );
    let mut x = -half;
    while x <= half {
        let z = f.ground(x, -wall).min(0.0) - 0.5;
        k.block([0.9, 0.9, 7.3 - z], [x, -wall, z], CONCRETE);
        x += 7.0;
    }
    let mut x = -half + 5.0;
    let mut n = 0;
    while x < half {
        g.block([1.6, 0.3, 0.15], [x, 0.0, 6.6], [1.2, 1.05, 0.8]);
        if n % 3 == 0 {
            lamps.push(f.lamp(Vec3::new(x, 0.0, 6.4), [0.95, 0.9, 0.8], LAMP_REACH));
        }
        n += 1;
        x += 10.0;
    }
}

fn diner(
    f: &Frame,
    k: &mut Kit,
    g: &mut Kit,
    lamps: &mut Vec<StreetLamp>,
    side: f32,
    out: f32,
    h: u64,
) {
    let y = side * out;
    let z = f.ground(0.0, y) - 0.4;
    let wall = [[0.85, 0.78, 0.62], [0.62, 0.8, 0.78], [0.85, 0.6, 0.6]][(h % 3) as usize];
    // The lot, between the road and the diner.
    k.block(
        [34.0, out - 6.0, 0.3],
        [0.0, side * (out * 0.5 + 2.0), z],
        [0.3, 0.3, 0.31],
    );
    k.block([18.0, 8.0, 4.4], [0.0, y + side * 4.0, z], wall);
    k.block(
        [19.0, 9.0, 0.6],
        [0.0, y + side * 4.0, z + 4.4],
        [0.85, 0.85, 0.85],
    );
    g.block([15.0, 0.2, 1.4], [0.0, y - side * 0.05, z + 1.4], WARM);
    g.block(
        [18.6, 0.2, 0.25],
        [0.0, y - side * 0.4, z + 4.5],
        [1.5, 0.35, 0.8],
    );
    // The tall sign: a pole and a two-colour neon board.
    let sx = 13.0;
    k.block([0.5, 0.5, 13.0], [sx, y - side * 2.0, z], DARK);
    k.block(
        [6.0, 0.6, 3.0],
        [sx, y - side * 2.0, z + 12.0],
        [0.1, 0.1, 0.12],
    );
    g.block(
        [5.6, 0.7, 0.3],
        [sx, y - side * 2.0, z + 14.6],
        [0.4, 1.2, 1.5],
    );
    g.block(
        [5.6, 0.7, 0.3],
        [sx, y - side * 2.0, z + 12.1],
        [0.4, 1.2, 1.5],
    );
    g.block(
        [4.4, 0.7, 1.2],
        [sx, y - side * 2.0, z + 12.9],
        [1.5, 0.35, 0.8],
    );
    let cars = [Prop::CarSedan, Prop::CarHatch, Prop::CarWagon];
    for i in 0..3 {
        let x = -10.0 + i as f32 * 6.0;
        k.prop(
            cars[((h >> (i * 4)) % 3) as usize],
            [x, y - side * 6.0, z + 0.3],
            std::f32::consts::FRAC_PI_2,
            1.0,
        );
    }
    lamps.push(f.lamp(
        Vec3::new(0.0, y - side * 3.0, 6.0),
        [1.0, 0.7, 0.5],
        LAMP_REACH * 1.8,
    ));
    lamps.push(f.lamp(
        Vec3::new(sx, y - side * 2.0, 12.0),
        [1.0, 0.4, 0.8],
        LAMP_REACH * 1.5,
    ));
}

fn turbines(f: &Frame, k: &mut Kit, g: &mut Kit, side: f32, out: f32, h: u64) {
    for i in 0..6 {
        let x = -300.0 + i as f32 * 120.0;
        let y = side * (out + 40.0 * unit(h, i));
        let z = f.ground(x, y) - 1.0;
        for (j, w) in [3.2f32, 2.6, 2.0].into_iter().enumerate() {
            k.block([w, w, 22.0], [x, y, z + j as f32 * 22.0], WHITE);
        }
        let top = z + 66.0;
        k.block([6.0, 3.0, 3.0], [x, y, top - 1.5], WHITE);
        g.block([0.8, 0.8, 0.8], [x, y, top + 1.6], [1.6, 0.1, 0.1]);
        let spin = unit(h, i + 30) * std::f32::consts::TAU;
        for b in 0..3 {
            let a = spin + b as f32 * std::f32::consts::TAU / 3.0;
            let mid =
                Vec3::new(x - 3.4, y, top) + Quat::from_rotation_x(a) * Vec3::new(0.0, 0.0, 13.0);
            k.piece(
                Vec3::new(0.5, 1.6, 26.0),
                mid,
                Quat::from_rotation_x(a),
                WHITE,
            );
        }
    }
}

fn aqueduct(f: &Frame, k: &mut Kit) {
    const OLD: [f32; 3] = [0.7, 0.6, 0.45];
    // The channel runs straight across the road, level, high enough to clear it and step over the land.
    let mut deck = 10.0f32;
    let mut y = -150.0f32;
    while y <= 150.0 {
        deck = deck.max(f.ground(0.0, y) + 6.0);
        y += 10.0;
    }
    let deck = deck.min(28.0);
    for i in -12..=12 {
        if i == 0 {
            continue;
        }
        let y = i as f32 * 12.0;
        let z = f.ground(0.0, y) - 1.0;
        if z > deck - 1.0 {
            continue;
        }
        k.block([3.2, 2.6, deck - z], [0.0, y, z], OLD);
        // The arch's shoulders, either side of the pier.
        for s in [-1.0f32, 1.0] {
            k.block(
                [3.2, 3.0, 2.2],
                [0.0, y + s * 2.6, deck - 3.0],
                OLD.map(|v| v * 0.95),
            );
        }
    }
    k.block([3.6, 300.0, 2.4], [0.0, 0.0, deck], OLD);
    k.block([4.0, 300.0, 0.5], [0.0, 0.0, deck + 2.4], STONE);
}

fn neon_gate(f: &Frame, k: &mut Kit, g: &mut Kit, lamps: &mut Vec<StreetLamp>, h: u64) {
    let (a, b) = if h & 1 == 0 {
        ([1.5, 0.3, 0.9], [0.3, 1.1, 1.5])
    } else {
        ([1.5, 0.8, 0.2], [0.8, 0.3, 1.5])
    };
    for y in [-8.5f32, 8.5] {
        let z = f.ground(0.0, y).min(0.0) - 0.5;
        k.block([1.4, 1.4, 11.0 - z], [0.0, y, z], DARK);
        g.block([0.25, 0.25, 10.0], [-0.75, y - y.signum() * 0.75, 0.5], a);
    }
    k.block([1.4, 18.4, 1.6], [0.0, 0.0, 10.4], DARK);
    g.block([0.25, 17.0, 0.25], [-0.75, 0.0, 10.1], a);
    k.block([0.6, 10.0, 2.6], [0.0, 0.0, 12.0], [0.08, 0.08, 0.1]);
    g.block([0.7, 9.0, 0.3], [0.0, 0.0, 12.3], b);
    g.block([0.7, 9.0, 0.3], [0.0, 0.0, 14.0], b);
    for i in 0..6 {
        g.block(
            [0.7, 0.9, 0.9],
            [0.0, -3.75 + i as f32 * 1.5, 12.85],
            if i % 2 == 0 { a } else { b },
        );
    }
    for y in [-7.0f32, 7.0] {
        lamps.push(f.lamp(
            Vec3::new(0.0, y, 9.0),
            [a[0] / 1.5, a[1] / 1.5, a[2] / 1.5],
            LAMP_REACH * 1.5,
        ));
    }
}

/// The start (or finish) gate of a great road ([`apex_spec::endless::GreatRoad`]): two lit posts and a banner
/// over the road, a row of white lights to start, a chequer to finish.
pub fn great_gate(e: &Endless, p: &apex_spec::endless::RoadPoint, finish: bool) -> Built {
    const LIGHT: [f32; 3] = [1.5, 1.45, 1.3];
    const GREEN: [f32; 3] = [0.4, 1.4, 0.6];
    let f = Frame {
        e,
        origin: Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32),
        yaw: Quat::from_rotation_z((p.dir[1] as f32).atan2(p.dir[0] as f32)),
    };
    let mut out = Built::default();
    {
        let mut k = Kit {
            m: &mut out.lit,
            origin: f.origin,
            yaw: f.yaw,
            cube: MeshData::unit_box(),
        };
        let mut g = Kit {
            m: &mut out.glow,
            origin: f.origin,
            yaw: f.yaw,
            cube: MeshData::unit_box(),
        };
        for y in [-8.0f32, 8.0] {
            let z = f.ground(0.0, y).min(0.0) - 0.5;
            k.block([1.0, 1.0, 9.0 - z], [0.0, y, z], DARK);
            g.block(
                [0.2, 0.2, 7.0],
                [-0.55, y, 1.0],
                if finish { LIGHT } else { GREEN },
            );
        }
        k.block([1.2, 17.0, 2.2], [0.0, 0.0, 8.6], DARK);
        for i in 0..16 {
            let y = -7.5 + i as f32;
            if finish {
                for row in 0..2 {
                    if (i + row) % 2 == 0 {
                        g.block([0.15, 0.95, 0.95], [-0.62, y, 8.75 + row as f32], LIGHT);
                    }
                }
            } else if i % 2 == 0 {
                g.block([0.15, 0.6, 0.6], [-0.62, y, 9.4], LIGHT);
            }
        }
    }
    for y in [-6.0f32, 6.0] {
        out.lamps
            .push(f.lamp(Vec3::new(0.0, y, 8.0), [1.0, 0.95, 0.85], LAMP_REACH * 1.3));
    }
    out
}
