//! Roadside life in the open world ([`apex_spec::endless::Life`]): small scenes every few hundred metres of the
//! country roads, mostly with a light of their own so the night road is never bare. Built from the scene alone, so
//! the same road always shows the same life. Scenery only, beyond the verges.

use apex_spec::endless::{Endless, Life, LifeScene};
use glam::{Quat, Vec3};

use crate::landmarks::{Kit, DARK, STONE, WHITE};
use crate::mesh::MeshData;
use crate::props::Prop;
use crate::street::{StreetLamp, LAMP_REACH, SODIUM};

const WINDOW: [f32; 3] = [1.4, 0.95, 0.5];
const FIRE: [f32; 3] = [1.6, 0.6, 0.15];
const AMBER: [f32; 3] = [1.6, 0.8, 0.1];
const COATS: [[f32; 3]; 5] = [
    [0.7, 0.2, 0.15],
    [0.2, 0.3, 0.6],
    [0.8, 0.7, 0.3],
    [0.25, 0.45, 0.3],
    [0.85, 0.85, 0.8],
];

/// What a roadside scene is made of: lit and glowing meshes, and its lamps.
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

/// The scene's frame: x along the road, y away from it (towards the scene's side), z up, origin on the ground at
/// the scene's middle.
struct Frame<'a> {
    e: &'a Endless,
    origin: Vec3,
    yaw: Quat,
}

impl Frame<'_> {
    fn world(&self, p: Vec3) -> Vec3 {
        self.origin + self.yaw * p
    }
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

/// A standing person, about 1.75 m.
fn person(k: &mut Kit, x: f32, y: f32, z: f32, coat: [f32; 3]) {
    k.block([0.25, 0.4, 0.85], [x, y, z], [0.15, 0.15, 0.2]);
    k.block([0.3, 0.5, 0.65], [x, y, z + 0.85], coat);
    k.block([0.22, 0.22, 0.25], [x, y, z + 1.5], [0.75, 0.55, 0.42]);
}

/// A cow (or a sheep, `small`), facing along `turn`.
fn beast(k: &mut Kit, x: f32, y: f32, z: f32, turn: f32, small: bool, col: [f32; 3]) {
    let s = if small { 0.6 } else { 1.0 };
    let (c, sn) = (turn.cos(), turn.sin());
    let at = |a: f32, b: f32| [x + (a * c - b * sn) * s, y + (a * sn + b * c) * s];
    let body = at(0.0, 0.0);
    k.piece(
        Vec3::new(2.0, 0.9, 0.9) * s,
        Vec3::new(body[0], body[1], z + 1.15 * s),
        Quat::from_rotation_z(turn),
        col,
    );
    let head = at(1.2, 0.0);
    k.piece(
        Vec3::new(0.6, 0.5, 0.5) * s,
        Vec3::new(head[0], head[1], z + 1.35 * s),
        Quat::from_rotation_z(turn),
        col.map(|v| v * 0.8),
    );
    for (a, b) in [(0.7, 0.3), (0.7, -0.3), (-0.7, 0.3), (-0.7, -0.3)] {
        let l = at(a, b);
        k.block([0.18 * s, 0.18 * s, 0.75 * s], [l[0], l[1], z], DARK);
    }
}

