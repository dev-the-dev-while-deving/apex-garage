//! Car-to-car contact: two cars touching push each other apart with an impulse.
//!
//! Each car's footprint is a rectangle round its centre of gravity, turned with its heading. When two footprints
//! overlap (and the cars are at about the same height) the deepest overlap gives a contact normal and point. A
//! single impulse along the normal stops the cars closing, with a little bounce, and a friction impulse across it
//! (rubbing paint, limited by the push) slows the sliding. The cars are also moved apart by most of the overlap.
//!
//! The result is a [`Kick`] for each car: a change of position, velocity and spin, applied at once. It is a pure
//! function of the two cars' states, so the race server and every browser that applies the same kick at the same
//! tick stay in step.

use glam::DVec3;

use crate::ground::Ground;
use crate::vehicle::Vehicle;

/// Bounce: share of the closing speed given back. Car bodies crumple and scrape, so it is small.
pub const RESTITUTION: f64 = 0.2;
/// Friction between the bodies where they touch.
pub const BODY_FRICTION: f64 = 0.35;
/// Cars further apart in height than this don't touch (a bridge, a crest), m.
const HEIGHT_GAP: f64 = 1.2;
/// Overlap left in place, so resting contact doesn't jitter, m.
const SLOP: f64 = 0.01;
/// Bounce off a barrier. Estimated: tyre walls and energy-absorbing barriers give back little.
pub const WALL_RESTITUTION: f64 = 0.15;
/// Friction of a car scraping along a barrier. Estimated (painted steel and concrete against bodywork).
pub const WALL_FRICTION: f64 = 0.5;

/// A sudden change to a car's motion from a contact.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kick {
    /// Move, m.
    pub dpos: DVec3,
    /// Change of velocity, m/s.
    pub dvel: DVec3,
    /// Change of angular velocity (world frame), rad/s.
    pub dang: DVec3,
}

impl Kick {
    pub fn to_array(&self) -> [f64; 9] {
        let (p, v, w) = (self.dpos, self.dvel, self.dang);
        [p.x, p.y, p.z, v.x, v.y, v.z, w.x, w.y, w.z]
    }

    pub fn from_slice(a: &[f64]) -> Option<Self> {
        if a.len() < 9 || a.iter().take(9).any(|v| !v.is_finite()) {
            return None;
        }
        Some(Self {
            dpos: DVec3::new(a[0], a[1], a[2]),
            dvel: DVec3::new(a[3], a[4], a[5]),
            dang: DVec3::new(a[6], a[7], a[8]),
        })
    }
}

/// Half length and half width of a car's footprint, m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    pub half_length: f64,
    pub half_width: f64,
}

impl Footprint {
    /// From a vehicle spec's body length and width. `None` without a body.
    pub fn from_spec(spec: &apex_spec::Vehicle) -> Option<Self> {
        match spec.component("body")? {
            apex_spec::Component::Body {
                length_m, width_m, ..
            } => Some(Self {
                half_length: length_m.v / 2.0,
                half_width: width_m.v / 2.0,
            }),
            _ => None,
        }
    }
}

