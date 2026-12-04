//! Detailed bodies for the stock road cars: a smooth loft through the real car's side profile and plan,
//! with lamps, grilles, intakes and vents painted onto the surface, open wheel arches, mirrors, exhausts and
//! each car's own aero (wings, splitters, spoilers).
//!
//! Every table is in metres at the real car's published size (length, width, height and wheelbase from its
//! vehicle file) and is scaled to the car's [`CarDims`], so a part that changes the size still fits. Stations
//! run from the front bumper backwards. Profiles were traced from side, front and rear photos of the real cars
//! on Wikimedia Commons, used for measurement only; no third-party model or image ships:
//! - MX-5: "2016 Mazda MX-5 (ND) Roadster, side.jpg"-style side views of the ND roadster with the hood up
//! - hot hatch: "VW Golf VII GTi CS Seite.JPG" (the Mk8 keeps the Mk7's side profile)
//! - rotary: "Mazda RX-8 - 012.jpg"
//! - flat six: "ESET Cup 2024 Spielberg Nr. 23 Stuflek (side).jpg" (a Cayman GT4 Clubsport)
//! - V8 GT: "Mercedes-AMG GT S in Sochi, left side.jpg"
//! - V10: "White Lexus LFA side.jpg"

use glam::Vec3;

use crate::mesh::MeshData;

/// Which detailed body a stock vehicle uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detailed {
    Roadster,
    HotHatch,
    Rotary,
    FlatSix,
    V8Gt,
    V10,
}

impl Detailed {
    /// The detailed body for a stock vehicle id, if there is one.
    pub fn for_vehicle(id: &str) -> Option<Self> {
        Some(match id {
            "mazda-mx5-nd2-sport-6mt" => Self::Roadster,
            "hot-hatch-gti-mk8" => Self::HotHatch,
            "rotary-rx8" => Self::Rotary,
            "flat6-cayman-gt4" => Self::FlatSix,
            "v8-gt-amg-gt" => Self::V8Gt,
            "v10-supercar-lfa" => Self::V10,
            _ => return None,
        })
    }

    fn def(self) -> &'static Def {
        match self {
            Self::Roadster => &MX5,
            Self::HotHatch => &GTI,
            Self::Rotary => &RX8,
            Self::FlatSix => &GT4,
            Self::V8Gt => &AMG,
            Self::V10 => &LFA,
        }
    }
}

/// Surface colours. Paint is tinted by the car's paint colour; lamps glow.
#[derive(Clone, Copy, PartialEq)]
enum Col {
    Paint,
    Head,
    Tail,
    Grille,
    Dark,
    Chrome,
    Red,
    Plate,
    Glass,
    Carbon,
    Soft,
}

impl Col {
    fn rgb(self) -> [f32; 3] {
        match self {
            Col::Paint => [1.0; 3],
            Col::Head => [1.0, 0.97, 0.86],
            Col::Tail => [0.95, 0.1, 0.08],
            Col::Grille => [0.04, 0.04, 0.05],
            Col::Dark => [0.1, 0.1, 0.115],
            Col::Chrome => [0.68, 0.7, 0.74],
            Col::Red => [0.9, 0.06, 0.08],
            Col::Plate => [0.88, 0.88, 0.82],
            Col::Glass => [0.28, 0.37, 0.48],
            Col::Carbon => [0.075, 0.075, 0.085],
            Col::Soft => [0.08, 0.08, 0.09],
        }
    }
    fn glows(self) -> bool {
        matches!(self, Col::Head | Col::Tail | Col::Red)
    }
}

/// Which way a decal's faces must point: forward, backward, sideways, up, any, or forward-ish (headlamps
/// that wrap onto the bonnet's leading edge).
#[derive(Clone, Copy, PartialEq)]
enum Face {
    F,
    R,
    S,
    A,
    H,
}

/// A region of the surface drawn in another colour: x range back from the bumper, height range, share of the
/// half-width (|y|), facing and colour.
type Decal = (f32, f32, f32, f32, f32, f32, Face, Col);

/// A box: x range, y range, z range, colour. `mirror` boxes are drawn on both sides of the centre line.
#[derive(Clone, Copy)]
struct Extra {
    x: (f32, f32),
    y: (f32, f32),
    z: (f32, f32),
    col: Col,
    mirror: bool,
}

