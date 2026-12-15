//! Mesh data on the CPU: vertices with position, normal and colour. Kept simple and low-poly on purpose,
//! because the pixel pass is what gives the look.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

/// A rim design: spoke count and shape, sizes as shares of the tyre's diameter, colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rim {
    pub spokes: u32,
    /// Half the angle between the two arms of a split spoke at the rim (0 = single spokes), radians.
    pub split: f32,
    /// Rim diameter over tyre diameter.
    pub rim_share: f32,
    /// Spoke half-width at the hub and at the rim, m on a 1 m wheel.
    pub w_hub: f32,
    pub w_rim: f32,
    /// Hub (centre cap) radius on a 1 m wheel.
    pub hub: f32,
    /// How far the spoke faces sit back from the lip at the hub.
    pub dish: f32,
    pub face: [f32; 3],
    pub pocket: [f32; 3],
    pub lip: [f32; 3],
    pub centre: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    /// Add a flat-shaded quad (corners in counter-clockwise order seen from the front).
    pub fn quad(&mut self, c: [Vec3; 4], color: [f32; 3]) {
        let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
        self.flat(&c, n, color, &[0, 1, 2, 0, 2, 3]);
    }

    /// Add a flat-shaded quad with per-vertex colours (counter-clockwise from the front).
    pub fn quad_colored(&mut self, c: [Vec3; 4], colors: [[f32; 3]; 4]) {
        let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
        let normal = n.to_array();
        let base = self.vertices.len() as u32;
        for (p, color) in c.iter().zip(colors) {
            self.vertices.push(Vertex {
                pos: p.to_array(),
                normal,
                color,
            });
        }
        self.indices
            .extend([0, 1, 2, 0, 2, 3].iter().map(|i| base + i));
    }

    /// Add a smooth-shaded quad: its own normal and colour at each corner (counter-clockwise from the front).
    pub fn quad_smooth(&mut self, c: [Vec3; 4], normals: [[f32; 3]; 4], colors: [[f32; 3]; 4]) {
        let base = self.vertices.len() as u32;
        for k in 0..4 {
            self.vertices.push(Vertex {
                pos: c[k].to_array(),
                normal: normals[k],
                color: colors[k],
            });
        }
        self.indices
            .extend([0, 1, 2, 0, 2, 3].iter().map(|i| base + i));
    }

    /// Add a flat-shaded triangle (counter-clockwise from the front).
    pub fn tri(&mut self, c: [Vec3; 3], color: [f32; 3]) {
        let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
        self.flat(&c, n, color, &[0, 1, 2]);
    }

    /// Add a flat-shaded triangle with per-vertex colours (counter-clockwise from the front).
    pub fn tri_colored(&mut self, c: [Vec3; 3], colors: [[f32; 3]; 3]) {
        let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
        let normal = n.to_array();
        let base = self.vertices.len() as u32;
        for (p, color) in c.iter().zip(colors) {
            self.vertices.push(Vertex {
                pos: p.to_array(),
                normal,
                color,
            });
        }
        self.indices.extend([0, 1, 2].iter().map(|i| base + i));
    }

    fn flat(&mut self, corners: &[Vec3], n: Vec3, color: [f32; 3], idx: &[u32]) {
        let base = self.vertices.len() as u32;
        for p in corners {
            self.vertices.push(Vertex {
                pos: p.to_array(),
                normal: n.to_array(),
                color,
            });
        }
        self.indices.extend(idx.iter().map(|i| base + i));
    }

    /// Append another mesh, transformed.
    pub fn append(&mut self, other: &MeshData, transform: Mat4) {
        let base = self.vertices.len() as u32;
        let normal_m = transform.inverse().transpose();
        for v in &other.vertices {
            let p = transform.transform_point3(Vec3::from(v.pos));
            let n = normal_m
                .transform_vector3(Vec3::from(v.normal))
                .normalize_or_zero();
            self.vertices.push(Vertex {
                pos: p.to_array(),
                normal: n.to_array(),
                color: v.color,
            });
        }
        self.indices.extend(other.indices.iter().map(|i| base + i));
    }

    /// Append another mesh, transformed and multiplied by `tint`.
    pub fn append_tinted(&mut self, other: &MeshData, transform: Mat4, tint: [f32; 3]) {
        let start = self.vertices.len();
        self.append(other, transform);
        for v in &mut self.vertices[start..] {
            v.color = [
                v.color[0] * tint[0],
                v.color[1] * tint[1],
                v.color[2] * tint[2],
            ];
        }
    }

    /// Push a solid oriented box of `size` centred on `center` directly into this mesh (no extra allocation).
    pub fn push_box(&mut self, size: Vec3, rot: Quat, center: Vec3, color: [f32; 3]) {
        let h = size * 0.5;
        let v = |x: f32, y: f32, z: f32| center + rot * Vec3::new(x * h.x, y * h.y, z * h.z);
        self.quad(
            [
                v(1., -1., -1.),
                v(1., 1., -1.),
                v(1., 1., 1.),
                v(1., -1., 1.),
            ],
            color,
        );
        self.quad(
            [
                v(-1., 1., -1.),
                v(-1., -1., -1.),
                v(-1., -1., 1.),
                v(-1., 1., 1.),
            ],
            color,
        );
        self.quad(
            [
                v(1., 1., -1.),
                v(-1., 1., -1.),
                v(-1., 1., 1.),
                v(1., 1., 1.),
            ],
            color,
        );
        self.quad(
            [
                v(-1., -1., -1.),
                v(1., -1., -1.),
                v(1., -1., 1.),
                v(-1., -1., 1.),
            ],
            color,
        );
        self.quad(
            [
                v(-1., -1., 1.),
                v(1., -1., 1.),
                v(1., 1., 1.),
                v(-1., 1., 1.),
            ],
            color,
        );
        self.quad(
            [
                v(-1., 1., -1.),
                v(1., 1., -1.),
                v(1., -1., -1.),
                v(-1., -1., -1.),
            ],
            color,
        );
    }

    /// A 1 m cube centred on the origin, white (instances tint it).
    pub fn unit_box() -> Self {
        let mut m = Self::default();
        let v = |x: f32, y: f32, z: f32| Vec3::new(x, y, z) * 0.5;
        let w = [1.0; 3];
        m.quad(
            [
                v(1., -1., -1.),
                v(1., 1., -1.),
                v(1., 1., 1.),
                v(1., -1., 1.),
            ],
            w,
        );
        m.quad(
            [
                v(-1., 1., -1.),
                v(-1., -1., -1.),
                v(-1., -1., 1.),
                v(-1., 1., 1.),
            ],
            w,
        );
        m.quad(
            [
                v(1., 1., -1.),
                v(-1., 1., -1.),
                v(-1., 1., 1.),
                v(1., 1., 1.),
            ],
            w,
        );
        m.quad(
            [
                v(-1., -1., -1.),
                v(1., -1., -1.),
                v(1., -1., 1.),
                v(-1., -1., 1.),
            ],
            w,
        );
        m.quad(
            [
                v(-1., -1., 1.),
                v(1., -1., 1.),
                v(1., 1., 1.),
                v(-1., 1., 1.),
            ],
            w,
        );
        m.quad(
            [
                v(-1., 1., -1.),
                v(1., 1., -1.),
                v(1., -1., -1.),
                v(-1., -1., -1.),
            ],
            w,
        );
        m
    }

    /// A wheel: a cylinder of radius 0.5 and width 1 along the y axis. The tread is dark, and the side faces
    /// alternate rim and spoke colours so the wheel visibly turns.
    pub fn wheel(segments: u32) -> Self {
        let mut m = Self::default();
        let tread = [0.12, 0.12, 0.14];
        let (rim, spoke) = ([0.75, 0.77, 0.8], [0.35, 0.36, 0.4]);
        let ring = |i: u32, y: f32| {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            Vec3::new(a.cos() * 0.5, y, a.sin() * 0.5)
        };
        for i in 0..segments {
            let j = i + 1;
            m.quad(
                [ring(i, -0.5), ring(i, 0.5), ring(j, 0.5), ring(j, -0.5)],
                tread,
            );
            let c = if i % 2 == 0 { rim } else { spoke };
            m.tri([Vec3::new(0.0, 0.5, 0.0), ring(j, 0.5), ring(i, 0.5)], c);
            m.tri([Vec3::new(0.0, -0.5, 0.0), ring(i, -0.5), ring(j, -0.5)], c);
        }
        m
    }

    /// A tyre on a styled rim, 1 m across and 1 m wide (instances scale it to the tyre). Both faces carry the
    /// rim, so it reads right on either side of the car.
    pub fn rim_wheel(r: &Rim) -> Self {
        Self::rim_wheel_marked(r, None)
    }

    /// A wheel whose tyre carries a band of sidewall lettering in `mark`'s colour (a performance tyre).
    pub fn rim_wheel_marked(r: &Rim, mark: Option<[f32; 3]>) -> Self {
        let mut m = Self::default();
        let tau = std::f32::consts::TAU;
        let seg = 40u32;
        let tread = [0.11, 0.11, 0.125];
        let wall = [0.15, 0.15, 0.17];
        let barrel = [0.06, 0.06, 0.07];
        let rr = r.rim_share * 0.5;
        let at = |a: f32, rad: f32, y: f32| Vec3::new(a.cos() * rad, y, a.sin() * rad);
        let ang = |i: u32| i as f32 / seg as f32 * tau;
        // Wind a quad so it faces outward along `out`.
        let face = |m: &mut Self, q: [Vec3; 4], col: [f32; 3], out: Vec3| {
            let n = (q[1] - q[0]).cross(q[2] - q[0]);
            if n.dot(out) < 0.0 {
                m.quad([q[3], q[2], q[1], q[0]], col);
            } else {
                m.quad(q, col);
            }
        };
        for i in 0..seg {
            let (a, b) = (ang(i), ang(i + 1));
            let mid = (a + b) / 2.0;
            let radial = Vec3::new(mid.cos(), 0.0, mid.sin());
            // Tread, rounded onto the sidewall.
            face(
                &mut m,
                [
                    at(a, 0.5, -0.42),
                    at(a, 0.5, 0.42),
                    at(b, 0.5, 0.42),
                    at(b, 0.5, -0.42),
                ],
                tread,
                radial,
            );
            for s in [-1.0f32, 1.0] {
                let side = Vec3::new(0.0, s, 0.0);
                face(
                    &mut m,
                    [
                        at(a, 0.5, s * 0.42),
                        at(a, 0.47, s * 0.5),
                        at(b, 0.47, s * 0.5),
                        at(b, 0.5, s * 0.42),
                    ],
                    wall,
                    radial + side,
                );
                // Lettering: two arcs of the brand name, opposite each other, in a band round the sidewall.
                let lettered = mark.filter(|_| matches!(i % 20, 2..=8));
                if let Some(c) = lettered {
                    let (r1, r2) = (0.462, rr + 0.03);
                    let y = |rad: f32| s * (0.48 + 0.02 * (rad - rr) / (0.47 - rr));
                    for (o, i2, col) in [(0.47, r1, wall), (r1, r2, c), (r2, rr + 0.012, wall)] {
                        face(
                            &mut m,
                            [
                                at(a, o, y(o)),
                                at(a, i2, y(i2)),
                                at(b, i2, y(i2)),
                                at(b, o, y(o)),
                            ],
                            col,
                            side,
                        );
                    }
                } else {
                    face(
                        &mut m,
                        [
                            at(a, 0.47, s * 0.5),
                            at(a, rr + 0.012, s * 0.48),
                            at(b, rr + 0.012, s * 0.48),
                            at(b, 0.47, s * 0.5),
                        ],
                        wall,
                        side,
                    );
                }
                // Rim lip, then the dark barrel down to the hub face.
                face(
                    &mut m,
                    [
                        at(a, rr + 0.012, s * 0.48),
                        at(a, rr - 0.03, s * 0.47),
                        at(b, rr - 0.03, s * 0.47),
                        at(b, rr + 0.012, s * 0.48),
                    ],
                    r.lip,
                    side,
                );
                face(
                    &mut m,
                    [
                        at(a, rr - 0.03, s * 0.47),
                        at(a, rr - 0.03, s * 0.2),
                        at(b, rr - 0.03, s * 0.2),
                        at(b, rr - 0.03, s * 0.47),
                    ],
                    barrel,
                    -radial,
                );
                face(
                    &mut m,
                    [
                        at(a, rr - 0.03, s * 0.2),
                        at(a, 0.0, s * 0.2),
                        at(b, 0.0, s * 0.2),
                        at(b, rr - 0.03, s * 0.2),
                    ],
                    barrel,
                    side,
                );
                // Centre bore and cap.
                face(
                    &mut m,
                    [
                        at(a, r.hub, s * 0.40),
                        at(a, 0.0, s * 0.43),
                        at(b, 0.0, s * 0.43),
                        at(b, r.hub, s * 0.40),
                    ],
                    r.centre,
                    side,
                );
            }
        }
        // Spokes: each is a prism from the hub to the barrel, its face set back from the lip so the dish shows.
        for k in 0..r.spokes {
            let base = k as f32 / r.spokes as f32 * tau;
            let arms: &[f32] = if r.split > 0.0 { &[-1.0, 1.0] } else { &[0.0] };
            for &arm in arms {
                // A split spoke shares its root at the hub and opens to two arms at the rim.
                let (a_hub, a_rim) = (base + arm * r.split * 0.15, base + arm * r.split);
                let (wh, wr) = (r.w_hub, r.w_rim);
                for s in [-1.0f32, 1.0] {
                    let side = Vec3::new(0.0, s, 0.0);
                    let (yf, yb) = (s * (0.47 - r.dish), s * 0.26);
                    let p = |a: f32, rad: f32, off: f32, y: f32| {
                        let t = Vec3::new(-a.sin(), 0.0, a.cos());
                        at(a, rad, y) + t * off
                    };
                    let (h0, h1) = (p(a_hub, r.hub, -wh, yf), p(a_hub, r.hub, wh, yf));
                    let (r0, r1) = (
                        p(a_rim, rr - 0.03, -wr, yf + s * r.dish * 0.6),
                        p(a_rim, rr - 0.03, wr, yf + s * r.dish * 0.6),
                    );
                    face(&mut m, [h0, h1, r1, r0], r.face, side);
                    let back = |v: Vec3| Vec3::new(v.x, yb, v.z);
                    let t = Vec3::new(-a_rim.sin(), 0.0, a_rim.cos());
                    face(&mut m, [h0, r0, back(r0), back(h0)], r.pocket, -t);
                    face(&mut m, [h1, r1, back(r1), back(h1)], r.pocket, t);
                }
            }
        }
        m
    }

    /// A cone of base radius 0.5 sitting on z = 0 with its tip at z = 1, white.
    pub fn cone(segments: u32) -> Self {
        let mut m = Self::default();
        let ring = |i: u32| {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            Vec3::new(a.cos() * 0.5, a.sin() * 0.5, 0.0)
        };
        for i in 0..segments {
            m.tri([ring(i), ring(i + 1), Vec3::Z], [1.0; 3]);
            m.tri([ring(i + 1), ring(i), Vec3::ZERO], [1.0; 3]);
        }
        m
    }
}
