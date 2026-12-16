//! Detailed bodies for the stock road cars: Blender-modelled meshes exported as compact binary assets
//! (`assets/*.mesh`), split into painted bodywork, trim (glass, grilles, diffusers, carbon aero), head/accent
//! lamps, and dynamic tail/brake lamps.
//!
//! Reference photos (File: pages on commons.wikimedia.org):
//! - MX-5: published side and front views of the ND roadster
//! - hot hatch: "VW Golf VII GTi CS Seite.JPG" (the Mk8 keeps the Mk7's side profile)
//! - rotary: "Mazda RX-8 - 012.jpg"
//! - flat six: "ESET Cup 2024 Spielberg Nr. 23 Stuflek (side).jpg" (a Cayman GT4 Clubsport)
//! - V8 GT: "Mercedes-AMG GT S in Sochi, left side.jpg"
//! - V10: "White Lexus LFA side.jpg"

#[cfg(feature = "detailed-bodies")]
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
    #[cfg(feature = "detailed-bodies")]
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

    /// The detailed body for a stock vehicle id, if there is one.
    #[cfg(not(feature = "detailed-bodies"))]
    pub fn for_vehicle(_id: &str) -> Option<Self> {
        None
    }

    /// The car's wheels, after its standard rims (sizes from the published tyre sizes).
    pub fn rim(self) -> crate::mesh::Rim {
        const SILVER: [f32; 3] = [0.74, 0.76, 0.8];
        const GUNMETAL: [f32; 3] = [0.4, 0.41, 0.45];
        const BLACK: [f32; 3] = [0.1, 0.1, 0.11];
        const MACHINED: [f32; 3] = [0.82, 0.83, 0.86];
        const TITANIUM: [f32; 3] = [0.46, 0.47, 0.5];
        const POCKET: [f32; 3] = [0.05, 0.05, 0.06];
        let r = crate::mesh::Rim {
            spokes: 5,
            split: 0.0,
            rim_share: 0.7,
            w_hub: 0.035,
            w_rim: 0.035,
            hub: 0.075,
            dish: 0.05,
            face: SILVER,
            pocket: POCKET,
            lip: SILVER,
            centre: BLACK,
        };
        match self {
            // ND2 Sport, 17-inch on 205/45: ten thin gunmetal spokes.
            Self::Roadster => crate::mesh::Rim {
                spokes: 10,
                rim_share: 0.70,
                w_hub: 0.018,
                w_rim: 0.022,
                face: GUNMETAL,
                lip: GUNMETAL,
                ..r
            },
            // GTI, 18-inch on 225/40: five machined twin spokes with black pockets.
            Self::HotHatch => crate::mesh::Rim {
                split: 0.13,
                rim_share: 0.72,
                w_hub: 0.02,
                w_rim: 0.02,
                face: MACHINED,
                lip: MACHINED,
                ..r
            },
            // RX-8, 18-inch on 225/45: five broad silver spokes.
            Self::Rotary => crate::mesh::Rim {
                rim_share: 0.69,
                w_hub: 0.05,
                w_rim: 0.065,
                dish: 0.03,
                ..r
            },
            // GT4, 20-inch on 245/35: five forged twin spokes in satin black.
            Self::FlatSix => crate::mesh::Rim {
                split: 0.09,
                rim_share: 0.75,
                w_hub: 0.022,
                w_rim: 0.024,
                dish: 0.07,
                face: [0.16, 0.16, 0.18],
                lip: MACHINED,
                centre: SILVER,
                pocket: [0.03; 3],
                ..r
            },
            // AMG GT, 19-inch on 265/35: ten-spoke in titanium grey, deep dish.
            Self::V8Gt => crate::mesh::Rim {
                spokes: 10,
                rim_share: 0.72,
                w_hub: 0.02,
                w_rim: 0.026,
                dish: 0.09,
                face: TITANIUM,
                lip: SILVER,
                ..r
            },
            // LFA, forged 20-inch on 265/35: ten slim split spokes round a centre-lock nut.
            Self::V10 => crate::mesh::Rim {
                spokes: 5,
                split: 0.2,
                rim_share: 0.73,
                w_hub: 0.016,
                w_rim: 0.016,
                hub: 0.09,
                face: SILVER,
                lip: SILVER,
                centre: [0.75, 0.6, 0.25],
                ..r
            },
        }
    }

    pub const ALL: [Detailed; 6] = [
        Self::Roadster,
        Self::HotHatch,
        Self::Rotary,
        Self::FlatSix,
        Self::V8Gt,
        Self::V10,
    ];
}

