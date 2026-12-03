//! Mesh data on the CPU: vertices with position, normal and colour. Kept simple and low-poly on purpose,
//! because the pixel pass is what gives the look.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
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

    /// Add a flat-shaded triangle (counter-clockwise from the front).
    pub fn tri(&mut self, c: [Vec3; 3], color: [f32; 3]) {
        let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
        self.flat(&c, n, color, &[0, 1, 2]);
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
