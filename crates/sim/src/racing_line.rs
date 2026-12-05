//! The ideal racing line for a car on a track, with where to brake, lift and accelerate.
//!
//! The path is the minimum-curvature line inside the track edges (a smooth line that uses the full width), and
//! the speed along it comes from the car's own limits: its cornering grip and braking measured by the robot
//! driver's test runs, and its engine power against drag. So the line and its braking points move when parts
//! change the car.

use apex_spec::{Track, Vehicle as Spec};

use crate::mode::Mode;
use crate::params::{ParamsError, VehicleParams};
use crate::validation;

const G: f64 = 9.81;
/// Air density for the drag and downforce terms, kg/m³ (matches `Environment::default`).
const RHO: f64 = 1.225;
/// How far the line keeps from the asphalt edge (half a car width plus a little), m.
const EDGE_MARGIN: f64 = 1.3;
/// Spacing of the finished line, m.
const SPACING: f64 = 2.0;

/// What the driver should be doing at a point of the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Full throttle.
    Accelerate,
    /// At the cornering limit or easing off: hold speed.
    Hold,
    /// On the brakes.
    Brake,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinePoint {
    pub pos: [f64; 2],
    /// Target speed, m/s.
    pub speed: f64,
    pub phase: Phase,
}

/// The car's limits the speed profile uses.
#[derive(Clone, Debug, PartialEq)]
pub struct CarLimits {
    pub mass: f64,
    /// Steady cornering acceleration without downforce, m/s².
    pub lateral: f64,
    /// Straight-line braking deceleration without drag, m/s².
    pub braking: f64,
    /// Peak engine power at the wheels, W.
    pub wheel_power: f64,
    /// Longest acceleration traction allows, m/s².
    pub traction: f64,
    pub drag_area: f64,
    /// Downforce area (negative lift), m².
    pub downforce_area: f64,
}

impl CarLimits {
    /// Measure the limits with the validation runs (realistic mode, no assists).
    pub fn from_spec(spec: &Spec) -> Result<Self, ParamsError> {
        Self::from_spec_in(spec, crate::world::Environment::default())
    }

    /// Measure the limits in other conditions (on a wet road the car is measured wet).
    pub fn from_spec_in(spec: &Spec, env: crate::world::Environment) -> Result<Self, ParamsError> {
        let p = VehicleParams::from_spec(spec)?;
        let brake = validation::braking_in(spec, Mode::Realistic, env)?;
        let corner = validation::cornering_in(spec, Mode::Realistic, 60.0, 2, env)?;
        let v0: f64 = 100.0 / 3.6;
        let e = &p.engine;
        let mut peak: f64 = 0.0;
        let mut rpm = e.idle_rpm;
        while rpm <= e.redline_rpm {
            peak = peak.max(e.full_torque(rpm) * rpm * std::f64::consts::TAU / 60.0);
            rpm += 50.0;
        }
        // Load on the driven axle limits traction, and accelerating moves load rearward by a h / L of the
        // weight: a rear-drive car gains traction as it squats, a front-drive car loses some. With grip mu on the
        // driven axle's load m g (s + k a h / (g L)), a = mu g s / (1 - k mu h / L), k = +1 rear, -1 front.
        let front_share = p.cg_to_rear / p.wheelbase;
        let (driven_share, k) = match p.transmission.driven_axle {
            apex_spec::Axle::Front => (front_share, -1.0),
            apex_spec::Axle::Rear => (1.0 - front_share, 1.0),
        };
        let lateral = corner.max_lateral_g * G;
        let mu = lateral / G * 1.1;
        let transfer = (1.0 - k * mu * p.cg_height / p.wheelbase).max(0.5);
        Ok(Self {
            mass: p.mass,
            lateral,
            braking: (v0 * v0 / (2.0 * brake.distance_m.max(1.0))).max(lateral * 0.7),
            wheel_power: peak * p.transmission.efficiency,
            traction: mu * G * driven_share / transfer,
            drag_area: p.aero.drag_area,
            downforce_area: -(p.aero.lift_area_front + p.aero.lift_area_rear),
        })
    }

    fn grip_scale(&self, v: f64) -> f64 {
        (1.0 + 0.5 * RHO * self.downforce_area * v * v / (self.mass * G)).max(0.5)
    }