/// Colours. Paint is white so the car's paint colour tints it; lamps glow.
#[cfg(feature = "detailed-bodies")]
#[derive(Clone, Copy, PartialEq, Debug)]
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
    Under,
    Satin,
    Caliper,
}

#[cfg(feature = "detailed-bodies")]
impl Col {
    fn rgb(self) -> [f32; 3] {
        match self {
            Col::Paint => [1.0; 3],
            Col::Head => [1.0, 0.96, 0.84],
            // Tail lamps are white in their dedicated mesh so car_items can tint them smoothly
            // between deep ruby cruising lenses and vivid crimson blooming brake lights.
            Col::Tail => [1.0; 3],
            Col::Grille => [0.035, 0.035, 0.04],
            Col::Dark => [0.09, 0.09, 0.1],
            Col::Chrome => [0.66, 0.68, 0.72],
            Col::Red => [0.85, 0.05, 0.07],
            Col::Plate => [0.86, 0.86, 0.8],
            Col::Glass => [0.2, 0.26, 0.34],
            Col::Carbon => [0.17, 0.175, 0.19],
            Col::Soft => [0.075, 0.075, 0.085],
            Col::Under => [0.05, 0.05, 0.055],
            Col::Satin => [0.3, 0.31, 0.34],
            Col::Caliper => [0.95, 0.72, 0.08],
        }
    }
}

#[cfg(feature = "detailed-bodies")]
use Col::*;

/// The meshes a detailed body is drawn with: painted (white, tinted by the paint), trim in its own
/// colours, headlamps/accent lamps that glow, and tail/brake lamps tinted dynamically by brake input.
#[derive(Default)]
pub struct BodyMeshes {
    pub body: MeshData,
    pub trim: MeshData,
    pub lamps: MeshData,
    pub tail_lamps: MeshData,
}

const BASE_RIM: crate::mesh::Rim = crate::mesh::Rim {
    spokes: 5,
    split: 0.0,
    rim_share: 0.72,
    w_hub: 0.03,
    w_rim: 0.03,
    hub: 0.075,
    dish: 0.05,
    face: [0.74, 0.76, 0.8],
    pocket: [0.05, 0.05, 0.06],
    lip: [0.74, 0.76, 0.8],
    centre: [0.1, 0.1, 0.11],
};

/// Upgrade rims by the name upgrade files give them (`look.rim`).
pub const RIMS: &[(&str, crate::mesh::Rim)] = &[
    // Forged six-spoke in bronze, the classic track-day look.
    (
        "forged6-bronze",
        crate::mesh::Rim {
            spokes: 6,
            w_hub: 0.032,
            w_rim: 0.026,
            dish: 0.07,
            face: [0.62, 0.48, 0.24],
            lip: [0.62, 0.48, 0.24],
            ..BASE_RIM
        },
    ),
    (
        "forged6-gunmetal",
        crate::mesh::Rim {
            spokes: 6,
            w_hub: 0.034,
            w_rim: 0.028,
            dish: 0.06,
            face: [0.34, 0.35, 0.38],
            lip: [0.55, 0.56, 0.6],
            ..BASE_RIM
        },
    ),
    // A small light wheel with a fine white cross-spoke mesh.
    (
        "mesh-white",
        crate::mesh::Rim {
            spokes: 8,
            split: 0.22,
            rim_share: 0.66,
            w_hub: 0.012,
            w_rim: 0.012,
            hub: 0.07,
            dish: 0.04,
            face: [0.9, 0.9, 0.88],
            lip: [0.82, 0.83, 0.86],
            centre: [0.9, 0.9, 0.88],
            ..BASE_RIM
        },
    ),
    (
        "twin5-black",
        crate::mesh::Rim {
            split: 0.12,
            rim_share: 0.75,
            w_hub: 0.022,
            w_rim: 0.022,
            dish: 0.06,
            face: [0.11, 0.11, 0.12],
            lip: [0.11, 0.11, 0.12],
            centre: [0.74, 0.76, 0.8],
            ..BASE_RIM
        },
    ),
    // Ten slim spokes round a big centre-lock nut.
    (
        "centrelock10",
        crate::mesh::Rim {
            spokes: 10,
            rim_share: 0.76,
            w_hub: 0.016,
            w_rim: 0.02,
            hub: 0.1,
            dish: 0.08,
            face: [0.2, 0.2, 0.22],
            lip: [0.82, 0.83, 0.86],
            centre: [0.85, 0.2, 0.12],
            ..BASE_RIM
        },
    ),
    (
        "forged10-black",
        crate::mesh::Rim {
            spokes: 10,
            rim_share: 0.75,
            w_hub: 0.018,
            w_rim: 0.024,
            dish: 0.09,
            face: [0.1, 0.1, 0.11],
            lip: [0.1, 0.1, 0.11],
            centre: [0.6, 0.6, 0.64],
            ..BASE_RIM
        },
    ),
    (
        "forged10",
        crate::mesh::Rim {
            spokes: 10,
            rim_share: 0.75,
            w_hub: 0.016,
            w_rim: 0.02,
            dish: 0.08,
            face: [0.8, 0.81, 0.85],
            lip: [0.8, 0.81, 0.85],
            ..BASE_RIM
        },
    ),
];