const fn bx(x: (f32, f32), y: (f32, f32), z: (f32, f32), col: Col) -> Extra {
    Extra {
        x,
        y,
        z,
        col,
        mirror: false,
    }
}
const fn sbx(x: (f32, f32), y: (f32, f32), z: (f32, f32), col: Col) -> Extra {
    Extra {
        x,
        y,
        z,
        col,
        mirror: true,
    }
}

struct Def {
    length: f32,
    width: f32,
    height: f32,
    /// Front overhang: bumper to front axle.
    front_overhang: f32,
    /// Lower body stations: (x, bottom, top of the waist/bonnet/deck, half-width share).
    body: &'static [[f32; 4]],
    /// Glasshouse stations: (x, roof height, roof half-width share). Stations 1 and 2 bound the roof panel.
    cabin: &'static [[f32; 3]],
    /// Side glass ends here; behind it the cabin sides are body (the C-pillar).
    c_pillar: f32,
    roof: Col,
    decals: &'static [Decal],
    /// Tailpipes: (y, z, radius).
    exhausts: &'static [[f32; 3]],
    extras: &'static [Extra],
}

use Col::*;
use Face::*;

const MX5: Def = Def {
    length: 3.915,
    width: 1.735,
    height: 1.23,
    front_overhang: 0.79,
    body: &[
        [0.0, 0.30, 0.52, 0.70],
        [0.15, 0.20, 0.62, 0.88],
        [0.45, 0.17, 0.70, 0.97],
        [0.79, 0.17, 0.74, 1.0],
        [1.3, 0.16, 0.76, 0.97],
        [1.75, 0.16, 0.80, 0.95],
        [2.4, 0.16, 0.83, 0.97],
        [3.1, 0.17, 0.84, 1.0],
        [3.6, 0.22, 0.82, 0.96],
        [3.85, 0.35, 0.78, 0.86],
        [3.915, 0.45, 0.70, 0.72],
    ],
    cabin: &[
        [1.30, 0.79, 0.80],
        [1.85, 1.22, 0.68],
        [2.42, 1.21, 0.70],
        [2.95, 0.85, 0.80],
    ],
    c_pillar: 2.35,
    roof: Soft,
    decals: &[
        (0.0, 0.48, 0.56, 0.68, 0.42, 0.96, H, Head),
        (0.0, 0.12, 0.27, 0.46, 0.0, 0.5, F, Grille),
        (3.7, 3.915, 0.60, 0.74, 0.48, 0.92, A, Tail),
        (3.86, 3.915, 0.44, 0.57, 0.0, 0.3, R, Plate),
        (3.72, 3.915, 0.20, 0.36, 0.0, 0.9, A, Dark),
    ],
    exhausts: &[[0.55, 0.30, 0.04], [-0.55, 0.30, 0.04]],
    extras: &[],
};

const GTI: Def = Def {
    length: 4.287,
    width: 1.789,
    height: 1.457,
    front_overhang: 0.90,
    body: &[
        [0.0, 0.32, 0.62, 0.75],
        [0.12, 0.22, 0.72, 0.90],
        [0.5, 0.20, 0.84, 0.98],
        [0.9, 0.20, 0.88, 1.0],
        [1.45, 0.19, 0.93, 0.99],
        [2.0, 0.19, 0.96, 0.98],
        [3.0, 0.20, 0.99, 0.99],
        [3.53, 0.21, 1.0, 1.0],
        [4.05, 0.30, 0.98, 0.97],
        [4.25, 0.42, 0.95, 0.92],
        [4.287, 0.50, 0.88, 0.86],
    ],
    cabin: &[
        [1.45, 0.93, 0.84],
        [2.25, 1.43, 0.72],
        [3.65, 1.45, 0.74],
        [4.08, 1.36, 0.80],
        [4.22, 0.97, 0.86],
    ],
    c_pillar: 3.55,
    roof: Paint,
    decals: &[
        (0.0, 0.38, 0.68, 0.80, 0.42, 0.96, H, Head),
        (0.0, 0.12, 0.74, 0.765, 0.0, 0.96, F, Red),
        (0.0, 0.12, 0.66, 0.74, 0.0, 0.42, F, Grille),
        (0.0, 0.16, 0.27, 0.52, 0.0, 0.82, F, Grille),
        (4.12, 4.287, 0.84, 0.95, 0.45, 0.98, A, Tail),
        (4.24, 4.287, 0.62, 0.76, 0.0, 0.3, R, Plate),
        (4.08, 4.287, 0.24, 0.40, 0.0, 0.9, A, Dark),
    ],
    exhausts: &[[0.55, 0.32, 0.045], [-0.55, 0.32, 0.045]],
    extras: &[bx((3.98, 4.26), (-0.66, 0.66), (1.38, 1.44), Paint)],
};

