//! Engines for the garage: one model per engine type (inline four, transverse turbo four, rotary, flat six,
//! hot-vee V8, V10), where each really sits in its car, and the bonnet or engine cover that opens over it.
//!
//! The engines are built from flat-shaded blocks and prisms, like the bodies' bold panels, so they read well at
//! pixel scale. Upgrade parts (a cone filter for an intake tune, a turbo and its pipes for a turbo kit) are a
//! separate mesh, so the garage can drop them in when they are fitted.

use glam::{Mat4, Quat, Vec3};

use crate::bodies::Detailed;
use crate::car::CarDims;
use crate::mesh::MeshData;

/// Which engine a car has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EngineKind {
    /// Longitudinal inline four (MX-5).
    Inline4,
    /// Transverse turbocharged inline four (hot hatch).
    Inline4Turbo,
    /// Twin-rotor Wankel (RX-8).
    Rotary,
    /// Flat six behind the seats (Cayman GT4).
    Flat6,
    /// Twin-turbo V8, turbos inside the vee (AMG GT).
    V8HotVee,
    /// Naturally aspirated V10 with individual throttle bodies (LFA).
    V10,
}

/// What the engine upgrade fitted shows on the engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EngineDress {
    #[default]
    Stock,
    /// Intake and engine tune: cone filter and a bright intake pipe.
    Tune,
    /// Turbo kit: a turbo (or a bigger one), charge pipes and a blow-off valve.
    Turbo,
}

/// The lid over the engine: which body triangles belong to it and where it hinges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lid {
    /// The lid spans these x values (body frame, m): back edge, front edge.
    pub x: [f32; 2],
    /// Half its width, m.
    pub half_y: f32,
    /// Triangles lower than this are not part of the lid, m.
    pub min_z: f32,
    /// The hinge line (across the car, through this point).
    pub hinge: Vec3,
    /// Opens by lifting its front edge (a bonnet hinged at the windscreen) rather than its back edge.
    pub front_lifts: bool,
    /// How far it opens, radians.
    pub max_angle: f32,
}

impl Lid {
    /// The lid's transform in the body frame when it is `open` (0 shut to 1 fully open).
    pub fn transform(&self, open: f32) -> Mat4 {
        let a = self.max_angle * open.clamp(0.0, 1.0);
        // Lifting the front edge turns the lid about +y by a negative angle (x towards z).
        let rot = Quat::from_rotation_y(if self.front_lifts { -a } else { a });
        Mat4::from_translation(self.hinge)
            * Mat4::from_quat(rot)
            * Mat4::from_translation(-self.hinge)
    }
}

/// Where a car's engine sits and the lid over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bay {
    pub kind: EngineKind,
    /// The engine's transform in the body frame (its own frame: x along the crank, z up, origin under its middle).
    pub place: Mat4,
    pub lid: Lid,
    /// The bay's floor: centre and size, drawn dark under the engine.
    pub floor: (Vec3, Vec3),
}