/// Where a detailed body goes in the car's body frame (x forward, y left, z up, origin at the centre of gravity).
pub struct Placement {
    /// Body frame x of the front axle.
    pub front_axle: f32,
    pub wheelbase: f32,
    /// Body frame z of the ground.
    pub ground: f32,
    pub length: f32,
    pub width: f32,
    pub height: f32,
    pub tyre_radius: f32,
}

/// A body modelled in Blender (tools/blender), as published dimensions and the exported mesh.
#[cfg(feature = "detailed-bodies")]
struct Model {
    bytes: &'static [u8],
    length: f32,
    width: f32,
    height: f32,
}

#[cfg(feature = "detailed-bodies")]
fn modelled(which: Detailed) -> Model {
    let (bytes, length, width, height): (&'static [u8], f32, f32, f32) = match which {
        Detailed::Roadster => (include_bytes!("../assets/mx5.mesh"), 3.915, 1.735, 1.23),
        Detailed::HotHatch => (include_bytes!("../assets/gti.mesh"), 4.287, 1.789, 1.457),
        Detailed::Rotary => (include_bytes!("../assets/rx8.mesh"), 4.435, 1.77, 1.34),
        Detailed::FlatSix => (include_bytes!("../assets/gt4.mesh"), 4.456, 1.801, 1.269),
        Detailed::V8Gt => (include_bytes!("../assets/amg.mesh"), 4.546, 1.939, 1.288),
        Detailed::V10 => (include_bytes!("../assets/lfa.mesh"), 4.505, 1.895, 1.22),
    };
    Model {
        bytes,
        length,
        width,
        height,
    }
}

/// Material classes in the order tools/blender writes them.
#[cfg(feature = "detailed-bodies")]
const MODEL_CLASSES: [Col; 14] = [
    Paint, Glass, Soft, Dark, Grille, Chrome, Plate, Under, Head, Tail, Red, Carbon, Satin, Caliper,
];

/// Read a modelled body: smooth normals across curves, sharp across creases, one mesh per draw group.
/// Bytes per vertex: three i16 millimetres, three i8 normal components, one class byte.
#[cfg(feature = "detailed-bodies")]
const STRIDE: usize = 10;

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Subtle vertex-color ambient occlusion near the lower sill, underbody and wheel-arch lips so the car feels
/// deeply grounded without disturbing liveries (`min(vcol) > 0.8` on paint) or exact glass colour matching.
pub(crate) fn sill_arch_ao(
    x_from_front_axle: f32,
    height_above_ground: f32,
    normal_z: f32,
    wheelbase: f32,
    tyre_radius: f32,
    min_ao: f32,
) -> f32 {
    let sill_ao = 1.0 - 0.12 * (1.0 - smoothstep(0.11, 0.38, height_above_ground));
    let under_ao = 1.0 - 0.07 * (-normal_z).clamp(0.0, 1.0);
    let dz = (height_above_ground - tyre_radius).max(0.0);
    let d_front = x_from_front_axle.hypot(dz);
    let d_rear = (x_from_front_axle + wheelbase).hypot(dz);
    let d_arch = d_front.min(d_rear);
    let arch_ao = 1.0 - 0.08 * (1.0 - smoothstep(tyre_radius * 1.0, tyre_radius * 1.36, d_arch));
    (sill_ao * under_ao * arch_ao).clamp(min_ao, 1.0)
}