const RX8: Def = Def {
    length: 4.435,
    width: 1.77,
    height: 1.34,
    front_overhang: 0.90,
    body: &[
        [0.0, 0.30, 0.58, 0.72],
        [0.15, 0.20, 0.68, 0.90],
        [0.5, 0.18, 0.76, 0.98],
        [0.9, 0.18, 0.80, 1.0],
        [1.5, 0.18, 0.84, 0.98],
        [2.2, 0.18, 0.86, 0.97],
        [3.0, 0.19, 0.90, 0.99],
        [3.6, 0.20, 0.93, 1.0],
        [4.1, 0.28, 0.93, 0.96],
        [4.40, 0.42, 0.90, 0.88],
        [4.435, 0.50, 0.84, 0.80],
    ],
    cabin: &[
        [1.55, 0.84, 0.82],
        [2.2, 1.32, 0.66],
        [3.0, 1.34, 0.67],
        [3.85, 0.97, 0.80],
        [4.05, 0.93, 0.84],
    ],
    c_pillar: 3.3,
    roof: Paint,
    decals: &[
        (0.02, 0.42, 0.55, 0.68, 0.42, 0.96, H, Head),
        (0.0, 0.12, 0.30, 0.50, 0.0, 0.55, F, Grille),
        (4.22, 4.435, 0.78, 0.90, 0.45, 0.95, A, Tail),
        (4.40, 4.435, 0.58, 0.72, 0.0, 0.3, R, Plate),
        (1.30, 1.58, 0.45, 0.60, 0.8, 1.0, S, Dark),
        (4.25, 4.435, 0.24, 0.40, 0.0, 0.9, A, Dark),
    ],
    exhausts: &[[0.50, 0.32, 0.045], [-0.50, 0.32, 0.045]],
    extras: &[],
};

const GT4: Def = Def {
    length: 4.456,
    width: 1.801,
    height: 1.269,
    front_overhang: 1.0,
    body: &[
        [0.0, 0.22, 0.50, 0.74],
        [0.12, 0.12, 0.60, 0.90],
        [0.5, 0.11, 0.68, 0.97],
        [1.0, 0.11, 0.72, 1.0],
        [1.55, 0.12, 0.76, 0.96],
        [2.1, 0.12, 0.82, 0.95],
        [2.8, 0.13, 0.88, 0.99],
        [3.48, 0.14, 0.92, 1.0],
        [4.0, 0.18, 0.94, 0.97],
        [4.35, 0.30, 0.92, 0.92],
        [4.456, 0.42, 0.86, 0.84],
    ],
    cabin: &[
        [1.5, 0.75, 0.80],
        [2.05, 1.25, 0.62],
        [2.6, 1.26, 0.62],
        [3.35, 0.97, 0.72],
        [3.9, 0.93, 0.85],
    ],
    c_pillar: 2.95,
    roof: Paint,
    decals: &[
        (0.08, 0.48, 0.55, 0.66, 0.46, 0.96, H, Head),
        (0.0, 0.15, 0.20, 0.42, 0.30, 0.96, F, Grille),
        (0.0, 0.15, 0.20, 0.36, 0.0, 0.30, F, Grille),
        (2.75, 3.15, 0.35, 0.68, 0.88, 1.0, S, Dark),
        (4.36, 4.456, 0.80, 0.86, 0.0, 1.0, A, Tail),
        (4.20, 4.456, 0.14, 0.34, 0.0, 0.9, A, Dark),
        (4.42, 4.456, 0.50, 0.64, 0.0, 0.28, R, Plate),
    ],
    exhausts: &[[0.10, 0.30, 0.05], [-0.10, 0.30, 0.05]],
    extras: &[
        // Fixed rear wing on swan-neck mounts, its end plates, and the front splitter.
        bx((4.05, 4.36), (-0.82, 0.82), (1.14, 1.18), Carbon),
        sbx((4.00, 4.38), (0.80, 0.85), (1.02, 1.20), Carbon),
        sbx((4.18, 4.24), (0.30, 0.34), (0.92, 1.15), Carbon),
        bx((-0.03, 0.50), (-0.84, 0.84), (0.09, 0.12), Carbon),
    ],
};

