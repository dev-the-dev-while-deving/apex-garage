//! Drive cycles: a robot driver follows a standard speed trace on flat ground, shifting for economy, and the
//! energy ledger gives fuel per distance. This is how the game puts a number on a design's efficiency, and the
//! same run is what the server repeats to check an efficiency leaderboard entry.
//!
//! The cycle is the NEDC (UNECE Regulation 83, Annex 4a): four elementary urban cycles (ECE-15) and one
//! extra-urban cycle (EUDC), 1,180 s and about 11 km. Its gear-change periods hold the speed. Manufacturers
//! published NEDC figures for every car sold in Europe until 2018, which gives real numbers to compare against.

use apex_spec::Vehicle as Spec;
use serde::{Deserialize, Serialize};

use crate::controls::Controls;
use crate::energy::EnergyLedger;
use crate::ground::FlatGround;
use crate::mode::Mode;
use crate::params::ParamsError;
use crate::world::{Environment, World};

/// A speed trace: from standstill, each step is (duration s, speed km/h at its end), linear in between.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub name: &'static str,
    steps: Vec<(f64, f64)>,
}

/// One ECE-15 elementary urban cycle (195 s).
const ECE15: &[(f64, f64)] = &[
    (11.0, 0.0),
    (4.0, 15.0),
    (8.0, 15.0),
    (2.0, 10.0),
    (3.0, 0.0),
    (21.0, 0.0),
    (5.0, 15.0),
    (2.0, 15.0),
    (5.0, 32.0),
    (24.0, 32.0),
    (8.0, 10.0),
    (3.0, 0.0),
    (21.0, 0.0),
    (5.0, 15.0),
    (2.0, 15.0),
    (9.0, 35.0),
    (2.0, 35.0),
    (8.0, 50.0),
    (12.0, 50.0),
    (8.0, 35.0),
    (13.0, 35.0),
    (2.0, 32.0),
    (7.0, 10.0),
    (3.0, 0.0),
    (7.0, 0.0),
];

/// The extra-urban cycle (400 s).
const EUDC: &[(f64, f64)] = &[
    (20.0, 0.0),
    (5.0, 15.0),
    (2.0, 15.0),
    (9.0, 35.0),
    (2.0, 35.0),
    (8.0, 50.0),
    (2.0, 50.0),
    (13.0, 70.0),
    (50.0, 70.0),
    (8.0, 50.0),
    (69.0, 50.0),
    (13.0, 70.0),
    (50.0, 70.0),
    (35.0, 100.0),
    (30.0, 100.0),
    (20.0, 120.0),
    (10.0, 120.0),
    (16.0, 80.0),
    (8.0, 50.0),
    (10.0, 0.0),
    (20.0, 0.0),
];

impl Trace {
    /// The New European Driving Cycle: 4 × ECE-15 then the EUDC.
    pub fn nedc() -> Self {
        let mut steps = Vec::new();
        for _ in 0..4 {
            steps.extend_from_slice(ECE15);
        }
        steps.extend_from_slice(EUDC);
        Trace {
            name: "NEDC",
            steps,
        }
    }

    pub fn duration(&self) -> f64 {
        self.steps.iter().map(|s| s.0).sum()
    }

    /// Target speed at time `t`, m/s.
    pub fn speed(&self, t: f64) -> f64 {
        let (mut t0, mut v0) = (0.0, 0.0);
        for &(d, v1) in &self.steps {
            if t <= t0 + d {
                return (v0 + (v1 - v0) * ((t - t0) / d).clamp(0.0, 1.0)) / 3.6;
            }
            t0 += d;
            v0 = v1;
        }
        v0 / 3.6
    }

    /// Distance the trace covers, m.
    pub fn distance(&self) -> f64 {
        let mut v0 = 0.0;
        self.steps
            .iter()
            .map(|&(d, v1)| {
                let s = 0.5 * (v0 + v1) / 3.6 * d;
                v0 = v1;
                s
            })
            .sum()
    }
}

/// The result of driving a cycle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CycleRun {
    pub cycle: String,
    pub duration_s: f64,
    pub distance_m: f64,
    pub fuel_l: f64,
    pub litres_per_100km: f64,
    /// Fuel energy per kilometre, MJ: comparable across fuels and, later, other power sources.
    pub mj_per_km: f64,
    /// How closely the robot followed the trace: root-mean-square and worst speed error, km/h.
    pub rms_error_kmh: f64,
    pub max_error_kmh: f64,
    /// Seconds spent more than 2 km/h off the trace (the regulation's tolerance band).
    pub off_trace_s: f64,
    pub energy: EnergyLedger,
}

/// Highest engine speed the robot shifts up at when it can, rpm above idle (6-speed and fewer).
const UPSHIFT_ABOVE_IDLE: f64 = 1_300.0;
/// Lower cruise upshift threshold for 7+ speed gearboxes (modern 7-speed DCT/auto economy shift maps), rpm above idle.
const UPSHIFT_ABOVE_IDLE_MULTI_GEAR: f64 = 650.0;
/// Lowest engine speed it lets the engine lug at before shifting down, rpm above idle.
const DOWNSHIFT_ABOVE_IDLE: f64 = 300.0;