/// Where two footprints overlap: depth, normal (from `a` towards `b`) and contact point, or `None`.
#[allow(clippy::too_many_arguments)]
fn touch(
    pa: DVec3,
    ua: DVec3,
    fa: Footprint,
    pb: DVec3,
    ub: DVec3,
    fb: Footprint,
) -> Option<(f64, DVec3, DVec3)> {
    if (pa.z - pb.z).abs() > HEIGHT_GAP {
        return None;
    }
    let (va, vb) = (DVec3::Z.cross(ua), DVec3::Z.cross(ub));
    let d = DVec3::new(pb.x - pa.x, pb.y - pa.y, 0.0);
    let reach = fa.half_length.hypot(fa.half_width) + fb.half_length.hypot(fb.half_width);
    if d.length() > reach {
        return None;
    }
    // Separating axes: the four edge directions. Keep the one with the least overlap.
    let radius = |f: Footprint, u: DVec3, v: DVec3, axis: DVec3| {
        f.half_length * u.dot(axis).abs() + f.half_width * v.dot(axis).abs()
    };
    let mut best: Option<(f64, DVec3)> = None;
    for axis in [ua, va, ub, vb] {
        let overlap = radius(fa, ua, va, axis) + radius(fb, ub, vb, axis) - d.dot(axis).abs();
        if overlap <= 0.0 {
            return None;
        }
        if best.is_none_or(|(o, _)| overlap < o) {
            best = Some((overlap, axis));
        }
    }
    let (depth, axis) = best?;
    // From a towards b.
    let n = if d.dot(axis) < 0.0 { -axis } else { axis };
    // Contact point: midway between the corner of each car that reaches furthest into the other.
    let corners = |p: DVec3, f: Footprint, u: DVec3, v: DVec3| {
        [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)]
            .map(|(s, t)| p + u * (s * f.half_length) + v * (t * f.half_width))
    };
    let deepest = |cs: [DVec3; 4], dir: DVec3| {
        cs.into_iter()
            .max_by(|x, y| x.dot(dir).total_cmp(&y.dot(dir)))
            .unwrap_or(DVec3::ZERO)
    };
    let ca = deepest(corners(pa, fa, ua, va), n);
    let cb = deepest(corners(pb, fb, ub, vb), -n);
    let mut point = (ca + cb) * 0.5;
    point.z = (pa.z + pb.z) * 0.5;
    Some((depth, n, point))
}

fn flat(v: DVec3) -> DVec3 {
    DVec3::new(v.x, v.y, 0.0).normalize_or(DVec3::X)
}

/// The kicks for cars `a` and `b` if they touch.
pub fn collide(a: &Vehicle, fa: Footprint, b: &Vehicle, fb: Footprint) -> Option<(Kick, Kick)> {
    let (pa, pb) = (a.body.pos, b.body.pos);
    let (depth, n, point) = touch(pa, flat(a.forward()), fa, pb, flat(b.forward()), fb)?;
    let (ra, rb) = (point - pa, point - pb);
    let (ia, ib) = (
        a.body.inertia_world().inverse(),
        b.body.inertia_world().inverse(),
    );
    let (ma, mb) = (1.0 / a.body.mass, 1.0 / b.body.mass);
    // How hard the pair resists an impulse along a direction at the contact point.
    let k = |dir: DVec3| {
        ma + mb + dir.dot((ia * ra.cross(dir)).cross(ra)) + dir.dot((ib * rb.cross(dir)).cross(rb))
    };
    let rel = b.body.point_velocity(point) - a.body.point_velocity(point);
    let closing = rel.dot(n);
    let mut impulse = DVec3::ZERO;
    if closing < 0.0 {
        let j = -(1.0 + RESTITUTION) * closing / k(n);
        let slide = rel - n * closing;
        let slide = DVec3::new(slide.x, slide.y, 0.0);
        let t = slide.normalize_or_zero();
        let jt = if t == DVec3::ZERO {
            0.0
        } else {
            (-slide.length() / k(t)).max(-BODY_FRICTION * j)
        };
        impulse = n * j + t * jt;
    }
    let push = (depth - SLOP).max(0.0) * 0.8 / (ma + mb);
    let kick_a = Kick {
        dpos: -n * push * ma,
        dvel: -impulse * ma,
        dang: ia * ra.cross(-impulse),
    };
    let kick_b = Kick {
        dpos: n * push * mb,
        dvel: impulse * mb,
        dang: ib * rb.cross(impulse),
    };
    Some((kick_a, kick_b))
}

