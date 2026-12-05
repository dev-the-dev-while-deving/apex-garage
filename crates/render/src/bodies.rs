//! Detailed bodies for the stock road cars, built the way the formula car's body is: separate simple parts at
//! measured positions, each a loft through explicit cross-sections, with lamps, grilles, glass and aero as their
//! own pieces on top rather than colours painted onto one smooth blob.
//!
//! The side profiles were traced from photos of the real cars on Wikimedia Commons (measurement only; no
//! third-party model or image ships), with stations placed relative to the axles so the wheels always sit in
//! their arches: u = 0 nose, 1 front axle, 2 rear axle, 3 tail. Heights are scaled so the roof is 1.225 and are
//! then scaled to the car's published height. Each cross-section has a crisp shoulder line at the waist and flat
//! sides, like the real cars, instead of a rounded tube.
//! Reference photos (File: pages on commons.wikimedia.org):
//! - MX-5: published side and front views of the ND roadster (stations along the length)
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

/// Colours. Paint is white so the car's paint colour tints it; lamps glow.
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

impl Col {
    fn rgb(self) -> [f32; 3] {
        match self {
            Col::Paint => [1.0; 3],
            Col::Head => [1.0, 0.96, 0.84],
            Col::Tail => [0.92, 0.1, 0.08],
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
    fn glows(self) -> bool {
        matches!(self, Col::Head | Col::Tail | Col::Red)
    }
}

/// A lower-body cross-section: (u or share of length, bottom, side, belt, top, belt half-width share, top
/// half-width share). `side` is the height of the widest point, `belt` the shoulder crease, `top` the bonnet or
/// deck height on the centre line.
type Station = [f32; 7];
/// A glasshouse station: (u or share, base height, roof height, base half-width share, roof half-width share).
/// Segment 0 is the windscreen, the middle ones the roof, the last one the rear window.
type Cabin = [f32; 5];

/// A piece placed on the body: x range back from the bumper (m), height range above the ground (m), and half-width
/// range as shares of the body's half-width at that point, so it hugs the body whatever its plan shape.
#[derive(Clone, Copy)]
struct Piece {
    x: (f32, f32),
    z: (f32, f32),
    y: (f32, f32),
    col: Col,
    /// How far it stands out from the surface it sits on, m (negative sinks it in).
    proud: f32,
    /// Drawn on both sides of the centre line (y is then a range on one side).
    pair: bool,
}

const fn pc(x: (f32, f32), z: (f32, f32), y: (f32, f32), col: Col, pair: bool) -> Piece {
    Piece {
        x,
        z,
        y,
        col,
        proud: 0.012,
        pair,
    }
}

/// A box in plain metres (x back from the bumper, y left, z up), for wings, splitters and spoilers.
#[derive(Clone, Copy)]
struct Bx {
    x: (f32, f32),
    y: (f32, f32),
    z: (f32, f32),
    col: Col,
    pair: bool,
}

const fn bx(x: (f32, f32), y: (f32, f32), z: (f32, f32), col: Col, pair: bool) -> Bx {
    Bx { x, y, z, col, pair }
}

struct Def {
    length: f32,
    width: f32,
    height: f32,
    wheelbase: f32,
    /// Front bumper to front axle, m, from the published dimensions.
    front_overhang: f32,
    /// Stations are axle-relative (u) when true, else shares of the length.
    axle_relative: bool,
    body: &'static [Station],
    cabin: &'static [Cabin],
    roof: Col,
    /// The cabin's last segment is glass (a hatch's rear window running to the tail) rather than body.
    /// Glass side windows stop this far ahead of the cabin's last station, leaving a C-pillar.
    c_pillar: f32,
    /// Lamps, grilles, intakes, vents and plates.
    pieces: &'static [Piece],
    /// Tailpipes: (y, height, radius).
    exhausts: &'static [[f32; 3]],
    aero: &'static [Bx],
}

use Col::*;

// Shared trim: every car has head and tail lamps, a number plate and a dark lower valance at the back.
const MX5: Def = Def {
    length: 3.915,
    width: 1.735,
    height: 1.23,
    wheelbase: 2.31,
    front_overhang: 0.79,
    axle_relative: false,
    body: &[
        [0.00, 0.22, 0.30, 0.46, 0.50, 0.80, 0.50],
        [0.035, 0.15, 0.27, 0.55, 0.62, 0.93, 0.66],
        [0.10, 0.14, 0.27, 0.66, 0.72, 0.98, 0.74],
        [0.20, 0.14, 0.27, 0.73, 0.79, 1.00, 0.70],
        [0.30, 0.14, 0.27, 0.71, 0.80, 0.98, 0.66],
        [0.42, 0.14, 0.27, 0.72, 0.82, 0.97, 0.70],
        [0.55, 0.14, 0.27, 0.74, 0.82, 0.96, 0.74],
        [0.68, 0.14, 0.28, 0.77, 0.85, 0.98, 0.78],
        [0.79, 0.15, 0.29, 0.79, 0.88, 1.00, 0.80],
        [0.90, 0.17, 0.32, 0.78, 0.86, 0.97, 0.76],
        [0.97, 0.21, 0.36, 0.74, 0.82, 0.92, 0.70],
        [1.00, 0.26, 0.40, 0.70, 0.76, 0.84, 0.62],
    ],
    cabin: &[
        [0.42, 0.82, 0.82, 0.90, 0.88],
        [0.52, 0.82, 1.20, 0.90, 0.70],
        [0.585, 0.82, 1.225, 0.90, 0.70],
        [0.65, 0.84, 1.17, 0.92, 0.68],
        [0.72, 0.86, 0.88, 0.92, 0.80],
    ],
    roof: Soft,
    c_pillar: 0.45,
    pieces: &[
        // Slim swept-back headlamps on the wing tops, the wide low mouth, round-cornered tail lamps.
        pc((0.06, 0.42), (0.50, 0.60), (0.50, 0.90), Head, true),
        pc((-0.01, 0.05), (0.24, 0.40), (0.0, 0.52), Grille, false),
        pc((3.80, 3.93), (0.62, 0.72), (0.52, 0.86), Tail, true),
        pc((3.86, 3.93), (0.44, 0.56), (0.0, 0.25), Plate, false),
        pc((3.70, 3.93), (0.20, 0.36), (0.0, 0.88), Dark, false),
    ],
    exhausts: &[
        [0.52, 0.28, 0.04],
        [0.40, 0.28, 0.04],
        [-0.40, 0.28, 0.04],
        [-0.52, 0.28, 0.04],
    ],
    aero: &[],
};

const GTI: Def = Def {
    length: 4.287,
    width: 1.789,
    height: 1.457,
    wheelbase: 2.631,
    front_overhang: 0.90,
    axle_relative: true,
    body: &[
        [0.0, 0.18, 0.36, 0.60, 0.63, 0.85, 0.55],
        [0.5, 0.15, 0.32, 0.76, 0.80, 0.97, 0.72],
        [1.0, 0.15, 0.32, 0.84, 0.86, 1.00, 0.74],
        [1.25, 0.15, 0.32, 0.84, 0.86, 1.00, 0.74],
        [1.5, 0.15, 0.32, 0.84, 0.86, 1.00, 0.76],
        [1.75, 0.15, 0.32, 0.85, 0.87, 1.00, 0.78],
        [2.0, 0.16, 0.33, 0.87, 0.88, 1.00, 0.78],
        [2.5, 0.20, 0.38, 0.85, 0.88, 0.98, 0.78],
        [3.0, 0.24, 0.48, 0.78, 0.84, 0.92, 0.72],
    ],
    cabin: &[
        [1.15, 0.86, 0.86, 0.90, 0.88],
        [1.39, 0.86, 1.21, 0.90, 0.74],
        [1.64, 0.86, 1.225, 0.90, 0.74],
        [2.48, 0.87, 1.20, 0.92, 0.72],
        [2.8, 0.86, 0.93, 0.92, 0.80],
    ],
    roof: Paint,
    c_pillar: 0.55,
    pieces: &[
        // Headlamps either side of the slim upper grille with its red line, the big honeycomb lower grille.
        pc((0.0, 0.30), (0.72, 0.82), (0.48, 0.92), Head, true),
        pc((-0.01, 0.06), (0.73, 0.81), (0.0, 0.48), Grille, false),
        pc((-0.01, 0.07), (0.79, 0.805), (0.0, 0.95), Red, false),
        pc((-0.01, 0.08), (0.24, 0.52), (0.0, 0.80), Grille, false),
        pc((4.10, 4.30), (0.86, 0.96), (0.50, 0.96), Tail, true),
        pc((4.24, 4.30), (0.62, 0.76), (0.0, 0.28), Plate, false),
        pc((4.08, 4.30), (0.24, 0.40), (0.0, 0.88), Dark, false),
    ],
    exhausts: &[[0.52, 0.30, 0.045], [-0.52, 0.30, 0.045]],
    // Roof spoiler over the rear glass.
    aero: &[bx((3.96, 4.22), (-0.64, 0.64), (1.40, 1.45), Paint, false)],
};

const RX8: Def = Def {
    length: 4.435,
    width: 1.77,
    height: 1.34,
    wheelbase: 2.70,
    front_overhang: 0.90,
    axle_relative: true,
    body: &[
        [0.0, 0.20, 0.46, 0.60, 0.63, 0.82, 0.52],
        [0.4, 0.17, 0.36, 0.75, 0.75, 0.96, 0.68],
        [0.8, 0.17, 0.34, 0.85, 0.82, 1.00, 0.70],
        [1.0, 0.18, 0.34, 0.86, 0.83, 1.00, 0.70],
        [1.25, 0.24, 0.36, 0.90, 0.90, 0.99, 0.72],
        [1.6, 0.24, 0.36, 0.91, 0.91, 0.99, 0.76],
        [2.0, 0.24, 0.38, 0.95, 0.97, 1.00, 0.78],
        [2.5, 0.30, 0.45, 0.97, 0.99, 0.98, 0.76],
        [3.0, 0.42, 0.68, 0.88, 0.90, 0.90, 0.68],
    ],
    cabin: &[
        [1.31, 0.90, 0.90, 0.90, 0.88],
        [1.56, 0.90, 1.195, 0.90, 0.70],
        [1.70, 0.90, 1.225, 0.90, 0.70],
        [1.90, 0.93, 1.15, 0.92, 0.70],
        [2.22, 0.96, 1.0, 0.92, 0.80],
    ],
    roof: Paint,
    c_pillar: 0.35,
    pieces: &[
        pc((0.02, 0.38), (0.58, 0.68), (0.48, 0.92), Head, true),
        pc((-0.01, 0.06), (0.26, 0.48), (0.0, 0.55), Grille, false),
        // The vent behind the front wheel.
        pc((1.28, 1.52), (0.46, 0.60), (0.0, 0.0), Dark, true),
        pc((4.26, 4.44), (0.86, 0.95), (0.48, 0.92), Tail, true),
        pc((4.40, 4.44), (0.60, 0.74), (0.0, 0.28), Plate, false),
        pc((4.25, 4.44), (0.42, 0.56), (0.0, 0.88), Dark, false),
    ],
    exhausts: &[[0.50, 0.44, 0.045], [-0.50, 0.44, 0.045]],
    aero: &[],
};

const GT4: Def = Def {
    length: 4.456,
    width: 1.801,
    height: 1.269,
    wheelbase: 2.484,
    front_overhang: 1.0,
    axle_relative: true,
    body: &[
        [0.0, 0.14, 0.26, 0.42, 0.45, 0.80, 0.50],
        [0.5, 0.13, 0.26, 0.71, 0.68, 0.97, 0.66],
        [1.0, 0.13, 0.26, 0.82, 0.74, 1.00, 0.70],
        [1.1, 0.13, 0.27, 0.82, 0.80, 1.00, 0.72],
        [1.5, 0.13, 0.27, 0.78, 0.80, 0.97, 0.74],
        [1.8, 0.13, 0.28, 0.92, 0.88, 1.00, 0.78],
        [2.0, 0.15, 0.30, 0.99, 0.93, 1.00, 0.80],
        [2.5, 0.18, 0.34, 0.97, 0.98, 0.98, 0.78],
        [3.0, 0.23, 0.48, 0.76, 0.80, 0.88, 0.66],
    ],
    cabin: &[
        [1.10, 0.80, 0.80, 0.90, 0.88],
        [1.33, 0.80, 1.13, 0.90, 0.70],
        [1.53, 0.80, 1.225, 0.90, 0.70],
        [1.74, 0.84, 1.19, 0.92, 0.70],
        [1.91, 0.88, 1.03, 0.92, 0.80],
    ],
    roof: Paint,
    c_pillar: 0.25,
    pieces: &[
        // Headlamps on top of the high front wings, three big open intakes in the nose.
        pc((0.10, 0.48), (0.66, 0.76), (0.55, 0.92), Head, true),
        pc((-0.01, 0.08), (0.16, 0.38), (0.0, 0.30), Grille, false),
        pc((-0.01, 0.10), (0.16, 0.40), (0.42, 0.90), Grille, true),
        // Side intakes ahead of the rear wheels.
        pc((2.70, 3.12), (0.38, 0.66), (0.0, 0.0), Grille, true),
        // Full-width light strip, diffuser.
        pc((4.38, 4.47), (0.84, 0.90), (0.0, 0.95), Tail, false),
        pc((4.42, 4.47), (0.52, 0.64), (0.0, 0.26), Plate, false),
        pc((4.20, 4.47), (0.14, 0.34), (0.0, 0.90), Dark, false),
    ],
    exhausts: &[[0.10, 0.28, 0.05], [-0.10, 0.28, 0.05]],
    aero: &[
        // Fixed wing on swan-neck mounts, its end plates, the front splitter.
        bx((4.05, 4.36), (-0.80, 0.80), (1.14, 1.18), Carbon, false),
        bx((4.00, 4.38), (0.80, 0.84), (1.04, 1.20), Carbon, true),
        bx((4.10, 4.18), (0.30, 0.34), (0.90, 1.15), Carbon, true),
        bx((-0.03, 0.55), (-0.82, 0.82), (0.10, 0.13), Carbon, false),
    ],
};

const AMG: Def = Def {
    length: 4.546,
    width: 1.939,
    height: 1.288,
    wheelbase: 2.63,
    front_overhang: 0.86,
    axle_relative: true,
    body: &[
        [0.0, 0.23, 0.46, 0.74, 0.77, 0.84, 0.54],
        [0.5, 0.18, 0.34, 0.84, 0.86, 0.97, 0.70],
        [1.0, 0.17, 0.32, 0.88, 0.90, 1.00, 0.70],
        [1.3, 0.17, 0.32, 0.90, 0.91, 1.00, 0.72],
        [1.5, 0.17, 0.32, 0.88, 0.90, 0.98, 0.74],
        [1.75, 0.17, 0.32, 0.90, 0.92, 0.99, 0.78],
        [2.0, 0.18, 0.34, 0.96, 0.96, 1.00, 0.80],
        [2.5, 0.19, 0.38, 0.84, 0.86, 0.98, 0.76],
        [3.0, 0.19, 0.46, 0.77, 0.79, 0.88, 0.64],
    ],
    cabin: &[
        [1.35, 0.90, 0.90, 0.90, 0.88],
        [1.53, 0.90, 1.19, 0.90, 0.70],
        [1.62, 0.90, 1.225, 0.90, 0.70],
        [1.82, 0.92, 1.15, 0.92, 0.70],
        [2.15, 0.92, 0.94, 0.92, 0.80],
    ],
    roof: Paint,
    c_pillar: 0.30,
    pieces: &[
        // Long swept headlamps, the tall grille and the corner intakes, gills on the front wings.
        pc((0.08, 0.55), (0.66, 0.76), (0.52, 0.92), Head, true),
        pc((-0.01, 0.06), (0.30, 0.62), (0.0, 0.42), Grille, false),
        pc((-0.01, 0.10), (0.18, 0.34), (0.50, 0.88), Grille, true),
        pc((1.15, 1.42), (0.50, 0.64), (0.0, 0.0), Dark, true),
        pc((4.36, 4.56), (0.80, 0.88), (0.50, 0.94), Tail, true),
        pc((4.50, 4.56), (0.58, 0.70), (0.0, 0.26), Plate, false),
        pc((4.30, 4.56), (0.18, 0.38), (0.0, 0.90), Dark, false),
    ],
    exhausts: &[
        [0.55, 0.30, 0.045],
        [0.66, 0.30, 0.045],
        [-0.55, 0.30, 0.045],
        [-0.66, 0.30, 0.045],
    ],
    // The lip spoiler that rises out of the tail.
    aero: &[bx((4.32, 4.50), (-0.74, 0.74), (0.92, 0.96), Paint, false)],
};

const LFA: Def = Def {
    length: 4.505,
    width: 1.895,
    height: 1.22,
    wheelbase: 2.605,
    front_overhang: 0.92,
    axle_relative: true,
    body: &[
        [0.0, 0.13, 0.31, 0.52, 0.59, 0.80, 0.50],
        [0.3, 0.12, 0.29, 0.70, 0.74, 0.95, 0.66],
        [0.7, 0.13, 0.28, 0.81, 0.84, 1.00, 0.70],
        [1.0, 0.14, 0.28, 0.79, 0.86, 1.00, 0.70],
        [1.2, 0.16, 0.29, 0.87, 0.94, 0.99, 0.72],
        [1.5, 0.16, 0.29, 0.90, 0.90, 0.97, 0.74],
        [1.8, 0.16, 0.30, 0.94, 0.94, 1.00, 0.78],
        [2.0, 0.18, 0.32, 0.97, 1.00, 1.00, 0.80],
        [3.0, 0.31, 0.45, 0.87, 0.90, 0.90, 0.66],
    ],
    cabin: &[
        [1.20, 0.90, 0.94, 0.90, 0.88],
        [1.386, 0.90, 1.18, 0.90, 0.70],
        [1.61, 0.90, 1.225, 0.90, 0.70],
        [1.79, 0.94, 1.13, 0.92, 0.70],
        [1.935, 0.97, 1.02, 0.92, 0.80],
    ],
    roof: Carbon,
    c_pillar: 0.20,
    pieces: &[
        pc((0.06, 0.50), (0.58, 0.68), (0.52, 0.92), Head, true),
        pc((-0.01, 0.08), (0.14, 0.36), (0.0, 0.72), Grille, false),
        // Intakes behind the doors, rear radiator vents either side of the plate.
        pc((2.75, 3.20), (0.42, 0.62), (0.0, 0.0), Grille, true),
        pc((4.36, 4.51), (0.80, 0.88), (0.56, 0.94), Tail, true),
        pc((4.44, 4.51), (0.48, 0.74), (0.30, 0.74), Grille, true),
        pc((4.46, 4.51), (0.58, 0.70), (0.0, 0.24), Plate, false),
        pc((4.25, 4.51), (0.14, 0.34), (0.0, 0.90), Dark, false),
    ],
    exhausts: &[
        [0.0, 0.44, 0.045],
        [0.08, 0.36, 0.045],
        [-0.08, 0.36, 0.045],
    ],
    // The wing that rises at speed, and the splitter.
    aero: &[
        bx((4.22, 4.45), (-0.78, 0.78), (0.98, 1.01), Carbon, false),
        bx((-0.03, 0.45), (-0.84, 0.84), (0.09, 0.12), Carbon, false),
    ],
};

/// Linear interpolation between stations' columns at `x` (stations sorted by column 0).
fn lerp_at<const N: usize>(p: &[[f32; N]], x: f32) -> [f32; N] {
    if x <= p[0][0] {
        return p[0];
    }
    for w in p.windows(2) {
        if x <= w[1][0] {
            let t = (x - w[0][0]) / (w[1][0] - w[0][0]).max(1e-6);
            let mut o = [x; N];
            for j in 1..N {
                o[j] = w[0][j] + (w[1][j] - w[0][j]) * t;
            }
            return o;
        }
    }
    p[p.len() - 1]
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
    /// Add a flat face, wound to face away from `inside`.
    fn face(&mut self, mut q: Vec<Vec3>, col: Col, inside: Vec3) {
        let n = (q[1] - q[0]).cross(q[2] - q[0])
            + if q.len() == 4 {
                (q[2] - q[0]).cross(q[3] - q[0])
            } else {
                Vec3::ZERO
            };
        let mid = q.iter().copied().sum::<Vec3>() / q.len() as f32;
        if n.dot(mid - inside) < 0.0 {
            q.reverse();
        }
        let m = match col {
            Paint => &mut self.body,
            c if c.glows() => &mut self.lamps,
            _ => &mut self.trim,
        };
        if q.len() == 4 {
            m.quad([q[0], q[1], q[2], q[3]], col.rgb());
        } else {
            m.tri([q[0], q[1], q[2]], col.rgb());
        }
    }

    fn cuboid(&mut self, a: Vec3, b: Vec3, col: Col) {
        let (lo, hi) = (a.min(b), a.max(b));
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
            self.face(f.iter().map(|&i| p(i)).collect(), col, c);
        }
    }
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
struct Model {
    bytes: &'static [u8],
    length: f32,
    width: f32,
    height: f32,
}

fn modelled(which: Detailed) -> Option<Model> {
    let (bytes, length, width, height): (&'static [u8], f32, f32, f32) = match which {
        Detailed::Roadster => (include_bytes!("../assets/mx5.mesh"), 3.915, 1.735, 1.23),
        Detailed::HotHatch => (include_bytes!("../assets/gti.mesh"), 4.287, 1.789, 1.457),
        Detailed::Rotary => (include_bytes!("../assets/rx8.mesh"), 4.435, 1.77, 1.34),
        Detailed::FlatSix => (include_bytes!("../assets/gt4.mesh"), 4.456, 1.801, 1.269),
        Detailed::V8Gt => (include_bytes!("../assets/amg.mesh"), 4.546, 1.939, 1.288),
        Detailed::V10 => (include_bytes!("../assets/lfa.mesh"), 4.505, 1.895, 1.22),
    };
    Some(Model {
        bytes,
        length,
        width,
        height,
    })
}

/// Material classes in the order tools/blender writes them.
const MODEL_CLASSES: [Col; 14] = [
    Paint, Glass, Soft, Dark, Grille, Chrome, Plate, Under, Head, Tail, Red, Carbon, Satin, Caliper,
];

/// Read a modelled body: smooth normals across curves, sharp across creases, one mesh per draw group.
/// Bytes per vertex: three i16 millimetres, three i8 normal components, one class byte.
const STRIDE: usize = 10;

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
    let mut out = BodyMeshes {
        body: MeshData::default(),
        trim: MeshData::default(),
        lamps: MeshData::default(),
    };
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
            c if c.glows() => (2, &mut out.lamps),
            _ => (1, &mut out.trim),
        };
        let i = match slot[v] {
            Some((w, i)) if w == which => i,
            _ => {
                let p = pos_of(v) * s;
                let n = nrm_of(v) / s;
                let pos = Vec3::new(at.front_axle + p.x, p.y, at.ground + p.z);
                mesh.vertices.push(crate::mesh::Vertex {
                    pos: pos.to_array(),
                    normal: n.normalize_or_zero().to_array(),
                    color: col.rgb(),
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
pub fn build(which: Detailed, at: &Placement, fitted: u64) -> BodyMeshes {
    if let Some(m) = modelled(which) {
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
            }
        }
        return out;
    }
    let def = which.def();
    let sx = at.length / def.length;
    let half = at.width / 2.0;
    let hs = at.height / 1.225;
    let fo = def.front_overhang * sx;
    let ro = at.length - at.wheelbase - fo;
    let front_x = at.front_axle + fo;
    // Station column 0 to metres back from the bumper.
    let to_m = |u: f32| -> f32 {
        if !def.axle_relative {
            u * at.length
        } else if u <= 1.0 {
            u * fo
        } else if u <= 2.0 {
            fo + (u - 1.0) * at.wheelbase
        } else {
            fo + at.wheelbase + (u - 2.0) * ro
        }
    };
    let body: Vec<Station> = def
        .body
        .iter()
        .map(|s| {
            let mut s = *s;
            s[0] = to_m(s[0]);
            s
        })
        .collect();
    let cabin: Vec<Cabin> = def
        .cabin
        .iter()
        .map(|s| {
            let mut s = *s;
            s[0] = to_m(s[0]);
            s
        })
        .collect();
    let x_of = |m: f32| front_x - m;
    let z_of = |h: f32| at.ground + h * hs;
    let axles = [fo, fo + at.wheelbase];
    let arch_r = at.tyre_radius * 1.13;
    let mut out = BodyMeshes::default();

    // Lower body: dense stations, with extra ones round each arch, the lower edge lifted into a round arch over
    // each wheel.
    let mut xs: Vec<f32> = (0..=60).map(|i| at.length * i as f32 / 60.0).collect();
    for ax in axles {
        for k in -8..=8 {
            xs.push(ax + k as f32 / 8.0 * arch_r);
        }
    }
    xs.retain(|&m| (0.0..=at.length).contains(&m));
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let section = |m: f32| -> Station {
        let mut s = lerp_at(&body, m);
        for ax in axles {
            let dx = m - ax;
            if dx.abs() < arch_r {
                let arch = (at.tyre_radius + (arch_r * arch_r - dx * dx).sqrt()) / hs;
                s[1] = s[1].max(arch.min(s[3] - 0.08));
                s[2] = s[2].max((arch + 0.03).min(s[3] - 0.05));
            }
        }
        s
    };
    // Twelve points round the section, left side first: underside edge, sill, widest point, a slight roll-in
    // to the shoulder crease, the crease, the bonnet's edge; then the right side mirrored.
    let ring = |m: f32| -> Vec<Vec3> {
        let s = section(m);
        let (bottom, side, belt, top, bw, tw) = (s[1], s[2], s[3], s[4], s[5], s[6]);
        let x = x_of(m);
        let p = |y: f32, z: f32| Vec3::new(x, y * half, z_of(z));
        let left = [
            p(0.90 * bw, bottom),
            p(0.985 * bw, bottom + 0.06),
            p(bw, side),
            p(0.99 * bw, side + (belt - side) * 0.6),
            p(0.97 * bw, belt),
            p(tw, top),
        ];
        let mut r: Vec<Vec3> = left.to_vec();
        r.extend(left.iter().rev().map(|v| Vec3::new(v.x, -v.y, v.z)));
        r
    };
    let rings: Vec<Vec<Vec3>> = xs.iter().map(|&m| ring(m)).collect();
    let n = rings[0].len();
    for (w, xw) in rings.windows(2).zip(xs.windows(2)) {
        let (a, b) = (&w[0], &w[1]);
        let zc = (a[4].z + a[0].z) / 2.0;
        let inside = Vec3::new((a[0].x + b[0].x) / 2.0, 0.0, zc);
        for k in 0..n {
            let j = (k + 1) % n;
            // The closing edge from the left underside to the right one is the floor.
            let col = if k == n - 1 { Under } else { Paint };
            let _ = xw;
            out.face(vec![a[k], a[j], b[j], b[k]], col, inside);
        }
    }
    // Nose and tail caps.
    for (r, dir) in [(&rings[0], 1.0f32), (&rings[rings.len() - 1], -1.0)] {
        let c = r.iter().copied().sum::<Vec3>() / n as f32;
        for k in 0..n {
            out.face(vec![c, r[k], r[(k + 1) % n]], Paint, c - Vec3::X * dir);
        }
    }
    // Dark wheel-arch liners: the inside of each arch, so the wheel sits in shadow rather than open air.
    for ax in axles {
        for side in [-1.0f32, 1.0] {
            let seg = 10;
            for i in 0..seg {
                let a0 = std::f32::consts::PI * i as f32 / seg as f32;
                let a1 = std::f32::consts::PI * (i + 1) as f32 / seg as f32;
                let r = arch_r * 0.99;
                let pt = |a: f32, y: f32| {
                    Vec3::new(
                        x_of(ax + r * a.cos()),
                        y * side,
                        at.ground + at.tyre_radius + r * a.sin(),
                    )
                };
                let (yo, yi) = (half * 0.95, half * 0.55);
                out.face(
                    vec![pt(a0, yo), pt(a1, yo), pt(a1, yi), pt(a0, yi)],
                    Under,
                    Vec3::new(x_of(ax), side * half * 0.75, at.ground + at.tyre_radius),
                );
            }
        }
    }

    // Glasshouse: windscreen, roof, rear window, and side glass with pillars round it.
    let gring = |c: &Cabin| -> [Vec3; 4] {
        let x = x_of(c[0]);
        [
            Vec3::new(x, -c[3] * half, z_of(c[1])),
            Vec3::new(x, -c[4] * half, z_of(c[2])),
            Vec3::new(x, c[4] * half, z_of(c[2])),
            Vec3::new(x, c[3] * half, z_of(c[1])),
        ]
    };
    let last = cabin.len() - 2;
    for (i, w) in cabin.windows(2).enumerate() {
        let (a, b) = (gring(&w[0]), gring(&w[1]));
        let inside = Vec3::new((a[0].x + b[0].x) / 2.0, 0.0, (a[0].z + a[1].z) / 2.0 - 0.1);
        let top = if i == 0 || i == last { Glass } else { def.roof };
        out.face(vec![a[1], a[2], b[2], b[1]], top, inside);
        for (lo, hi) in [(0usize, 1usize), (3, 2)] {
            // Pillars: the windscreen and rear segments' sides are body; elsewhere a band of glass between a
            // narrow sill and the roof rail.
            let pillar_col = if def.roof == Soft && i > 0 {
                Soft
            } else {
                Paint
            };
            if i == 0 || i == last {
                out.face(vec![a[lo], a[hi], b[hi], b[lo]], pillar_col, inside);
                continue;
            }
            let lerp = |p: Vec3, q: Vec3, t: f32| p + (q - p) * t;
            let (s0, s1) = (0.12, 0.86);
            let quad = |t0: f32, t1: f32| {
                vec![
                    lerp(a[lo], a[hi], t0),
                    lerp(a[lo], a[hi], t1),
                    lerp(b[lo], b[hi], t1),
                    lerp(b[lo], b[hi], t0),
                ]
            };
            out.face(quad(0.0, s0), Paint, inside);
            out.face(quad(s1, 1.0), pillar_col, inside);
            // Behind the C-pillar line the side is body, not glass.
            let cut = cabin[cabin.len() - 1][0]
                - def.c_pillar
                - (cabin[last][0] - cabin[last + 1][0]).abs() * 0.0;
            let (xa, xb) = (w[0][0], w[1][0]);
            if xb <= cut {
                out.face(quad(s0, s1), Glass, inside);
            } else if xa >= cut {
                out.face(quad(s0, s1), pillar_col, inside);
            } else {
                let t = (cut - xa) / (xb - xa);
                let g = quad(s0, s1);
                let m0 = lerp(g[0], g[3], t);
                let m1 = lerp(g[1], g[2], t);
                out.face(vec![g[0], g[1], m1, m0], Glass, inside);
                out.face(vec![m0, m1, g[2], g[3]], pillar_col, inside);
            }
        }
    }

    // Pieces on the surface: lamps, grilles, intakes, plates. Each is a thin box hugging the body at its place.
    let hw_at = |m: f32, z: f32| -> f32 {
        let s = section(m);
        let zh = (z - at.ground) / hs;
        if zh <= s[3] {
            s[5] * half
        } else {
            let t = ((zh - s[3]) / (s[4] - s[3]).max(1e-3)).clamp(0.0, 1.0);
            (s[5] * 0.97 + (s[6] - s[5] * 0.97) * t) * half
        }
    };
    for p in def.pieces {
        let (m0, m1) = (p.x.0 * sx, p.x.1 * sx);
        let (z0, z1) = (
            at.ground + p.z.0 * at.height / def.height,
            at.ground + p.z.1 * at.height / def.height,
        );
        let hw = hw_at((m0 + m1) / 2.0, (z0 + z1) / 2.0);
        let sides: &[f32] = if p.pair { &[1.0, -1.0] } else { &[1.0] };
        for &sd in sides {
            if p.y == (0.0, 0.0) {
                // A side panel: sits on the flank.
                let (ya, yb) = (hw - 0.02, hw + p.proud);
                out.cuboid(
                    Vec3::new(x_of(m0), sd * ya, z0),
                    Vec3::new(x_of(m1), sd * yb, z1),
                    p.col,
                );
            } else {
                let (ya, yb) = (p.y.0 * hw, p.y.1 * hw);
                let (ya, yb) = if p.pair {
                    (sd * ya, sd * yb)
                } else {
                    (-yb, yb)
                };
                // Front pieces stand proud of the nose, rear ones of the tail, top ones of the bonnet.
                let front = m1 < at.length * 0.3;
                let (xa, xb) = if front {
                    (x_of(m0) + p.proud, x_of(m1))
                } else {
                    (x_of(m0), x_of(m1) - p.proud)
                };
                // Lamps on top of a wing rise just above its surface.
                // Headlamps always break through the wing top so they show from above and in front;
                // nothing hangs below the body's lower edge.
                let sm = section((m0 + m1) / 2.0);
                let top_h = z_of(sm[4]);
                let z1 = if p.col == Head { top_h + p.proud } else { z1 };
                let z0 = z0.max(z_of(sm[1]));
                out.cuboid(Vec3::new(xa, ya, z0), Vec3::new(xb, yb, z1), p.col);
            }
        }
    }

    // Door mirrors at the base of the windscreen.
    let mm = cabin[0][0] + 0.18;
    let mz = z_of(section(mm)[3]) + 0.08;
    for sd in [-1.0f32, 1.0] {
        let y0 = hw_at(mm, mz) * 0.92;
        out.cuboid(
            Vec3::new(x_of(mm), sd * y0, mz),
            Vec3::new(x_of(mm + 0.16), sd * (y0 + 0.16), mz + 0.1),
            Paint,
        );
        out.cuboid(
            Vec3::new(x_of(mm + 0.04), sd * (y0 + 0.12), mz + 0.01),
            Vec3::new(x_of(mm + 0.17), sd * (y0 + 0.155), mz + 0.09),
            Dark,
        );
    }
    // Tailpipes.
    for &[y, z, r] in def.exhausts {
        let nseg = 8;
        let z = at.ground + z * at.height / def.height;
        let ringp = |m: f32| -> Vec<Vec3> {
            (0..nseg)
                .map(|k| {
                    let a = std::f32::consts::TAU * k as f32 / nseg as f32;
                    Vec3::new(
                        x_of(m),
                        y * half / (def.width / 2.0) + r * a.cos(),
                        z + r * a.sin(),
                    )
                })
                .collect()
        };
        let (a, b) = (ringp(at.length - 0.2), ringp(at.length + 0.03));
        let axis = Vec3::new(x_of(at.length), y * half / (def.width / 2.0), z);
        for k in 0..nseg {
            let j = (k + 1) % nseg;
            out.face(vec![a[k], a[j], b[j], b[k]], Chrome, axis);
            out.face(
                vec![axis - Vec3::X * 0.03, b[k], b[j]],
                Grille,
                axis + Vec3::X,
            );
        }
    }
    // Wings, splitters and spoilers.
    for b in def.aero {
        let sides: &[f32] = if b.pair { &[1.0, -1.0] } else { &[1.0] };
        for &sd in sides {
            let ys = half / (def.width / 2.0);
            let (y0, y1) = (b.y.0 * ys * sd, b.y.1 * ys * sd);
            out.cuboid(
                Vec3::new(
                    x_of(b.x.0 * sx),
                    y0,
                    at.ground + b.z.0 * at.height / def.height,
                ),
                Vec3::new(
                    x_of(b.x.1 * sx),
                    y1,
                    at.ground + b.z.1 * at.height / def.height,
                ),
                b.col,
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_detailed_body_fits_its_car_and_has_glass_trim_and_lamps() {
        for which in Detailed::ALL {
            let d = which.def();
            let at = Placement {
                front_axle: 1.2,
                wheelbase: d.wheelbase,
                ground: -0.45,
                length: d.length,
                width: d.width,
                height: d.height,
                tyre_radius: 0.32,
            };
            let m = build(which, &at, 0);
            assert!(
                !m.trim.indices.is_empty() && !m.lamps.indices.is_empty(),
                "{which:?}"
            );
            let front = at.front_axle + d.front_overhang;
            for v in &m.body.vertices {
                let [x, _, z] = v.pos;
                assert!(
                    x <= front + 0.05 && x >= front - d.length - 0.05,
                    "{which:?} x {:?}",
                    v.pos
                );
                assert!(
                    z >= at.ground - 0.01 && z <= at.ground + d.height + 0.05,
                    "{which:?} z {:?}",
                    v.pos
                );
                assert!(v.normal.iter().all(|c| c.is_finite()));
            }
            // The body's widest point is the car's width.
            let w = m
                .body
                .vertices
                .iter()
                .map(|v| v.pos[1].abs())
                .fold(0.0f32, f32::max);
            assert!(w <= d.width / 2.0 + 0.2, "{which:?} half width {w}");
        }
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn every_modelled_body_uses_known_classes_and_sits_on_its_wheels() {
        for which in Detailed::ALL {
            let m = modelled(which).expect("every stock car is modelled");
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