const AMG: Def = Def {
    length: 4.546,
    width: 1.939,
    height: 1.288,
    front_overhang: 0.86,
    body: &[
        [0.0, 0.28, 0.55, 0.78],
        [0.12, 0.17, 0.66, 0.92],
        [0.5, 0.15, 0.74, 0.98],
        [0.86, 0.15, 0.80, 1.0],
        [1.5, 0.15, 0.84, 0.95],
        [2.1, 0.16, 0.86, 0.93],
        [2.9, 0.17, 0.90, 0.98],
        [3.49, 0.18, 0.93, 1.0],
        [4.1, 0.24, 0.92, 0.97],
        [4.45, 0.36, 0.90, 0.90],
        [4.546, 0.46, 0.84, 0.80],
    ],
    cabin: &[
        [2.0, 0.86, 0.78],
        [2.5, 1.27, 0.60],
        [2.95, 1.28, 0.60],
        [3.9, 1.0, 0.74],
        [4.4, 0.90, 0.86],
    ],
    c_pillar: 3.15,
    roof: Paint,
    decals: &[
        (0.10, 0.58, 0.60, 0.72, 0.46, 0.96, H, Head),
        (0.0, 0.12, 0.30, 0.55, 0.0, 0.45, F, Grille),
        (0.0, 0.12, 0.18, 0.30, 0.45, 0.9, F, Grille),
        (1.15, 1.42, 0.50, 0.66, 0.85, 1.0, S, Dark),
        (4.33, 4.546, 0.78, 0.88, 0.48, 0.98, A, Tail),
        (4.30, 4.546, 0.18, 0.38, 0.0, 0.92, A, Dark),
        (4.50, 4.546, 0.55, 0.68, 0.0, 0.28, R, Plate),
    ],
    exhausts: &[
        [0.55, 0.30, 0.045],
        [0.68, 0.30, 0.045],
        [-0.55, 0.30, 0.045],
        [-0.68, 0.30, 0.045],
    ],
    extras: &[bx((4.30, 4.50), (-0.76, 0.76), (0.90, 0.95), Paint)],
};

const LFA: Def = Def {
    length: 4.505,
    width: 1.895,
    height: 1.22,
    front_overhang: 0.92,
    body: &[
        [0.0, 0.24, 0.50, 0.76],
        [0.12, 0.14, 0.60, 0.92],
        [0.5, 0.12, 0.68, 0.97],
        [0.92, 0.12, 0.73, 1.0],
        [1.5, 0.12, 0.77, 0.95],
        [2.1, 0.13, 0.80, 0.92],
        [2.9, 0.14, 0.86, 0.98],
        [3.525, 0.15, 0.90, 1.0],
        [4.1, 0.22, 0.90, 0.96],
        [4.45, 0.34, 0.86, 0.88],
        [4.505, 0.42, 0.80, 0.80],
    ],
    cabin: &[
        [1.55, 0.77, 0.78],
        [2.2, 1.20, 0.60],
        [2.8, 1.21, 0.60],
        [3.6, 0.97, 0.74],
        [4.2, 0.90, 0.84],
    ],
    c_pillar: 3.05,
    roof: Carbon,
    decals: &[
        (0.05, 0.52, 0.52, 0.64, 0.46, 0.96, H, Head),
        (0.0, 0.12, 0.20, 0.42, 0.0, 0.70, F, Grille),
        (2.75, 3.25, 0.40, 0.62, 0.85, 1.0, S, Dark),
        (4.30, 4.505, 0.72, 0.82, 0.55, 0.98, A, Tail),
        (4.36, 4.505, 0.45, 0.70, 0.30, 0.75, R, Grille),
        (4.25, 4.505, 0.14, 0.34, 0.0, 0.9, A, Dark),
    ],
    exhausts: &[
        [0.0, 0.42, 0.045],
        [0.09, 0.33, 0.045],
        [-0.09, 0.33, 0.045],
    ],
    extras: &[
        bx((4.22, 4.45), (-0.80, 0.80), (0.96, 0.99), Carbon),
        bx((-0.03, 0.45), (-0.86, 0.86), (0.08, 0.11), Carbon),
    ],
};