/// Drive `trace` in `mode` on flat ground with no wind. The robot looks half a second ahead, shifts up as soon
/// as the next gear keeps the engine comfortably above idle and down when it lugs or runs out of pedal, coasts
/// with the fuel cut when it is ahead of the trace, and brakes only when coasting isn't enough.
pub fn drive(spec: &Spec, mode: Mode, trace: &Trace) -> Result<CycleRun, ParamsError> {
    let mut world = World::new(Box::new(FlatGround::default()), Environment::default());
    let id = world.add_spec(spec, mode, 0.0, 0.0, 0.0)?;
    for _ in 0..1500 {
        world.substep_once();
    }
    let env = world.env;
    world.vehicle_mut(id).reset_energy(&env);
    let dt = world.substep;
    let total = trace.duration();
    let mut t = 0.0;
    let mut integral: f64 = 0.0;
    let mut pedal: f64 = 0.0;
    let mut saturated = 0.0;
    let (mut sq, mut n, mut worst, mut off) = (0.0, 0u64, 0.0f64, 0.0);
    let mut since_shift = 10.0;
    while t < total {
        let v = world.vehicle(id);
        let speed = v.forward_speed();
        let target = trace.speed(t);
        let ahead = trace.speed(t + 0.5);
        let accel = (ahead - target) / 0.5;
        let err = target - speed;
        // Speed control: feed forward the trace's acceleration, plus proportional and integral terms.
        integral = (integral + err * dt).clamp(-2.0, 2.0);
        let u = 0.12 * accel + 0.35 * err + 0.15 * integral + cruise_pedal(v, &env, speed);
        let stopped = target < 0.05 && ahead < 0.05;
        pedal = if stopped {
            -0.3
        } else {
            pedal + (u - pedal).clamp(-4.0 * dt, 4.0 * dt)
        };
        let (throttle, brake) = if pedal >= 0.0 {
            (pedal.min(1.0), 0.0)
        } else if err < -0.15 || accel < -0.3 || stopped {
            (0.0, (-pedal).min(1.0))
        } else {
            (0.0, 0.0)
        };
        saturated = if throttle > 0.95 { saturated + dt } else { 0.0 };
        // Economy shifting.
        let p = &v.params;
        let pt = &v.powertrain;
        let g = pt.gear;
        let idle = p.engine.idle_rpm;
        let mut shift_up = false;
        let mut shift_down = false;
        since_shift += dt;
        if !pt.shifting() && since_shift > 1.5 && g >= 1 {
            let rpm = v.gearbox_input_rpm();
            let tr = &p.transmission;
            let up_rpm = (g < tr.top_gear()).then(|| rpm * tr.ratio(g + 1) / tr.ratio(g));
            let down_rpm = (g > 1).then(|| rpm * tr.ratio(g - 1) / tr.ratio(g));
            let upshift_margin = if tr.top_gear() >= 7 {
                UPSHIFT_ABOVE_IDLE_MULTI_GEAR
            } else {
                UPSHIFT_ABOVE_IDLE
            };
            if pt.clutch_locked
                && accel > -0.1
                && throttle < 0.7
                && up_rpm.is_some_and(|r| r > idle + upshift_margin)
            {
                shift_up = true;
            } else if down_rpm.is_some_and(|r| r < p.engine.redline_rpm - 1000.0)
                && ((pt.clutch_locked && rpm < idle + DOWNSHIFT_ABOVE_IDLE && throttle > 0.0)
                    || saturated > 1.0
                    || (speed < 3.0 && g > 1))
            {
                shift_down = true;
            }
            if shift_up || shift_down {
                since_shift = 0.0;
            }
        }
        world.set_controls(
            id,
            Controls {
                throttle,
                brake,
                shift_up,
                shift_down,
                ..Default::default()
            },
        );
        world.substep_once();
        t += dt;
        let e = (world.vehicle(id).forward_speed() - trace.speed(t)).abs() * 3.6;
        sq += e * e;
        n += 1;
        worst = worst.max(e);
        if e > 2.0 {
            off += dt;
        }
    }
    let v = world.vehicle(id);
    let energy = v.energy.clone();
    let km = energy.distance_m / 1000.0;
    Ok(CycleRun {
        cycle: trace.name.into(),
        duration_s: total,
        distance_m: energy.distance_m,
        fuel_l: energy.fuel_litres(),
        litres_per_100km: energy.litres_per_100km().unwrap_or(0.0),
        mj_per_km: if km > 0.0 {
            energy.fuel_j / 1e6 / km
        } else {
            0.0
        },
        rms_error_kmh: (sq / n.max(1) as f64).sqrt(),
        max_error_kmh: worst,
        off_trace_s: off,
        energy,
    })
}

/// A rough pedal that holds `speed` (for the feed forward): drag and rolling resistance over what the engine
/// can give in this gear. The integral term trims what it gets wrong.
fn cruise_pedal(v: &crate::vehicle::Vehicle, env: &Environment, speed: f64) -> f64 {
    let p = &v.params;
    let front_share = (p.cg_to_rear / p.wheelbase).clamp(0.0, 1.0);
    let c_rr = front_share * p.corners[0].tyre.rolling_resistance
        + (1.0 - front_share) * p.corners[2].tyre.rolling_resistance;
    let resist =
        0.5 * env.air_density * p.aero.drag_area * speed * speed + c_rr * p.mass * env.gravity;
    let rpm = v.gearbox_input_rpm().max(p.engine.idle_rpm);
    let driven_radius = p
        .corners
        .iter()
        .find(|c| c.driven)
        .map_or(p.corners[0].tyre.radius, |c| c.tyre.radius)
        .max(0.1);
    let wheel_force_full = p.engine.full_torque(rpm)
        * p.transmission.ratio(v.powertrain.gear.max(1))
        * p.transmission.efficiency
        / driven_radius;
    if wheel_force_full <= 0.0 {
        return 0.0;
    }
    (resist / wheel_force_full).clamp(0.0, 1.0)
}