/// The engine bay for a car, if it has a modelled engine. `glass_x` is where the glass meets the body in
/// front of and behind the cabin (from the body mesh), when known.
pub fn bay(d: &CarDims, glass_x: Option<[f32; 2]>) -> Option<Bay> {
    let ground = -d.cg_height + d.fitted.ride_mm as f32 / 1000.0;
    let front = d.cg_to_front;
    let rear = front - d.wheelbase;
    let nose = front + (d.length - d.wheelbase) * 0.5;
    let tail = nose - d.length;
    let (kind, x, z, transverse) = match (d.detailed, d.style) {
        (Some(Detailed::Roadster), _) => (EngineKind::Inline4, front - 0.28, 0.2, false),
        (Some(Detailed::HotHatch), _) => (EngineKind::Inline4Turbo, front + 0.02, 0.22, true),
        (Some(Detailed::Rotary), _) => (EngineKind::Rotary, front - 0.32, 0.2, false),
        (Some(Detailed::FlatSix), _) => (EngineKind::Flat6, rear + 0.3, 0.2, false),
        (Some(Detailed::V8Gt), _) => (EngineKind::V8HotVee, front - 0.4, 0.2, false),
        (Some(Detailed::V10), _) => (EngineKind::V10, front - 0.42, 0.2, false),
        _ => return None,
    };
    let rot = if transverse {
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
    } else {
        Quat::IDENTITY
    };
    // Drawn a little larger than life so the parts read at pixel scale.
    let place =
        Mat4::from_scale_rotation_translation(Vec3::splat(1.2), rot, Vec3::new(x, 0.0, ground + z));
    let lid = if kind == EngineKind::Flat6 {
        // A rear hatch, glass and all, hinged at the back of the roof.
        let fwd = rear + 1.2;
        Lid {
            x: [tail + 0.15, fwd],
            half_y: d.width * 0.38,
            min_z: ground + d.height * 0.55,
            hinge: Vec3::new(fwd, 0.0, ground + d.height * 0.97),
            front_lifts: false,
            max_angle: 1.05,
        }
    } else {
        // A bonnet hinged at the windscreen, its front edge lifting.
        let back = glass_x.map_or(front - 0.9, |g| g[0] + 0.02);
        Lid {
            x: [back, nose - 0.1],
            half_y: d.width * 0.39,
            min_z: ground + d.height * 0.42,
            hinge: Vec3::new(back, 0.0, ground + d.height * 0.62),
            front_lifts: true,
            max_angle: 1.2,
        }
    };
    let (fx0, fx1) = (lid.x[0].min(lid.x[1]), lid.x[0].max(lid.x[1]));
    let floor = (
        Vec3::new((fx0 + fx1) / 2.0, 0.0, ground + z - 0.02),
        Vec3::new(fx1 - fx0, lid.half_y * 2.0 + 0.1, 0.04),
    );
    Some(Bay {
        kind,
        place,
        lid,
        floor,
    })
}

/// Move the lid's triangles out of `m` into a mesh of their own.
pub fn split_lid(m: &mut MeshData, lid: &Lid, keep: impl Fn([f32; 3]) -> bool) -> MeshData {
    let (x0, x1) = (lid.x[0].min(lid.x[1]), lid.x[0].max(lid.x[1]));
    let mut out = MeshData::default();
    let mut rest = Vec::with_capacity(m.indices.len());
    for t in m.indices.chunks(3) {
        let v = [0, 1, 2].map(|j| m.vertices[t[j] as usize]);
        let c = v.iter().fold(Vec3::ZERO, |a, v| a + Vec3::from(v.pos)) / 3.0;
        let n = (Vec3::from(v[1].pos) - Vec3::from(v[0].pos))
            .cross(Vec3::from(v[2].pos) - Vec3::from(v[0].pos))
            .normalize_or_zero();
        let on = c.x > x0
            && c.x < x1
            && c.y.abs() < lid.half_y
            && c.z > lid.min_z
            && n.z.abs() > 0.45
            && keep(v[0].color);
        if on {
            let base = out.vertices.len() as u32;
            out.vertices.extend_from_slice(&v);
            out.indices.extend([base, base + 1, base + 2]);
        } else {
            rest.extend_from_slice(t);
        }
    }
    m.indices = rest;
    out
}

// Colours. The pixel palette snaps them, so keep them distinct.
const ALLOY: [f32; 3] = [0.6, 0.62, 0.66];
const STEEL: [f32; 3] = [0.38, 0.4, 0.44];
const BLACK: [f32; 3] = [0.08, 0.08, 0.09];
const DARK: [f32; 3] = [0.16, 0.16, 0.18];
const RED: [f32; 3] = [0.78, 0.1, 0.08];
const BRONZE: [f32; 3] = [0.62, 0.42, 0.2];
const GOLD: [f32; 3] = [0.86, 0.68, 0.24];
const CHROME: [f32; 3] = [0.82, 0.84, 0.88];
const BLUE: [f32; 3] = [0.16, 0.36, 0.78];
const CARBON: [f32; 3] = [0.17, 0.17, 0.19];