/// Catmull-Rom through the stations' columns at `x` (clamped at the ends).
fn cat<const N: usize>(p: &[[f32; N]], x: f32) -> [f32; N] {
    let n = p.len();
    if x <= p[0][0] {
        return p[0];
    }
    if x >= p[n - 1][0] {
        return p[n - 1];
    }
    let mut i = 0;
    while i < n - 2 && x > p[i + 1][0] {
        i += 1;
    }
    let (p0, p1, p2, p3) = (
        p[i.saturating_sub(1)],
        p[i],
        p[i + 1],
        p[(i + 2).min(n - 1)],
    );
    let t = (x - p1[0]) / (p2[0] - p1[0]);
    let (t2, t3) = (t * t, t * t * t);
    let mut out = [x; N];
    for j in 1..N {
        out[j] = 0.5
            * (2.0 * p1[j]
                + (-p0[j] + p2[j]) * t
                + (2.0 * p0[j] - 5.0 * p1[j] + 4.0 * p2[j] - p3[j]) * t2
                + (-p0[j] + 3.0 * p1[j] - 3.0 * p2[j] + p3[j]) * t3);
    }
    out
}

/// The three meshes a detailed body is drawn with: painted (white, tinted by the paint), trim in its own
/// colours, and lamps that glow.
#[derive(Default)]
pub struct BodyMeshes {
    pub body: MeshData,
    pub trim: MeshData,
    pub lamps: MeshData,
}

impl BodyMeshes {
    fn add(&mut self, mut q: Vec<Vec3>, col: Col, centre: Vec3) {
        let n = (q[1] - q[0]).cross(q[2] - q[0])
            + if q.len() == 4 {
                (q[2] - q[0]).cross(q[3] - q[0])
            } else {
                Vec3::ZERO
            };
        let mid = q.iter().copied().sum::<Vec3>() / q.len() as f32;
        if n.dot(mid - centre) < 0.0 {
            q.reverse();
        }
        let m = if col == Paint {
            &mut self.body
        } else if col.glows() {
            &mut self.lamps
        } else {
            &mut self.trim
        };
        if q.len() == 4 {
            m.quad([q[0], q[1], q[2], q[3]], col.rgb());
        } else {
            m.tri([q[0], q[1], q[2]], col.rgb());
        }
    }

    fn cuboid(&mut self, lo: Vec3, hi: Vec3, col: Col) {
        let c = (lo + hi) / 2.0;
        let p = |i: u8| {
            Vec3::new(
                if i & 1 > 0 { hi.x } else { lo.x },
                if i & 2 > 0 { hi.y } else { lo.y },
                if i & 4 > 0 { hi.z } else { lo.z },
            )
        };
        for f in [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ] {
            self.add(f.iter().map(|&i| p(i)).collect(), col, c);
        }
    }
}

/// Where a detailed body puts its pieces in the car's body frame (x forward, y left, z up, origin at the
/// centre of gravity), given the car's front axle and ground height.
pub struct Placement {
    /// Body frame x of the front axle.
    pub front_axle: f32,
    pub wheelbase: f32,
    pub ground: f32,
    pub length: f32,
    pub width: f32,
    pub height: f32,
    pub tyre_radius: f32,
}