/// A car `v` (footprint `f`) against a vehicle that only moves along its path (road traffic): at `pos`, facing
/// `heading`, moving at `vel`, of `mass` (it neither turns nor bounces). Returns the car's kick and the change of
/// the other vehicle's velocity, if they touch.
pub fn obstacle(
    v: &Vehicle,
    f: Footprint,
    pos: DVec3,
    heading: f64,
    vel: DVec3,
    fo: Footprint,
    mass: f64,
) -> Option<(Kick, DVec3)> {
    let pa = v.body.pos;
    let uo = DVec3::new(heading.cos(), heading.sin(), 0.0);
    let (depth, n, point) = touch(pa, flat(v.forward()), f, pos, uo, fo)?;
    let ra = point - pa;
    let ia = v.body.inertia_world().inverse();
    let (ma, mb) = (1.0 / v.body.mass, 1.0 / mass);
    let k = |dir: DVec3| ma + mb + dir.dot((ia * ra.cross(dir)).cross(ra));
    let rel = vel - v.body.point_velocity(point);
    let closing = rel.dot(n);
    let mut impulse = DVec3::ZERO;
    if closing < 0.0 {
        let j = -(1.0 + RESTITUTION) * closing / k(n);
        let slide = rel - n * closing;
        let slide = DVec3::new(slide.x, slide.y, 0.0);
        let t = slide.normalize_or_zero();
        let jt = if t == DVec3::ZERO {
            0.0
        } else {
            (-slide.length() / k(t)).max(-BODY_FRICTION * j)
        };
        impulse = n * j + t * jt;
    }
    let push = (depth - SLOP).max(0.0) * 0.8 / (ma + mb);
    Some((
        Kick {
            dpos: -n * push * ma,
            dvel: -impulse * ma,
            dang: ia * ra.cross(-impulse),
        },
        impulse * mb,
    ))
}

/// The kick from a barrier (see [`Ground::wall`]) on a car with footprint `f`, if it is touching one: the car's
/// corners and the middles of its ends are checked, and the deepest one through the wall takes an impulse that
/// stops it going further in (with a small bounce), friction along the wall, and a push back out.
pub fn wall(v: &Vehicle, f: Footprint, ground: &dyn Ground) -> Option<Kick> {
    let p = v.body.pos;
    let flat = |d: DVec3| DVec3::new(d.x, d.y, 0.0).normalize_or(DVec3::X);
    let u = flat(v.forward());
    let side = DVec3::Z.cross(u);
    let mut deepest: Option<(f64, DVec3, DVec3)> = None;
    for (s, t) in [
        (1.0, 1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (-1.0, -1.0),
        (1.0, 0.0),
        (-1.0, 0.0),
    ] {
        let q = p + u * (s * f.half_length) + side * (t * f.half_width);
        if let Some((depth, n)) = ground.wall(q.x, q.y, p.z) {
            if deepest.is_none_or(|(d, _, _)| depth > d) {
                deepest = Some((depth, n, q));
            }
        }
    }
    let (depth, n, point) = deepest?;
    let r = point - p;
    let inv_i = v.body.inertia_world().inverse();
    let m = 1.0 / v.body.mass;
    let k = |dir: DVec3| m + dir.dot((inv_i * r.cross(dir)).cross(r));
    let vel = v.body.point_velocity(point);
    let closing = vel.dot(n);
    let mut impulse = DVec3::ZERO;
    if closing < 0.0 {
        let j = -(1.0 + WALL_RESTITUTION) * closing / k(n);
        let slide = vel - n * closing;
        let slide = DVec3::new(slide.x, slide.y, 0.0);
        let t = slide.normalize_or_zero();
        let jt = if t == DVec3::ZERO {
            0.0
        } else {
            (-slide.length() / k(t)).max(-WALL_FRICTION * j)
        };
        impulse = n * j + t * jt;
    }
    Some(Kick {
        dpos: n * (depth - SLOP).max(0.0),
        dvel: impulse * m,
        dang: inv_i * r.cross(impulse),
    })
}