/// Build roadside scene `s`.
pub fn scene(e: &Endless, s: &LifeScene) -> Built {
    let p = s.at;
    let l = [-p.dir[1], p.dir[0]];
    let side = s.side as f32;
    let mid = [
        p.pos[0] + l[0] * s.side * s.out,
        p.pos[1] + l[1] * s.side * s.out,
    ];
    // y points away from the road on the scene's side.
    let heading = (p.dir[1] as f32).atan2(p.dir[0] as f32);
    let yaw = if side > 0.0 {
        Quat::from_rotation_z(heading)
    } else {
        Quat::from_rotation_z(heading + std::f32::consts::PI)
    };
    let gz = e.height(mid[0], mid[1]) as f32;
    let f = Frame {
        e,
        origin: Vec3::new(mid[0] as f32, mid[1] as f32, gz),
        yaw,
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
        let lamps = &mut out.lamps;
        // Heights of a few points of the frame, sunk a little so nothing floats on a slope.
        let z = |x: f32, y: f32| f.ground(x, y) - 0.15;
        // The road's edge is `out` m back towards -y.
        let road = -(s.out as f32) + 4.5;
        let coat = |i: u64| COATS[(mix(h, i) % 5) as usize];
        let cars = [Prop::CarSedan, Prop::CarHatch, Prop::CarWagon, Prop::CarSuv];
        let car = |i: u64| cars[(mix(h, i + 50) % 4) as usize];
        match s.kind {
            Life::Farm => {
                let pick = if h & 1 == 0 {
                    Prop::Farmhouse
                } else {
                    Prop::FarmhouseBlue
                };
                k.prop(pick, [0.0, 4.0, z(0.0, 4.0)], 0.0, 1.0);
                let sz = pick.size();
                for i in 0..3 {
                    let x = -sz.x * 0.3 + i as f32 * sz.x * 0.3;
                    g.block(
                        [1.0, 0.1, 0.8],
                        [x, 4.0 - sz.y * 0.5 - 0.05, z(0.0, 4.0) + 1.1],
                        WINDOW,
                    );
                }
                k.prop(
                    car(1),
                    [sz.x * 0.5 + 4.0, -2.0, z(sz.x * 0.5 + 4.0, -2.0)],
                    0.4,
                    1.0,
                );
                k.block(
                    [0.15, 0.15, 3.2],
                    [-sz.x * 0.5 - 1.5, -2.0, z(-sz.x * 0.5 - 1.5, -2.0)],
                    DARK,
                );
                g.block(
                    [0.4, 0.4, 0.3],
                    [-sz.x * 0.5 - 1.5, -2.0, z(-sz.x * 0.5 - 1.5, -2.0) + 3.1],
                    WINDOW,
                );
                lamps.push(f.lamp(
                    Vec3::new(-sz.x * 0.5 - 1.5, -2.0, 3.2 + z(0.0, -2.0)),
                    SODIUM,
                    LAMP_REACH,
                ));
                // A fence along the road side of the yard.
                for i in 0..10 {
                    let x = -14.0 + i as f32 * 3.2;
                    k.block(
                        [0.15, 0.15, 1.1],
                        [x, road + 6.0, z(x, road + 6.0)],
                        [0.4, 0.3, 0.2],
                    );
                }
                k.block(
                    [29.0, 0.1, 0.12],
                    [0.6, road + 6.0, z(0.0, road + 6.0) + 0.9],
                    [0.4, 0.3, 0.2],
                );
            }
            Life::Herd => {
                let sheep = h & 3 == 0;
                let n = 5 + (h % 5) as u64;
                for i in 0..n {
                    let (x, y) = ((unit(h, i) - 0.5) * 34.0, (unit(h, i + 20) - 0.3) * 18.0);
                    let col = if sheep {
                        [0.85, 0.84, 0.8]
                    } else if mix(h, i) & 1 == 0 {
                        [0.12, 0.1, 0.1]
                    } else {
                        [0.55, 0.35, 0.2]
                    };
                    beast(&mut k, x, y, z(x, y), unit(h, i + 40) * 6.3, sheep, col);
                }
                for i in 0..14 {
                    let x = -21.0 + i as f32 * 3.2;
                    k.block(
                        [0.15, 0.15, 1.1],
                        [x, road + 8.0, z(x, road + 8.0)],
                        [0.4, 0.3, 0.2],
                    );
                }
                k.block(
                    [42.0, 0.1, 0.12],
                    [0.0, road + 8.0, z(0.0, road + 8.0) + 0.9],
                    [0.4, 0.3, 0.2],
                );
                k.block(
                    [0.15, 0.15, 4.0],
                    [22.0, road + 8.0, z(22.0, road + 8.0)],
                    DARK,
                );
                g.block(
                    [0.4, 0.4, 0.3],
                    [22.0, road + 8.0, z(22.0, road + 8.0) + 3.9],
                    WINDOW,
                );
                lamps.push(f.lamp(
                    Vec3::new(22.0, road + 8.0, z(22.0, road + 8.0) + 4.0),
                    SODIUM,
                    LAMP_REACH * 2.2,
                ));
            }
            Life::Camp => {
                for (i, (x, y)) in [(-4.0f32, 2.0f32), (3.0, 4.0)].into_iter().enumerate() {
                    let col = [[0.7, 0.3, 0.15], [0.25, 0.5, 0.35]][i];
                    k.spire(4, [3.0, 2.4], 2.2, [x, y, z(x, y)], col);
                    g.block(
                        [0.6, 0.1, 0.8],
                        [x, y - 1.25, z(x, y) + 0.1],
                        [0.9, 0.6, 0.3],
                    );
                }
                g.block([0.7, 0.7, 0.5], [0.0, -1.5, z(0.0, -1.5)], FIRE);
                g.block(
                    [0.35, 0.35, 0.5],
                    [0.1, -1.4, z(0.0, -1.5) + 0.5],
                    [1.7, 1.0, 0.3],
                );
                for (x, y) in [(-1.2f32, -2.4f32), (1.3, -2.2)] {
                    k.block([0.5, 0.5, 0.45], [x, y, z(x, y)], [0.35, 0.25, 0.15]);
                }
                person(&mut k, -1.4, -0.6, z(-1.4, -0.6), coat(3));
                k.prop(car(2), [8.0, -1.0, z(8.0, -1.0)], 1.2, 1.0);
                lamps.push(f.lamp(
                    Vec3::new(0.0, -1.5, 1.2 + z(0.0, -1.5)),
                    [1.0, 0.5, 0.2],
                    LAMP_REACH * 1.1,
                ));
            }
            Life::FruitStall => {
                let zz = z(0.0, 0.0);
                k.block([4.0, 2.0, 1.0], [0.0, 0.0, zz], [0.45, 0.32, 0.2]);
                for i in 0..4 {
                    let col = [
                        [0.9, 0.5, 0.1],
                        [0.8, 0.15, 0.1],
                        [0.5, 0.75, 0.2],
                        [0.95, 0.85, 0.2],
                    ][i];
                    k.block([0.85, 1.6, 0.3], [-1.5 + i as f32, 0.0, zz + 1.0], col);
                }
                for c in [-1.9f32, 1.9] {
                    k.block([0.12, 0.12, 2.5], [c, 0.9, zz], DARK);
                    k.block([0.12, 0.12, 2.5], [c, -0.9, zz], DARK);
                }
                k.block([4.6, 2.6, 0.2], [0.0, 0.0, zz + 2.5], [0.8, 0.25, 0.2]);
                g.block([0.4, 0.4, 0.35], [0.0, -0.8, zz + 2.1], WINDOW);
                person(&mut k, 0.5, 1.6, z(0.5, 1.6), coat(1));
                lamps.push(f.lamp(
                    Vec3::new(0.0, -0.8, zz + 2.2),
                    [1.0, 0.75, 0.4],
                    LAMP_REACH * 0.9,
                ));
            }
            Life::BusStop => {
                let zz = z(0.0, 0.5);
                k.block([3.6, 1.4, 0.15], [0.0, 1.0, zz + 2.5], DARK);
                k.block([3.6, 0.1, 2.5], [0.0, 1.7, zz], [0.5, 0.6, 0.65]);
                for c in [-1.75f32, 1.75] {
                    k.block([0.1, 1.4, 2.5], [c, 1.0, zz], [0.5, 0.6, 0.65]);
                }
                k.block([2.4, 0.4, 0.45], [0.0, 1.4, zz], [0.4, 0.3, 0.2]);
                g.block([3.2, 0.1, 0.12], [0.0, 0.4, zz + 2.35], [1.1, 1.1, 1.0]);
                k.block([0.1, 0.1, 2.6], [2.6, 0.0, zz], STONE);
                g.block([0.6, 0.05, 0.6], [2.6, 0.0, zz + 2.6], [0.3, 0.8, 0.4]);
                if h & 1 == 0 {
                    person(&mut k, -0.6, 1.0, zz, coat(2));
                }
                lamps.push(f.lamp(
                    Vec3::new(0.0, 1.0, zz + 2.3),
                    [0.9, 0.95, 1.0],
                    LAMP_REACH * 0.8,
                ));
            }
            Life::Breakdown => {
                let zz = z(0.0, 0.0);
                k.prop(car(4), [0.0, 0.0, zz], 0.08, 1.0);
                let len = car(4).size().x;
                for x in [-len * 0.5, len * 0.5] {
                    for y in [-0.7f32, 0.7] {
                        g.block([0.12, 0.2, 0.12], [x, y, zz + 0.7], AMBER);
                    }
                }
                k.spire(
                    3,
                    [0.7, 0.1],
                    0.6,
                    [-len * 0.5 - 12.0, -2.0, z(-len * 0.5 - 12.0, -2.0)],
                    [0.9, 0.15, 0.1],
                );
                person(&mut k, len * 0.5 + 0.8, 0.6, zz, coat(5));
                lamps.push(f.lamp(
                    Vec3::new(0.0, 0.0, zz + 1.0),
                    [1.0, 0.6, 0.1],
                    LAMP_REACH * 0.6,
                ));
            }
            Life::HayField => {
                for i in 0..7 {
                    let (x, y) = ((unit(h, i) - 0.5) * 36.0, (unit(h, i + 10) - 0.3) * 16.0);
                    let zz = z(x, y);
                    k.piece(
                        Vec3::new(1.6, 1.4, 1.4),
                        Vec3::new(x, y, zz + 0.7),
                        Quat::from_rotation_z(unit(h, i + 30) * 3.0),
                        [0.78, 0.66, 0.35],
                    );
                }
                // A tractor with its work lights on.
                let (x, y) = (10.0f32, 6.0f32);
                let zz = z(x, y);
                k.block([2.8, 1.6, 1.3], [x, y, zz + 0.6], [0.2, 0.5, 0.2]);
                k.block([1.4, 1.5, 1.4], [x - 0.6, y, zz + 1.9], [0.2, 0.5, 0.2]);
                for (a, r) in [(-0.9f32, 0.75f32), (1.0, 0.45)] {
                    for b in [-0.9f32, 0.9] {
                        k.block([r * 2.0, 0.4, r * 2.0], [x + a, y + b, zz], DARK);
                    }
                }
                g.block([0.2, 0.3, 0.2], [x + 1.45, y, zz + 1.6], WINDOW);
                lamps.push(f.lamp(
                    Vec3::new(x + 2.5, y, zz + 2.0),
                    [1.0, 0.95, 0.85],
                    LAMP_REACH,
                ));
            }
            Life::Lookout => {
                let zz = z(0.0, 0.0);
                k.prop(car(6), [0.0, 0.0, zz], std::f32::consts::FRAC_PI_2, 1.0);
                // Its headlights on, out over the view.
                let len = car(6).size().x;
                let from = f.world(Vec3::new(0.0, len * 0.5, zz + 0.7));
                let to = f.world(Vec3::new(0.0, len * 0.5 + 30.0, zz + 0.2));
                let across = f.yaw * Vec3::X;
                let (b, d) = ([0.7, 0.65, 0.5], [0.04, 0.035, 0.06]);
                g.m.quad_colored(
                    [
                        from - across * 0.6,
                        from + across * 0.6,
                        to + across * 5.0,
                        to - across * 5.0,
                    ],
                    [b, b, d, d],
                );
                g.m.quad_colored(
                    [
                        from + across * 0.6,
                        from - across * 0.6,
                        to - across * 5.0,
                        to + across * 5.0,
                    ],
                    [b, b, d, d],
                );
                person(
                    &mut k,
                    1.8,
                    len * 0.5 + 1.0,
                    z(1.8, len * 0.5 + 1.0),
                    coat(7),
                );
                person(
                    &mut k,
                    2.4,
                    len * 0.5 + 1.2,
                    z(2.4, len * 0.5 + 1.2),
                    coat(8),
                );
                lamps.push(f.lamp(
                    Vec3::new(0.0, len * 0.5 + 6.0, zz + 1.0),
                    [0.95, 0.9, 0.8],
                    LAMP_REACH,
                ));
            }
            Life::Shrine => {
                let zz = z(0.0, 0.0);
                k.block([1.6, 1.4, 0.8], [0.0, 0.0, zz], STONE);
                k.block([1.2, 1.0, 1.2], [0.0, 0.0, zz + 0.8], WHITE);
                k.spire(4, [1.8, 1.6], 0.9, [0.0, 0.0, zz + 2.0], [0.7, 0.2, 0.1]);
                g.block([0.5, 0.1, 0.6], [0.0, -0.52, zz + 1.1], WINDOW);
                for i in 0..6 {
                    g.block(
                        [0.08, 0.08, 0.2],
                        [-0.6 + i as f32 * 0.24, -0.9, zz + 0.8],
                        [1.6, 0.9, 0.35],
                    );
                }
                for x in [-2.5f32, 2.5] {
                    k.block([0.1, 0.1, 3.5], [x, 0.5, z(x, 0.5)], DARK);
                }
                for i in 0..8 {
                    let col = [
                        [0.9, 0.2, 0.1],
                        [0.95, 0.8, 0.2],
                        [0.2, 0.5, 0.85],
                        [0.95, 0.95, 0.9],
                    ][i % 4];
                    k.block(
                        [0.5, 0.05, 0.35],
                        [
                            -2.0 + i as f32 * 0.57,
                            0.5,
                            zz + 3.0 - 0.3 * ((i as f32 - 3.5).abs() / 3.5),
                        ],
                        col,
                    );
                }
                lamps.push(f.lamp(
                    Vec3::new(0.0, -1.0, zz + 1.2),
                    [1.0, 0.6, 0.3],
                    LAMP_REACH * 0.8,
                ));
            }
            Life::WindPump => {
                let zz = z(0.0, 0.0);
                k.prop(Prop::Windmill, [0.0, 2.0, zz], unit(h, 3) * 6.0, 1.0);
                k.block([4.0, 1.4, 0.7], [5.0, 0.0, z(5.0, 0.0)], [0.45, 0.47, 0.5]);
                g.block(
                    [3.6, 1.0, 0.05],
                    [5.0, 0.0, z(5.0, 0.0) + 0.68],
                    [0.15, 0.25, 0.4],
                );
                for i in 0..3 {
                    let (x, y) = (-6.0 - i as f32 * 2.5, -1.0 + unit(h, i) * 3.0);
                    beast(
                        &mut k,
                        x,
                        y,
                        z(x, y),
                        0.3 + i as f32,
                        false,
                        [0.55, 0.35, 0.2],
                    );
                }
                k.prop(Prop::Cactus, [9.0, 5.0, z(9.0, 5.0)], 0.0, 1.0);
                k.block([0.15, 0.15, 4.0], [3.0, -2.0, z(3.0, -2.0)], DARK);
                g.block([0.4, 0.4, 0.3], [3.0, -2.0, z(3.0, -2.0) + 3.9], WINDOW);
                lamps.push(f.lamp(
                    Vec3::new(3.0, -2.0, z(3.0, -2.0) + 4.0),
                    SODIUM,
                    LAMP_REACH * 1.8,
                ));
            }
            Life::IceHut => {
                let zz = z(0.0, 0.0);
                k.block([3.2, 2.6, 2.4], [0.0, 0.0, zz], [0.55, 0.25, 0.15]);
                k.spire(4, [3.8, 3.0], 1.2, [0.0, 0.0, zz + 2.4], [0.9, 0.92, 0.96]);
                g.block([0.8, 0.1, 0.7], [0.0, -1.32, zz + 1.2], WINDOW);
                k.block([0.4, 0.4, 0.8], [1.0, 0.5, zz + 3.0], DARK);
                k.block([2.4, 1.0, 0.8], [4.5, -1.0, z(4.5, -1.0)], [0.2, 0.35, 0.7]);
                person(&mut k, -2.2, -1.0, z(-2.2, -1.0), coat(9));
                lamps.push(f.lamp(
                    Vec3::new(0.0, -2.0, zz + 1.6),
                    [1.0, 0.75, 0.45],
                    LAMP_REACH * 0.9,
                ));
            }
        }
    }
    out
}