/// A box from its centre and size.
fn block(m: &mut MeshData, c: Vec3, s: Vec3, col: [f32; 3]) {
    let mut b = MeshData::unit_box();
    for v in &mut b.vertices {
        v.color = col;
    }
    m.append(
        &b,
        Mat4::from_scale_rotation_translation(s, Quat::IDENTITY, c),
    );
}

/// A rotated box.
fn block_r(m: &mut MeshData, c: Vec3, s: Vec3, r: Quat, col: [f32; 3]) {
    let mut b = MeshData::unit_box();
    for v in &mut b.vertices {
        v.color = col;
    }
    m.append(&b, Mat4::from_scale_rotation_translation(s, r, c));
}

/// A flat-sided cylinder from `a` to `b`.
fn pipe(m: &mut MeshData, a: Vec3, b: Vec3, r: f32, sides: u32, col: [f32; 3]) {
    let axis = (b - a).normalize_or(Vec3::X);
    let u = axis.any_orthonormal_vector();
    let w = axis.cross(u);
    let ring = |c: Vec3, k: u32| {
        let t = k as f32 / sides as f32 * std::f32::consts::TAU;
        c + (u * t.cos() + w * t.sin()) * r
    };
    for k in 0..sides {
        m.quad(
            [ring(a, k), ring(a, k + 1), ring(b, k + 1), ring(b, k)],
            col,
        );
    }
    let ca: Vec<Vec3> = (0..sides).map(|k| ring(a, k)).collect();
    for k in 1..sides - 1 {
        let k = k as usize;
        m.tri([ca[0], ca[k + 1], ca[k]], col);
        m.tri([ring(b, 0), ring(b, k as u32), ring(b, k as u32 + 1)], col);
    }
}

/// A bent pipe through several points.
fn hose(m: &mut MeshData, pts: &[Vec3], r: f32, col: [f32; 3]) {
    for p in pts.windows(2) {
        pipe(m, p[0], p[1], r, 6, col);
    }
}

/// A cone filter: a short wide cone on a pipe end, pointing along `dir`.
fn cone_filter(m: &mut MeshData, at: Vec3, dir: Vec3, col: [f32; 3]) {
    let d = dir.normalize();
    pipe(m, at, at + d * 0.05, 0.06, 8, CHROME);
    pipe(m, at + d * 0.05, at + d * 0.17, 0.085, 8, col);
    pipe(m, at + d * 0.17, at + d * 0.19, 0.07, 8, BLACK);
}

/// A turbo: hot snail (exhaust side), cold snail (intake side) and a centre section, axis along y.
fn turbo(m: &mut MeshData, c: Vec3, size: f32) {
    let s = size;
    pipe(
        m,
        c - Vec3::Y * 0.07 * s,
        c - Vec3::Y * 0.01 * s,
        0.075 * s,
        8,
        BRONZE,
    );
    pipe(
        m,
        c - Vec3::Y * 0.01 * s,
        c + Vec3::Y * 0.02 * s,
        0.035 * s,
        6,
        STEEL,
    );
    pipe(
        m,
        c + Vec3::Y * 0.02 * s,
        c + Vec3::Y * 0.08 * s,
        0.07 * s,
        8,
        CHROME,
    );
    pipe(
        m,
        c + Vec3::Y * 0.08 * s,
        c + Vec3::Y * 0.11 * s,
        0.04 * s,
        6,
        STEEL,
    );
}