    fn drag(&self, v: f64) -> f64 {
        0.5 * RHO * self.drag_area * v * v / self.mass
    }
}

/// The time to drive a closed `line` at its target speeds, s (a flying lap: the car is already at speed).
pub fn lap_time(line: &[LinePoint]) -> f64 {
    let n = line.len();
    (0..n)
        .map(|i| {
            let (a, b) = (&line[i], &line[(i + 1) % n]);
            dist(a.pos, b.pos) / ((a.speed + b.speed) / 2.0).max(0.5)
        })
        .sum()
}

/// The racing line around `track` for a car with `limits`, about every 2 m from the start line.
pub fn racing_line(track: &Track, limits: &CarLimits) -> Vec<LinePoint> {
    let centre = track.centreline(SPACING);
    let n = centre.len();
    if n < 8 {
        return Vec::new();
    }
    let room = (track.width_m / 2.0 - EDGE_MARGIN).max(0.0);
    let offsets = min_curvature_offsets(track, room);
    let pos: Vec<[f64; 2]> = centre
        .iter()
        .zip(&offsets)
        .map(|(c, w)| [c.pos[0] - c.dir[1] * w, c.pos[1] + c.dir[0] * w])
        .collect();

    // Curvature of the line, from points a few metres apart, then lightly smoothed.
    let k = 3;
    let raw: Vec<f64> = (0..n)
        .map(|i| menger(pos[(i + n - k) % n], pos[i], pos[(i + k) % n]))
        .collect();
    let kappa: Vec<f64> = (0..n)
        .map(|i| (raw[(i + n - 1) % n] + 2.0 * raw[i] + raw[(i + 1) % n]) / 4.0)
        .collect();
    let ds: Vec<f64> = (0..n).map(|i| dist(pos[i], pos[(i + 1) % n])).collect();
    // Hills: how much of the car's weight presses it into the road at speed `v` (less over a crest, more in a
    // dip, a little less on any slope), and the pull of gravity along the road.
    let load = |v: f64, i: usize| {
        let c = &centre[i];
        let cos = 1.0 / (1.0 + c.grade * c.grade).sqrt();
        (cos + v * v * c.vertical_curvature / G).max(0.05)
    };
    let downhill = |i: usize| {
        let g = centre[i].grade;
        -G * g / (1.0 + g * g).sqrt()
    };

    // Cornering limit at each point (downforce raises it with speed, so iterate a few times).
    let v_cap = 120.0;
    let corner_limit = |i: usize| {
        let mut v = v_cap;
        for _ in 0..12 {
            v = (limits.lateral * limits.grip_scale(v) * load(v, i) / kappa[i].abs().max(1e-6))
                .sqrt()
                .min(v_cap);
        }
        v
    };
    let vmax: Vec<f64> = (0..n).map(corner_limit).collect();
    // What is left of the grip for speeding up or slowing down at speed `v` (friction circle), as a share of the
    // flat-ground grip.
    let spare = |v: f64, i: usize| {
        let lat = v * v * kappa[i].abs();
        let cap = limits.lateral * limits.grip_scale(v) * load(v, i);
        (1.0 - (lat / cap).powi(2)).max(0.0).sqrt()
    };

    // Start both passes at the slowest corner, where the speed is known, and go round twice so the loop closes.
    let start = (0..n)
        .min_by(|&a, &b| vmax[a].total_cmp(&vmax[b]))
        .unwrap_or(0);
    let mut fwd = vmax.clone();
    for step in 0..2 * n {
        let i = (start + step) % n;
        let j = (i + 1) % n;
        let v = fwd[i];
        let power = limits.wheel_power / (limits.mass * v.max(1.0));
        let a = (limits.traction * limits.grip_scale(v) * load(v, i)).min(power) * spare(v, i)
            - limits.drag(v)
            + downhill(i);
        // On the flat a car at its top speed holds it; uphill it can slow.
        let a = a.max(downhill(i).min(0.0));
        fwd[j] = fwd[j].min((v * v + 2.0 * a * ds[i]).max(1.0).sqrt());
    }
    let mut speed = fwd.clone();
    for step in 0..2 * n {
        let j = (start + 2 * n - step) % n;
        let i = (j + n - 1) % n;
        let v = speed[j];
        let a = (limits.braking * limits.grip_scale(v) * load(v, j) * spare(v, j) + limits.drag(v)
            - downhill(j))
        .max(0.5);
        speed[i] = speed[i].min((v * v + 2.0 * a * ds[i]).sqrt());
    }

    (0..n)
        .map(|i| {
            let dv = speed[(i + 1) % n] - speed[i];
            // Braking where the speed is held down by the corner ahead; flat out where the engine is the limit;
            // otherwise at the cornering limit, holding speed.
            let phase = if speed[i] < fwd[i] - 0.3 && dv < 0.0 {
                Phase::Brake
            } else if speed[i] < vmax[i] * 0.94 {
                Phase::Accelerate
            } else {
                Phase::Hold
            };
            LinePoint {
                pos: pos[i],
                speed: speed[i],
                phase,
            }
        })
        .collect()
}