#[cfg(feature = "detailed-bodies")]
fn from_model(m: Model, at: &Placement) -> BodyMeshes {
    let b = m.bytes;
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let mm_at = |i: usize| i16::from_le_bytes([b[i], b[i + 1]]) as f32 / 1000.0;
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
    let (nv, ni) = (u32_at(0) as usize, u32_at(4) as usize);
    let s = Vec3::new(
        at.length / m.length,
        at.width / m.width,
        at.height / m.height,
    );
    let mut out = BodyMeshes::default();
    // Where each model vertex lands in each output mesh, made on first use.
    let mut slot: Vec<Option<(u8, u32)>> = vec![None; nv];
    let idx0 = 8 + nv * STRIDE;
    let pos_of = |v: usize| {
        let o = 8 + v * STRIDE;
        Vec3::new(mm_at(o), mm_at(o + 2), mm_at(o + 4))
    };
    let nrm_of = |v: usize| {
        let o = 8 + v * STRIDE + 6;
        Vec3::new(
            b[o] as i8 as f32,
            b[o + 1] as i8 as f32,
            b[o + 2] as i8 as f32,
        )
    };
    for k in 0..ni {
        // Wind every triangle to face the way its normals point: the shader flips the normal of a back face.
        let t = k - k % 3;
        let tri = [0, 1, 2].map(|j| u16_at(idx0 + (t + j) * 2));
        let geo = (pos_of(tri[1]) - pos_of(tri[0])).cross(pos_of(tri[2]) - pos_of(tri[0]));
        let flip = geo.dot(nrm_of(tri[0]) + nrm_of(tri[1]) + nrm_of(tri[2])) < 0.0;
        let j = if flip { [0, 2, 1][k % 3] } else { k % 3 };
        let v = tri[j];
        let o = 8 + v * STRIDE;
        let col = MODEL_CLASSES[(b[o + 9] as usize).min(MODEL_CLASSES.len() - 1)];
        let (which, mesh) = match col {
            Paint => (0u8, &mut out.body),
            Tail => (3, &mut out.tail_lamps),
            Head | Red => (2, &mut out.lamps),
            _ => (1, &mut out.trim),
        };
        let i = match slot[v] {
            Some((w, i)) if w == which => i,
            _ => {
                let p = pos_of(v) * s;
                let n = (nrm_of(v) / s).normalize_or_zero();
                let pos = Vec3::new(at.front_axle + p.x, p.y, at.ground + p.z);
                let ao = match col {
                    // Keep paint vertex colour strictly > 0.80 so the livery shader applies to lower sills.
                    Paint => sill_arch_ao(p.x, p.z, n.z, at.wheelbase, at.tyre_radius, 0.83),
                    // Keep exact GLASS colour for engine-lid splitting and leave emissive lamps unattenuated.
                    Glass | Head | Tail | Red => 1.0,
                    _ => sill_arch_ao(p.x, p.z, n.z, at.wheelbase, at.tyre_radius, 0.72),
                };
                let rgb = col.rgb();
                mesh.vertices.push(crate::mesh::Vertex {
                    pos: pos.to_array(),
                    normal: n.to_array(),
                    color: [rgb[0] * ao, rgb[1] * ao, rgb[2] * ao],
                });
                let i = mesh.vertices.len() as u32 - 1;
                slot[v] = Some((which, i));
                i
            }
        };
        mesh.indices.push(i);
    }
    out
}

pub use crate::kit_list::kit_pieces;

/// Whether kit piece `i` of a car is drawn, given the fitted pieces (bits over [`kit_pieces`]): a fitted piece
/// is, and a group's stock piece ("wing-stock") is unless a fitted piece of that group ("wing-...") replaces it.
pub fn piece_drawn(kit: &[(&str, &[u8])], fitted: u64, i: usize) -> bool {
    if fitted & (1 << i) != 0 {
        return true;
    }
    let Some(group) = kit[i].0.strip_suffix("-stock") else {
        return false;
    };
    !kit.iter()
        .enumerate()
        .any(|(j, (n, _))| fitted & (1 << j) != 0 && n.split('-').next() == Some(group))
}