/// The engine (stock) and its upgrade parts, in the engine's own frame.
pub fn engine_mesh(kind: EngineKind, dress: EngineDress) -> (MeshData, MeshData) {
    let mut m = MeshData::default();
    let mut up = MeshData::default();
    match kind {
        EngineKind::Inline4 | EngineKind::Inline4Turbo => {
            let turbo_stock = kind == EngineKind::Inline4Turbo;
            // Block, head, cam cover, four coil packs, intake runners on the left, exhaust on the right.
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.17),
                Vec3::new(0.46, 0.26, 0.34),
                ALLOY,
            );
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.05),
                Vec3::new(0.44, 0.3, 0.1),
                DARK,
            );
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.38),
                Vec3::new(0.46, 0.22, 0.08),
                STEEL,
            );
            let cover = if turbo_stock { BLACK } else { RED };
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.45),
                Vec3::new(0.44, 0.2, 0.07),
                cover,
            );
            for i in 0..4 {
                let x = -0.165 + i as f32 * 0.11;
                block(
                    &mut m,
                    Vec3::new(x, 0.0, 0.5),
                    Vec3::new(0.05, 0.05, 0.04),
                    BLACK,
                );
                // Runners to the plenum.
                hose(
                    &mut m,
                    &[
                        Vec3::new(x, 0.12, 0.36),
                        Vec3::new(x, 0.22, 0.38),
                        Vec3::new(x, 0.26, 0.3),
                    ],
                    0.025,
                    DARK,
                );
                // Exhaust primaries to the collector.
                hose(
                    &mut m,
                    &[
                        Vec3::new(x, -0.13, 0.3),
                        Vec3::new(x, -0.2, 0.26),
                        Vec3::new(0.0, -0.22, 0.12),
                    ],
                    0.02,
                    BRONZE,
                );
            }
            block(
                &mut m,
                Vec3::new(0.0, 0.29, 0.27),
                Vec3::new(0.42, 0.08, 0.12),
                if turbo_stock { BLACK } else { STEEL },
            );
            // Belt drive at the front.
            pipe(
                &mut m,
                Vec3::new(0.24, 0.05, 0.18),
                Vec3::new(0.27, 0.05, 0.18),
                0.07,
                8,
                BLACK,
            );
            pipe(
                &mut m,
                Vec3::new(0.24, -0.08, 0.32),
                Vec3::new(0.27, -0.08, 0.32),
                0.045,
                8,
                BLACK,
            );
            block(
                &mut m,
                Vec3::new(0.04, 0.0, 0.5),
                Vec3::new(0.04, 0.04, 0.04),
                GOLD,
            ); // oil cap
            if turbo_stock {
                turbo(&mut m, Vec3::new(-0.05, -0.3, 0.18), 1.0);
                hose(
                    &mut m,
                    &[
                        Vec3::new(-0.05, -0.22, 0.25),
                        Vec3::new(0.1, -0.2, 0.42),
                        Vec3::new(0.2, 0.05, 0.45),
                    ],
                    0.035,
                    BLACK,
                );
                block(
                    &mut m,
                    Vec3::new(-0.15, 0.15, 0.46),
                    Vec3::new(0.2, 0.16, 0.12),
                    BLACK,
                ); // airbox
            }
            match dress {
                EngineDress::Stock => {}
                EngineDress::Tune => {
                    hose(
                        &mut up,
                        &[
                            Vec3::new(-0.2, 0.3, 0.27),
                            Vec3::new(-0.3, 0.3, 0.32),
                            Vec3::new(-0.34, 0.2, 0.42),
                        ],
                        0.04,
                        CHROME,
                    );
                    cone_filter(
                        &mut up,
                        Vec3::new(-0.34, 0.2, 0.42),
                        Vec3::new(-0.2, -0.6, 0.5),
                        RED,
                    );
                }
                EngineDress::Turbo => {
                    let s = if turbo_stock { 1.35 } else { 1.0 };
                    turbo(&mut up, Vec3::new(0.05, -0.33, 0.24), s);
                    hose(
                        &mut up,
                        &[
                            Vec3::new(0.05, -0.25, 0.3),
                            Vec3::new(0.25, -0.25, 0.35),
                            Vec3::new(0.32, -0.1, 0.2),
                        ],
                        0.04,
                        if turbo_stock { BLUE } else { CHROME },
                    );
                    hose(
                        &mut up,
                        &[
                            Vec3::new(0.32, 0.2, 0.2),
                            Vec3::new(0.3, 0.3, 0.3),
                            Vec3::new(0.1, 0.32, 0.3),
                        ],
                        0.04,
                        if turbo_stock { BLUE } else { CHROME },
                    );
                    block(
                        &mut up,
                        Vec3::new(0.2, -0.3, 0.36),
                        Vec3::new(0.05, 0.05, 0.06),
                        BLUE,
                    ); // blow-off valve
                    cone_filter(
                        &mut up,
                        Vec3::new(-0.1, -0.33, 0.3),
                        Vec3::new(-0.6, 0.0, 0.5),
                        RED,
                    );
                }
            }
        }
        EngineKind::Rotary => {
            // Two rotor housings side by side along the crank, a tall intake on top, eccentric shaft pulley.
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.17),
                Vec3::new(0.34, 0.34, 0.3),
                ALLOY,
            );
            for x in [-0.08, 0.08] {
                pipe(
                    &mut m,
                    Vec3::new(x - 0.07, 0.0, 0.18),
                    Vec3::new(x + 0.07, 0.0, 0.18),
                    0.19,
                    8,
                    STEEL,
                );
            }
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.18),
                Vec3::new(0.02, 0.4, 0.4),
                ALLOY,
            );
            block(
                &mut m,
                Vec3::new(0.0, 0.05, 0.43),
                Vec3::new(0.34, 0.24, 0.12),
                BLACK,
            );
            block(
                &mut m,
                Vec3::new(0.0, 0.05, 0.5),
                Vec3::new(0.2, 0.12, 0.03),
                RED,
            );
            for x in [-0.1, 0.0, 0.1] {
                hose(
                    &mut m,
                    &[
                        Vec3::new(x, 0.16, 0.38),
                        Vec3::new(x, 0.26, 0.28),
                        Vec3::new(x, 0.22, 0.16),
                    ],
                    0.025,
                    DARK,
                );
            }
            hose(
                &mut m,
                &[
                    Vec3::new(-0.05, -0.2, 0.18),
                    Vec3::new(0.0, -0.26, 0.1),
                    Vec3::new(-0.2, -0.24, 0.05),
                ],
                0.035,
                BRONZE,
            );
            pipe(
                &mut m,
                Vec3::new(0.18, 0.0, 0.18),
                Vec3::new(0.22, 0.0, 0.18),
                0.08,
                8,
                BLACK,
            );
            match dress {
                EngineDress::Stock => {}
                EngineDress::Tune => {
                    hose(
                        &mut up,
                        &[Vec3::new(0.1, 0.12, 0.43), Vec3::new(0.25, 0.15, 0.45)],
                        0.04,
                        CHROME,
                    );
                    cone_filter(
                        &mut up,
                        Vec3::new(0.25, 0.15, 0.45),
                        Vec3::new(1.0, 0.3, 0.1),
                        RED,
                    );
                }
                EngineDress::Turbo => {
                    turbo(&mut up, Vec3::new(0.0, -0.32, 0.22), 1.1);
                    hose(
                        &mut up,
                        &[
                            Vec3::new(0.0, -0.24, 0.3),
                            Vec3::new(0.15, -0.2, 0.45),
                            Vec3::new(0.25, 0.05, 0.45),
                        ],
                        0.04,
                        CHROME,
                    );
                    block(
                        &mut up,
                        Vec3::new(0.15, -0.2, 0.5),
                        Vec3::new(0.05, 0.05, 0.06),
                        BLUE,
                    );
                    cone_filter(
                        &mut up,
                        Vec3::new(-0.06, -0.33, 0.3),
                        Vec3::new(-0.6, -0.2, 0.4),
                        RED,
                    );
                }
            }
        }
        EngineKind::Flat6 => {
            // Flat crankcase with a bank of three cylinders each side, a central intake plenum and fan.
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.2),
                Vec3::new(0.55, 0.32, 0.3),
                ALLOY,
            );
            for side in [-1.0f32, 1.0] {
                block(
                    &mut m,
                    Vec3::new(0.0, side * 0.27, 0.22),
                    Vec3::new(0.5, 0.2, 0.22),
                    STEEL,
                );
                block(
                    &mut m,
                    Vec3::new(0.0, side * 0.39, 0.22),
                    Vec3::new(0.48, 0.06, 0.2),
                    BLACK,
                );
                for i in 0..3 {
                    let x = -0.15 + i as f32 * 0.15;
                    pipe(
                        &mut m,
                        Vec3::new(x, side * 0.15, 0.36),
                        Vec3::new(x, side * 0.06, 0.44),
                        0.025,
                        6,
                        DARK,
                    );
                    hose(
                        &mut m,
                        &[
                            Vec3::new(x, side * 0.38, 0.12),
                            Vec3::new(x, side * 0.36, 0.04),
                            Vec3::new(-0.3, side * 0.2, 0.04),
                        ],
                        0.02,
                        BRONZE,
                    );
                }
            }
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.47),
                Vec3::new(0.46, 0.18, 0.08),
                CHROME,
            );
            block(
                &mut m,
                Vec3::new(-0.05, 0.0, 0.52),
                Vec3::new(0.3, 0.1, 0.03),
                RED,
            );
            pipe(
                &mut m,
                Vec3::new(0.25, 0.0, 0.47),
                Vec3::new(0.35, 0.0, 0.47),
                0.06,
                8,
                BLACK,
            );
            match dress {
                EngineDress::Stock => {}
                EngineDress::Tune => {
                    hose(
                        &mut up,
                        &[Vec3::new(0.3, 0.0, 0.47), Vec3::new(0.38, 0.15, 0.5)],
                        0.045,
                        CHROME,
                    );
                    cone_filter(
                        &mut up,
                        Vec3::new(0.38, 0.15, 0.5),
                        Vec3::new(0.3, 1.0, 0.2),
                        RED,
                    );
                }
                EngineDress::Turbo => {
                    for side in [-1.0f32, 1.0] {
                        turbo(&mut up, Vec3::new(-0.3, side * 0.32, 0.2), 0.9);
                        hose(
                            &mut up,
                            &[
                                Vec3::new(-0.3, side * 0.25, 0.28),
                                Vec3::new(-0.15, side * 0.2, 0.42),
                                Vec3::new(0.0, side * 0.1, 0.5),
                            ],
                            0.035,
                            CHROME,
                        );
                    }
                    block(
                        &mut up,
                        Vec3::new(-0.15, 0.2, 0.47),
                        Vec3::new(0.05, 0.05, 0.06),
                        BLUE,
                    );
                }
            }
        }
        EngineKind::V8HotVee | EngineKind::V10 => {
            let v10 = kind == EngineKind::V10;
            let len = if v10 { 0.62 } else { 0.52 };
            let n = if v10 { 5 } else { 4 };
            block(
                &mut m,
                Vec3::new(0.0, 0.0, 0.15),
                Vec3::new(len, 0.34, 0.3),
                ALLOY,
            );
            for side in [-1.0f32, 1.0] {
                let tilt = Quat::from_rotation_x(side * -0.5);
                block_r(
                    &mut m,
                    Vec3::new(0.0, side * 0.2, 0.36),
                    Vec3::new(len, 0.16, 0.2),
                    tilt,
                    STEEL,
                );
                block_r(
                    &mut m,
                    Vec3::new(0.0, side * 0.25, 0.45),
                    Vec3::new(len - 0.02, 0.12, 0.06),
                    tilt,
                    if v10 { RED } else { CARBON },
                );
                for i in 0..n {
                    let x = -len / 2.0 + 0.07 + i as f32 * (len - 0.14) / (n - 1) as f32;
                    if v10 {
                        // Individual throttle bodies and trumpets in the vee.
                        pipe(
                            &mut m,
                            Vec3::new(x, side * 0.08, 0.36),
                            Vec3::new(x, side * 0.05, 0.5),
                            0.028,
                            6,
                            CHROME,
                        );
                    } else {
                        // Exhausts on the inside of the vee (hot vee).
                        hose(
                            &mut m,
                            &[
                                Vec3::new(x, side * 0.1, 0.38),
                                Vec3::new(x, side * 0.05, 0.32),
                                Vec3::new(0.0, side * 0.06, 0.3),
                            ],
                            0.02,
                            BRONZE,
                        );
                    }
                    // Coil packs along each cam cover.
                    block_r(
                        &mut m,
                        Vec3::new(x, side * 0.27, 0.5),
                        Vec3::new(0.04, 0.04, 0.04),
                        tilt,
                        BLACK,
                    );
                }
            }
            if v10 {
                block(
                    &mut m,
                    Vec3::new(0.0, 0.0, 0.53),
                    Vec3::new(len - 0.04, 0.2, 0.04),
                    CARBON,
                );
                block(
                    &mut m,
                    Vec3::new(0.0, 0.0, 0.56),
                    Vec3::new(0.3, 0.06, 0.02),
                    RED,
                );
            } else {
                // Twin turbos inside the vee and the intake plenums outside.
                for side in [-1.0f32, 1.0] {
                    turbo(&mut m, Vec3::new(-0.05 + side * 0.12, 0.0, 0.4), 0.8);
                    block(
                        &mut m,
                        Vec3::new(0.0, side * 0.38, 0.38),
                        Vec3::new(len - 0.06, 0.08, 0.14),
                        BLACK,
                    );
                }
                block(
                    &mut m,
                    Vec3::new(0.0, 0.0, 0.5),
                    Vec3::new(0.2, 0.1, 0.02),
                    RED,
                );
            }
            pipe(
                &mut m,
                Vec3::new(len / 2.0, 0.0, 0.2),
                Vec3::new(len / 2.0 + 0.04, 0.0, 0.2),
                0.08,
                8,
                BLACK,
            );
            match dress {
                EngineDress::Stock => {}
                EngineDress::Tune => {
                    for side in [-1.0f32, 1.0] {
                        hose(
                            &mut up,
                            &[
                                Vec3::new(len / 2.0 - 0.05, side * 0.38, 0.4),
                                Vec3::new(len / 2.0 + 0.08, side * 0.38, 0.46),
                            ],
                            0.04,
                            CHROME,
                        );
                        cone_filter(
                            &mut up,
                            Vec3::new(len / 2.0 + 0.08, side * 0.38, 0.46),
                            Vec3::new(1.0, side * 0.3, 0.2),
                            RED,
                        );
                    }
                }
                EngineDress::Turbo => {
                    for side in [-1.0f32, 1.0] {
                        if v10 {
                            turbo(&mut up, Vec3::new(-len / 2.0, side * 0.4, 0.2), 1.0);
                            hose(
                                &mut up,
                                &[
                                    Vec3::new(-len / 2.0, side * 0.36, 0.28),
                                    Vec3::new(0.0, side * 0.3, 0.55),
                                    Vec3::new(0.0, side * 0.08, 0.55),
                                ],
                                0.04,
                                CHROME,
                            );
                        } else {
                            // Bigger turbos: blue charge hoses out of the vee to the intercoolers.
                            turbo(&mut up, Vec3::new(0.12, side * 0.06, 0.46), 0.95);
                            hose(
                                &mut up,
                                &[
                                    Vec3::new(0.1, side * 0.1, 0.5),
                                    Vec3::new(len / 2.0, side * 0.3, 0.5),
                                    Vec3::new(len / 2.0 + 0.05, side * 0.38, 0.4),
                                ],
                                0.04,
                                BLUE,
                            );
                        }
                        block(
                            &mut up,
                            Vec3::new(0.15, side * 0.3, 0.55),
                            Vec3::new(0.05, 0.05, 0.06),
                            BLUE,
                        );
                    }
                }
            }
        }
    }
    (m, up)
}

/// What a car's fitted engine upgrade shows, from the vehicle's looks.
pub fn dress_of(spec: &apex_spec::Vehicle) -> EngineDress {
    let has = |p: &str| spec.looks.iter().any(|l| l.pieces.iter().any(|q| q == p));
    if has("intercooler") {
        EngineDress::Turbo
    } else if has("intake-ducts") {
        EngineDress::Tune
    } else {
        EngineDress::Stock
    }
}