/// Lateral offsets (left positive) from the 2 m centreline that make the smoothest line within `room` of it.
///
/// Minimises the summed squared second difference of the line (its curvature) by Gauss-Seidel, on coarse grids
/// first so whole corners settle quickly, then on finer ones.
fn min_curvature_offsets(track: &Track, room: f64) -> Vec<f64> {
    let fine = track.centreline(SPACING);
    let length = fine.last().map_or(0.0, |p| p.s + dist(p.pos, fine[0].pos));
    let mut prev: Option<(Vec<f64>, f64)> = None; // offsets and their spacing
    for spacing in [32.0, 16.0, 8.0, 4.0, SPACING] {
        let c = track.centreline(spacing);
        let n = c.len();
        let h = length / n as f64;
        let mut w: Vec<f64> = match &prev {
            Some((pw, ph)) => (0..n).map(|i| sample(pw, *ph, i as f64 * h)).collect(),
            None => vec![0.0; n],
        };
        if n >= 5 {
            let normal: Vec<[f64; 2]> = c.iter().map(|p| [-p.dir[1], p.dir[0]]).collect();
            let base: Vec<[f64; 2]> = c.iter().map(|p| p.pos).collect();
            let sweeps = if spacing <= SPACING { 150 } else { 400 };
            for _ in 0..sweeps {
                for i in 0..n {
                    w[i] = relax(i, &w, &base, &normal).clamp(-room, room);
                }
            }
        }
        prev = Some((w, h));
    }
    let (w, h) = prev.unwrap_or_default();
    (0..fine.len()).map(|i| sample(&w, h, fine[i].s)).collect()
}

/// The offset at `i` that minimises the curvature terms touching it, given its neighbours.
fn relax(i: usize, w: &[f64], base: &[[f64; 2]], normal: &[[f64; 2]]) -> f64 {
    let n = w.len();
    let at = |k: isize| {
        let j = (i as isize + k).rem_euclid(n as isize) as usize;
        [
            base[j][0] + normal[j][0] * w[j],
            base[j][1] + normal[j][1] * w[j],
        ]
    };
    let ni = normal[i];
    let bi = base[i];
    // Second differences at i-1, i, i+1 are linear in w_i: d = r + c * ni * w_i. Minimise the sum of |d|².
    let (pm2, pm1, pp1, pp2) = (at(-2), at(-1), at(1), at(2));
    let mut num = 0.0;
    let mut den = 0.0;
    for (r, c) in [
        (
            [pm2[0] - 2.0 * pm1[0] + bi[0], pm2[1] - 2.0 * pm1[1] + bi[1]],
            1.0,
        ),
        (
            [pm1[0] - 2.0 * bi[0] + pp1[0], pm1[1] - 2.0 * bi[1] + pp1[1]],
            -2.0,
        ),
        (
            [bi[0] - 2.0 * pp1[0] + pp2[0], bi[1] - 2.0 * pp1[1] + pp2[1]],
            1.0,
        ),
    ] {
        num += c * (r[0] * ni[0] + r[1] * ni[1]);
        den += c * c;
    }
    -num / den
}