/// Build a detailed body with its kit: the stock pieces, and the upgrade pieces in `fitted` (bits over
/// [`kit_pieces`]).
#[cfg(feature = "detailed-bodies")]
pub fn build(which: Detailed, at: &Placement, fitted: u64) -> BodyMeshes {
    let m = modelled(which);
    let (length, width, height) = (m.length, m.width, m.height);
    let mut out = from_model(m, at);
    let kit = kit_pieces(which);
    for i in 0..kit.len() {
        if piece_drawn(kit, fitted, i) {
            let p = from_model(
                Model {
                    bytes: kit[i].1,
                    length,
                    width,
                    height,
                },
                at,
            );
            out.body.append(&p.body, glam::Mat4::IDENTITY);
            out.trim.append(&p.trim, glam::Mat4::IDENTITY);
            out.lamps.append(&p.lamps, glam::Mat4::IDENTITY);
            out.tail_lamps.append(&p.tail_lamps, glam::Mat4::IDENTITY);
        }
    }
    out
}

/// Build a detailed body with its kit: returns empty meshes when `detailed-bodies` is disabled.
#[cfg(not(feature = "detailed-bodies"))]
pub fn build(_which: Detailed, _at: &Placement, _fitted: u64) -> BodyMeshes {
    BodyMeshes::default()
}

#[cfg(all(test, feature = "detailed-bodies"))]
mod tests {
    use super::*;

    fn spec_dims(which: Detailed) -> (f32, f32, f32, f32, f32) {
        // (length, width, height, wheelbase, front_overhang)
        match which {
            Detailed::Roadster => (3.915, 1.735, 1.23, 2.31, 0.79),
            Detailed::HotHatch => (4.287, 1.789, 1.457, 2.631, 0.90),
            Detailed::Rotary => (4.435, 1.77, 1.34, 2.70, 0.90),
            Detailed::FlatSix => (4.456, 1.801, 1.269, 2.484, 1.0),
            Detailed::V8Gt => (4.546, 1.939, 1.288, 2.63, 0.86),
            Detailed::V10 => (4.505, 1.895, 1.22, 2.605, 0.92),
        }
    }

    #[test]
    fn every_detailed_body_fits_its_car_and_has_glass_trim_and_lamps() {
        for which in Detailed::ALL {
            let (length, width, height, wheelbase, front_overhang) = spec_dims(which);
            let at = Placement {
                front_axle: 1.2,
                wheelbase,
                ground: -0.45,
                length,
                width,
                height,
                tyre_radius: 0.32,
            };
            let m = build(which, &at, 0);
            assert!(
                !m.trim.indices.is_empty()
                    && !m.lamps.indices.is_empty()
                    && !m.tail_lamps.indices.is_empty(),
                "{which:?}"
            );
            let front = at.front_axle + front_overhang;
            for v in &m.body.vertices {
                let [x, _, z] = v.pos;
                assert!(
                    x <= front + 0.05 && x >= front - length - 0.05,
                    "{which:?} x {:?}",
                    v.pos
                );
                assert!(
                    z >= at.ground - 0.01 && z <= at.ground + height + 0.05,
                    "{which:?} z {:?}",
                    v.pos
                );
                assert!(v.normal.iter().all(|c| c.is_finite()));
                // Sill AO must stay > 0.80 so the livery shader applies across the whole body.
                assert!(
                    v.color[0] > 0.81 && v.color[1] > 0.81 && v.color[2] > 0.81,
                    "{which:?} body vertex colour {:?}",
                    v.color
                );
            }
            // The body's widest point is the car's width.
            let w = m
                .body
                .vertices
                .iter()
                .map(|v| v.pos[1].abs())
                .fold(0.0f32, f32::max);
            assert!(w <= width / 2.0 + 0.2, "{which:?} half width {w}");
        }
    }
}

#[cfg(all(test, feature = "detailed-bodies"))]
mod model_tests {
    use super::*;

    #[test]
    fn every_modelled_body_uses_known_classes_and_sits_on_its_wheels() {
        for which in Detailed::ALL {
            let m = modelled(which);
            let b = m.bytes;
            let nv = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
            let ni = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
            assert_eq!(b.len(), 8 + nv * STRIDE + ni * 2, "{which:?} file size");
            let mut lo = f32::MAX;
            for v in 0..nv {
                let o = 8 + v * STRIDE;
                assert!(
                    (b[o + 9] as usize) < MODEL_CLASSES.len(),
                    "{which:?} class {}",
                    b[o + 9]
                );
                lo = lo.min(i16::from_le_bytes([b[o + 4], b[o + 5]]) as f32 / 1000.0);
            }
            assert!(lo > 0.05 && lo < 0.2, "{which:?} lowest point {lo} m");
        }
    }
}