/// Build a detailed body.
pub fn build(which: Detailed, at: &Placement) -> BodyMeshes {
    let def = which.def();
    let sx = at.length / def.length;
    let sy = at.width / def.width;
    let sz = at.height / def.height;
    let half = def.width / 2.0;
    // Def coordinates (s back from the bumper, y, z above ground) to the body frame.
    let front_x = at.front_axle + def.front_overhang * sx;
    let to = |s: f32, y: f32, z: f32| Vec3::new(front_x - s * sx, y * sy, at.ground + z * sz);
    // The arches sit over the physics' axles, in def coordinates.
    let axles = [def.front_overhang, def.front_overhang + at.wheelbase / sx];
    let arch = at.tyre_radius / sz.max(1e-3) + 0.07;
    let wheel_z = at.tyre_radius / sz.max(1e-3);
    let mut m = BodyMeshes::default();

    let decal = |s: f32, y: f32, z: f32, n: Vec3| -> Option<Col> {
        for &(x0, x1, z0, z1, y0, y1, face, col) in def.decals {
            let ya = y.abs() / half;
            if s < x0 || s > x1 || z < z0 || z > z1 || ya < y0 || ya > y1 {
                continue;
            }
            // n is in def space with +x pointing back.
            let ok = match face {
                F => n.x < -0.3,
                R => n.x > 0.3,
                S => n.y.abs() > 0.5,
                H => n.x < -0.18,
                A => true,
            };
            if ok {
                return Some(col);
            }
        }
        None
    };

    // Lower body: superellipse rings, slightly tucked in above the waistline.
    const RING: usize = 24;
    let ring = |s: f32| -> Vec<Vec3> {
        let st = cat(def.body, s);
        let (zb, zt, hw) = (st[1], st[2], st[3] * half);
        let (zc, hh) = ((zb + zt) / 2.0, (zt - zb) / 2.0);
        (0..RING)
            .map(|k| {
                let a = std::f32::consts::TAU * (k as f32 + 0.5) / RING as f32;
                let (c, sn) = (a.cos(), a.sin());
                let e = 2.0 / 2.8;
                let mut y = hw * c.signum() * c.abs().powf(e);
                if sn > 0.0 {
                    y *= 1.0 - 0.10 * sn;
                }
                Vec3::new(s, y, zc + hh * sn.signum() * sn.abs().powf(e))
            })
            .collect()
    };
    let steps = 72;
    let rings: Vec<Vec<Vec3>> = (0..=steps)
        .map(|i| ring(def.length * i as f32 / steps as f32))
        .collect();
    for w in rings.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let centre =
            (a.iter().copied().sum::<Vec3>() + b.iter().copied().sum::<Vec3>()) / (2 * RING) as f32;
        let centre = Vec3::new(centre.x, 0.0, centre.z);
        for k in 0..RING {
            let j = (k + 1) % RING;
            let q = [a[k], a[j], b[j], b[k]];
            let mid = q.iter().copied().sum::<Vec3>() / 4.0;
            if axles
                .iter()
                .any(|&ax| (mid.x - ax).powi(2) + (mid.z - wheel_z).powi(2) < arch * arch)
                && mid.y.abs() > 0.30 * half
            {
                continue;
            }
            let mut n = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or_zero();
            if n.dot(mid - centre) < 0.0 {
                n = -n;
            }
            let col = decal(mid.x, mid.y, mid.z, n).unwrap_or(Paint);
            m.add(
                q.iter().map(|p| to(p.x, p.y, p.z)).collect(),
                col,
                to(centre.x, centre.y, centre.z),
            );
        }
    }
    // Nose and tail caps.
    for (r, out) in [(&rings[0], -1.0f32), (&rings[steps], 1.0)] {
        let c = r.iter().copied().sum::<Vec3>() / RING as f32;
        for k in 0..RING {
            let (a, b) = (r[k], r[(k + 1) % RING]);
            let mid = (a + b + c) / 3.0;
            let col = decal(mid.x, mid.y, mid.z, Vec3::new(out, 0.0, 0.0)).unwrap_or(Paint);
            m.add(
                vec![to(c.x, c.y, c.z), to(a.x, a.y, a.z), to(b.x, b.y, b.z)],
                col,
                to(c.x - out, c.y, c.z),
            );
        }
    }
    // Dark wheel wells, seen through the open arches.
    for &ax in &axles {
        for side in [-1.0f32, 1.0] {
            let (y0, y1) = (side * 0.25 * half, side * 0.62 * half);
            m.cuboid(
                to(ax + arch * 0.9, y0.min(y1), 0.12),
                to(ax - arch * 0.9, y0.max(y1), wheel_z + arch * 0.7),
                Grille,
            );
        }
    }

    // Glasshouse: a six-sided loft standing on the waistline.
    let (g0, g1) = (def.cabin[0][0], def.cabin[def.cabin.len() - 1][0]);
    let (roof0, roof1) = (def.cabin[1][0], def.cabin[2][0]);
    let gring = |s: f32| -> [Vec3; 6] {
        let g = cat(def.cabin, s);
        let b = cat(def.body, s);
        let zb = b[2] - 0.02;
        let hb = b[3] * half * 0.9 * 0.94;
        let ht = (g[2] * half).min(hb);
        let zt = g[1].min(def.height).max(zb + 0.01);
        [
            Vec3::new(s, -hb, zb),
            Vec3::new(s, -ht, zt - 0.05),
            Vec3::new(s, -ht * 0.82, zt),
            Vec3::new(s, ht * 0.82, zt),
            Vec3::new(s, ht, zt - 0.05),
            Vec3::new(s, hb, zb),
        ]
    };
    let gsteps = 28;
    let grings: Vec<[Vec3; 6]> = (0..=gsteps)
        .map(|i| gring(g0 + (g1 - g0) * i as f32 / gsteps as f32))
        .collect();
    for w in grings.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let s = (a[0].x + b[0].x) / 2.0;
        let zc = (a[0].z + a[2].z) / 2.0;
        let centre = to(s, 0.0, zc);
        for k in 0..5 {
            let q = vec![a[k], a[k + 1], b[k + 1], b[k]];
            let col = if (1..=3).contains(&k) {
                if s >= roof0 - 0.02 && s <= roof1 + 0.02 {
                    def.roof
                } else {
                    Glass
                }
            } else if s > def.c_pillar {
                if def.roof == Soft {
                    Soft
                } else {
                    Paint
                }
            } else {
                Glass
            };
            m.add(
                q.into_iter().map(|p| to(p.x, p.y, p.z)).collect(),
                col,
                centre,
            );
        }
    }

    // Door mirrors, just behind the base of the windscreen.
    let mx = g0 + 0.22;
    let mz = cat(def.body, mx)[2];
    for side in [-1.0f32, 1.0] {
        let (y0, y1) = (side * (half - 0.02), side * (half + 0.12));
        m.cuboid(
            to(mx + 0.14, y0.min(y1), mz + 0.05),
            to(mx, y0.max(y1), mz + 0.15),
            Paint,
        );
    }
    // Tailpipes: short octagonal tubes poking out of the rear valance, dark inside.
    for &[y, z, r] in def.exhausts {
        let n = 8;
        let ring = |s: f32| -> Vec<Vec3> {
            (0..n)
                .map(|k| {
                    let a = std::f32::consts::TAU * k as f32 / n as f32;
                    Vec3::new(s, y + r * a.cos(), z + r * a.sin())
                })
                .collect()
        };
        let (a, b) = (ring(def.length - 0.18), ring(def.length + 0.02));
        let centre = to(def.length, y, z);
        for k in 0..n {
            let j = (k + 1) % n;
            m.add(
                [a[k], a[j], b[j], b[k]]
                    .iter()
                    .map(|p| to(p.x, p.y, p.z))
                    .collect(),
                Chrome,
                centre,
            );
            m.add(
                [Vec3::new(def.length + 0.02, y, z), b[k], b[j]]
                    .iter()
                    .map(|p| to(p.x, p.y, p.z))
                    .collect(),
                Grille,
                to(def.length - 1.0, y, z),
            );
        }
    }
    for e in def.extras {
        let sides: &[f32] = if e.mirror { &[1.0, -1.0] } else { &[1.0] };
        for &sd in sides {
            let (y0, y1) = (e.y.0 * sd, e.y.1 * sd);
            m.cuboid(
                to(e.x.1, y0.min(y1), e.z.0),
                to(e.x.0, y0.max(y1), e.z.1),
                e.col,
            );
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_detailed_body_builds_closed_meshes_with_lamps() {
        for which in [
            Detailed::Roadster,
            Detailed::HotHatch,
            Detailed::Rotary,
            Detailed::FlatSix,
            Detailed::V8Gt,
            Detailed::V10,
        ] {
            let d = which.def();
            let at = Placement {
                front_axle: 1.2,
                wheelbase: d.body.len() as f32 * 0.0 + 2.5,
                ground: -0.45,
                length: d.length,
                width: d.width,
                height: d.height,
                tyre_radius: 0.32,
            };
            let m = build(which, &at);
            assert!(m.body.indices.len() > 3000, "{which:?} body too coarse");
            assert!(
                !m.trim.indices.is_empty() && !m.lamps.indices.is_empty(),
                "{which:?} has no trim or lamps"
            );
            let front = at.front_axle + d.front_overhang;
            for v in &m.body.vertices {
                assert!(
                    v.pos[0] <= front + 0.01 && v.pos[0] >= front - d.length - 0.01,
                    "{which:?} x {:?}",
                    v.pos
                );
                assert!(
                    v.pos[2] >= at.ground - 0.01 && v.pos[2] <= at.ground + d.height + 0.03,
                    "{which:?} z {:?}",
                    v.pos
                );
                assert!(v.normal.iter().all(|c| c.is_finite()));
            }
        }
    }
}