/// Linear interpolation of a closed loop of values spaced `h` apart, at distance `s`.
fn sample(w: &[f64], h: f64, s: f64) -> f64 {
    let n = w.len();
    if n == 0 {
        return 0.0;
    }
    let x = s / h;
    let i = x.floor() as usize;
    let t = x - i as f64;
    w[i % n] * (1.0 - t) + w[(i + 1) % n] * t
}

fn menger(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let d = dist(a, b) * dist(b, c) * dist(a, c);
    if d < 1e-9 {
        0.0
    } else {
        2.0 * cross / d
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load() -> (Spec, Track) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let car = apex_spec::parse_vehicle(
            &std::fs::read_to_string(format!("{root}/vehicles/mx5-nd2.json")).unwrap(),
        )
        .unwrap();
        let track = apex_spec::parse_track(
            &std::fs::read_to_string(format!("{root}/tracks/test-loop.json")).unwrap(),
        )
        .unwrap();
        (car, track)
    }

    #[test]
    fn line_stays_on_track_and_brakes_before_corners() {
        let (car, track) = load();
        let limits = CarLimits::from_spec(&car).unwrap();
        let line = racing_line(&track, &limits);
        let centre = track.centreline(SPACING);
        assert_eq!(line.len(), centre.len());
        let hw = track.width_m / 2.0;
        for (p, c) in line.iter().zip(&centre) {
            assert!(
                dist(p.pos, c.pos) <= hw - EDGE_MARGIN + 0.01,
                "line leaves the track"
            );
            assert!(p.speed > 5.0 && p.speed < 100.0, "speed {}", p.speed);
        }
        let count = |ph| line.iter().filter(|p| p.phase == ph).count();
        assert!(
            count(Phase::Brake) > 10 && count(Phase::Accelerate) > 10,
            "{} {} {}",
            count(Phase::Brake),
            count(Phase::Hold),
            count(Phase::Accelerate)
        );
        // The line uses the track: it reaches near both edges somewhere.
        let (mut l, mut r) = (0.0f64, 0.0f64);
        for (p, c) in line.iter().zip(&centre) {
            let off = (p.pos[0] - c.pos[0]) * -c.dir[1] + (p.pos[1] - c.pos[1]) * c.dir[0];
            l = l.max(off);
            r = r.min(off);
        }
        assert!(l > 2.0 && r < -2.0, "offsets {l} {r}");
        // Every braking zone ends in a slower corner.
        for i in 0..line.len() {
            let j = (i + 1) % line.len();
            if line[i].phase == Phase::Brake {
                assert!(line[j].speed < line[i].speed);
            }
        }
    }

    #[test]
    fn more_power_and_grip_mean_more_speed() {
        let (car, track) = load();
        let base = CarLimits::from_spec(&car).unwrap();
        let fast = CarLimits {
            wheel_power: base.wheel_power * 2.0,
            lateral: base.lateral * 1.2,
            braking: base.braking * 1.2,
            traction: base.traction * 1.2,
            ..base.clone()
        };
        let avg = |l: &CarLimits| {
            let line = racing_line(&track, l);
            line.iter().map(|p| p.speed).sum::<f64>() / line.len() as f64
        };
        assert!(avg(&fast) > avg(&base) * 1.08);
    }

    #[test]
    fn hills_change_the_speeds() {
        let (car, _) = load();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let hilly = apex_spec::parse_track(
            &std::fs::read_to_string(format!("{root}/tracks/hill-loop.json")).unwrap(),
        )
        .unwrap();
        let mut flat = hilly.clone();
        flat.heights_m.clear();
        let limits = CarLimits::from_spec(&car).unwrap();
        let (h, f) = (racing_line(&hilly, &limits), racing_line(&flat, &limits));
        assert_eq!(h.len(), f.len());
        let centre = hilly.centreline(SPACING);
        // Slower than flat somewhere on the climb or over the crest, quicker somewhere downhill.
        let slower = (0..h.len()).any(|i| centre[i].grade > 0.03 && h[i].speed < f[i].speed - 1.0);
        let quicker =
            (0..h.len()).any(|i| centre[i].grade < -0.03 && h[i].speed > f[i].speed + 1.0);
        assert!(slower && quicker, "slower {slower} quicker {quicker}");
    }
}
