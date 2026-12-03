//! Standard test runs, driven by a simple robot driver, compared against real-world figures.
//!
//! Each run uses Realistic mode (no assists) unless stated. The robot driver does what a good test driver
//! does: launches with just enough throttle to keep the driven tyres at their best slip, shifts just below
//! the redline, and threshold-brakes without locking the wheels.
//!
//! Times for 0-60 mph and the quarter mile use a 1-foot rollout, as US magazines (Car and Driver, Motor Trend)
//! do: the clock starts once the car has moved 0.3 m. 0-100 km/h times are from the first movement, as
//! manufacturers quote them.

use apex_spec::{Metric, Vehicle as Spec};
use serde::{Deserialize, Serialize};

use crate::controls::Controls;
use crate::energy::EnergyLedger;
use crate::ground::FlatGround;
use crate::mode::Mode;
use crate::params::ParamsError;
use crate::vehicle::Vehicle;
use crate::world::{Environment, World};

const MPH: f64 = 0.44704;
const ROLLOUT_M: f64 = 0.3048;
const QUARTER_MILE_M: f64 = 402.336;

/// Results of a standing-start acceleration run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AccelerationRun {
    pub zero_to_60_mph_s: Option<f64>,
    pub zero_to_100_kmh_s: Option<f64>,
    pub quarter_mile_s: Option<f64>,
    pub quarter_mile_trap_kmh: Option<f64>,
    pub top_speed_kmh: f64,
    /// Energy balance error as a share of crank work.
    pub energy_balance_error: f64,
    pub energy: EnergyLedger,
}

/// Results of a 100-0 km/h stop.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrakingRun {
    pub distance_m: f64,
    pub time_s: f64,
    pub peak_decel_g: f64,
    pub energy_balance_error: f64,
    pub energy: EnergyLedger,
}

/// Results of a slow steering ramp at constant speed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CorneringRun {
    pub speed_kmh: f64,
    /// Highest steady lateral acceleration reached (one-second average).
    pub max_lateral_g: f64,
    pub energy_balance_error: f64,
    pub energy: EnergyLedger,
}

fn world_with(spec: &Spec, mode: Mode) -> Result<(World, crate::world::VehicleId), ParamsError> {
    let mut world = World::new(Box::new(FlatGround::default()), Environment::default());
    let id = world.add_spec(spec, mode, 0.0, 0.0, 0.0)?;
    // Let the car settle on its springs, then start the energy books.
    for _ in 0..1500 {
        world.substep_once();
    }
    let env = world.env;
    world.vehicle_mut(id).reset_energy(&env);
    Ok((world, id))
}

fn balance(v: &Vehicle, env: &Environment) -> f64 {
    let scale = v
        .energy
        .crank_work_j
        .abs()
        .max(v.energy.losses_j())
        .max(1.0);
    v.energy_balance_error(env) / scale
}

/// Highest slip ratio, as a share of the tyre's peak-force slip, over the wheels `pick` selects.
/// Positive is wheelspin, negative is lock-up.
fn slip_share(v: &Vehicle, pick: impl Fn(&crate::params::CornerParams) -> bool, sign: f64) -> f64 {
    v.params
        .corners
        .iter()
        .zip(&v.wheels)
        .filter(|(c, _)| pick(c))
        .map(|(c, w)| sign * w.slip_ratio / c.tyre.peak_slip())
        .fold(0.0, f64::max)
}

/// A smooth pedal controller: nudges the pedal so the worst wheel's slip settles at 90% of its peak, which is
/// what a skilled test driver aims for. Integral-only, so it never chatters like an on/off driver would.
fn pedal_for_slip(current: f64, share: f64, gain: f64, dt: f64, min: f64) -> f64 {
    (current + dt * gain * (0.9 - share).clamp(-1.0, 1.0)).clamp(min, 1.0)
}

/// Standing start, flat out through the gears, until the car stops gaining speed (or `max_time` passes).
pub fn acceleration(
    spec: &Spec,
    mode: Mode,
    max_time: f64,
) -> Result<AccelerationRun, ParamsError> {
    let (mut world, id) = world_with(spec, mode)?;
    let dt = world.substep;
    let start = world.vehicle(id).body.pos;
    let mut out = AccelerationRun::default();
    let mut throttle: f64 = 1.0;
    // Launch: hold the engine near peak-torque rpm and feed the clutch in as fast as the tyres allow.
    let mut engagement: f64 = 0.0;
    let mut launching = true;
    let mut t = 0.0;
    let mut rollout_t: Option<f64> = None;
    let mut best = 0.0f64;
    let mut best_t = 0.0;
    while t < max_time {
        let v = world.vehicle(id);
        let e = &v.params.engine;
        let share = slip_share(v, |c| c.driven, 1.0);
        let clutch = if launching {
            let launch_rpm = e.peak_torque_rpm() + 500.0;
            throttle = ((launch_rpm - v.powertrain.rpm()) / 400.0 + 0.5).clamp(0.0, 1.0);
            engagement = (engagement + dt * 3.0 * (0.9 - share).clamp(-1.0, 1.0)).clamp(0.0, 1.0);
            if v.powertrain.clutch_locked {
                launching = false;
            }
            Some(1.0 - engagement)
        } else if !v.powertrain.clutch_locked && !v.powertrain.shifting() {
            // Clutch re-engaging after a shift: match revs so it bites without a jolt.
            throttle = ((v.gearbox_input_rpm() + 300.0 - v.powertrain.rpm()) / 400.0 + 0.3)
                .clamp(0.0, 1.0);
            None
        } else {
            throttle = pedal_for_slip(throttle, share, 4.0, dt, 0.2);
            None
        };
        let redline = e.redline_rpm;
        let shift_up = !launching
            && v.powertrain.clutch_locked
            && v.powertrain.rpm() > redline - 100.0
            && v.powertrain.gear < v.params.transmission.top_gear()
            && !v.powertrain.shifting();
        world.set_controls(
            id,
            Controls {
                throttle,
                clutch,
                shift_up,
                ..Default::default()
            },
        );
        world.substep_once();
        t += dt;
        let v = world.vehicle(id);
        let speed = v.forward_speed();
        let dist = (v.body.pos - start).truncate().length();
        if rollout_t.is_none() && dist >= ROLLOUT_M {
            rollout_t = Some(t);
        }
        let ro = rollout_t.unwrap_or(t);
        if out.zero_to_60_mph_s.is_none() && speed >= 60.0 * MPH {
            out.zero_to_60_mph_s = Some(t - ro);
        }
        if out.zero_to_100_kmh_s.is_none() && speed >= 100.0 / 3.6 {
            out.zero_to_100_kmh_s = Some(t);
        }
        if out.quarter_mile_s.is_none() && dist >= QUARTER_MILE_M {
            out.quarter_mile_s = Some(t - ro);
            out.quarter_mile_trap_kmh = Some(speed * 3.6);
        }
        if speed > best + 0.01 {
            best = speed;
            best_t = t;
        } else if t - best_t > 8.0 {
            break;
        }
    }
    let v = world.vehicle(id);
    out.top_speed_kmh = best * 3.6;
    out.energy_balance_error = balance(v, &world.env);
    out.energy = v.energy.clone();
    Ok(out)
}

/// Threshold braking from 100 km/h to a stop, clutch pressed.
pub fn braking(spec: &Spec, mode: Mode) -> Result<BrakingRun, ParamsError> {
    let (mut world, id) = world_with(spec, mode)?;
    let env = world.env;
    world.vehicle_mut(id).set_rolling(&env, 100.0 / 3.6, 4);
    let dt = world.substep;
    let start = world.vehicle(id).body.pos;
    let mut brake = 0.6;
    let mut out = BrakingRun::default();
    let mut t = 0.0;
    loop {
        let v = world.vehicle(id);
        // Threshold braking on the fronts, which lock first on a road car.
        brake = pedal_for_slip(brake, slip_share(v, |c| c.steered, -1.0), 3.0, dt, 0.1);
        world.set_controls(
            id,
            Controls {
                brake,
                clutch: Some(1.0),
                ..Default::default()
            },
        );
        world.substep_once();
        t += dt;
        let v = world.vehicle(id);
        out.peak_decel_g = out.peak_decel_g.max(-v.telemetry().long_accel_g);
        if v.forward_speed() < 0.05 || t > 20.0 {
            break;
        }
    }
    let v = world.vehicle(id);
    out.distance_m = (v.body.pos - start).truncate().length();
    out.time_s = t;
    out.energy_balance_error = balance(v, &world.env);
    out.energy = v.energy.clone();
    Ok(out)
}

/// Hold `speed_kmh` in a fixed gear and wind the steering on slowly; report the highest steady lateral g.
pub fn cornering(
    spec: &Spec,
    mode: Mode,
    speed_kmh: f64,
    gear: i32,
) -> Result<CorneringRun, ParamsError> {
    let (mut world, id) = world_with(spec, mode)?;
    let env = world.env;
    let target = speed_kmh / 3.6;
    world.vehicle_mut(id).set_rolling(&env, target, gear);
    let dt = world.substep;
    let mut out = CorneringRun {
        speed_kmh,
        ..Default::default()
    };
    let window = (1.0 / dt) as usize;
    let mut history: std::collections::VecDeque<f64> =
        std::collections::VecDeque::with_capacity(window);
    let mut sum = 0.0;
    let mut t: f64 = 0.0;
    let mut throttle: f64 = 0.3;
    while t < 30.0 {
        let v = world.vehicle(id);
        let err = target - v.forward_speed();
        throttle = (throttle + dt * 2.0 * err).clamp(0.0, 1.0);
        let steer = (t / 30.0).min(1.0) * 0.5;
        world.set_controls(
            id,
            Controls {
                throttle,
                steer,
                ..Default::default()
            },
        );
        world.substep_once();
        t += dt;
        let v = world.vehicle(id);
        // Lateral g from speed times yaw rate: steady-state and free of suspension noise.
        let lat = v.forward_speed() * v.body.ang_vel.z / env.gravity;
        history.push_back(lat);
        sum += lat;
        if history.len() > window {
            sum -= history.pop_front().unwrap_or(0.0);
        }
        if history.len() == window {
            out.max_lateral_g = out.max_lateral_g.max(sum / window as f64);
        }
        // Stop once the car is sliding: big slip angle at the rear, or speed falling away.
        let rear_slip = v.wheels[2]
            .slip_angle
            .abs()
            .max(v.wheels[3].slip_angle.abs());
        if rear_slip > 0.25 || v.forward_speed() < 0.7 * target {
            break;
        }
    }
    let v = world.vehicle(id);
    out.energy_balance_error = balance(v, &world.env);
    out.energy = v.energy.clone();
    Ok(out)
}

/// One simulated metric next to the real-world figure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub metric: Metric,
    pub reference: f64,
    pub simulated: Option<f64>,
    pub source: String,
    pub conditions: String,
}

impl Comparison {
    /// Signed error as a share of the reference.
    pub fn error(&self) -> Option<f64> {
        self.simulated
            .map(|s| (s - self.reference) / self.reference)
    }
}

/// Everything the validation report needs for one vehicle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub vehicle: String,
    pub acceleration: AccelerationRun,
    pub braking: BrakingRun,
    pub cornering: CorneringRun,
    pub comparisons: Vec<Comparison>,
}

pub fn run(spec: &Spec) -> Result<Report, ParamsError> {
    let acceleration = acceleration(spec, Mode::Realistic, 120.0)?;
    let braking = braking(spec, Mode::Realistic)?;
    let cornering = cornering(spec, Mode::Realistic, 60.0, 2)?;
    let comparisons = spec
        .reference_performance
        .iter()
        .map(|r| Comparison {
            metric: r.metric,
            reference: r.v,
            simulated: match r.metric {
                Metric::ZeroTo60MphS => acceleration.zero_to_60_mph_s,
                Metric::ZeroTo100KmhS => acceleration.zero_to_100_kmh_s,
                Metric::QuarterMileS => acceleration.quarter_mile_s,
                Metric::TopSpeedKmh => Some(acceleration.top_speed_kmh),
            },
            source: r.src.clone(),
            conditions: r.conditions.clone(),
        })
        .collect();
    Ok(Report {
        vehicle: spec.name.clone(),
        acceleration,
        braking,
        cornering,
        comparisons,
    })
}

fn metric_label(m: Metric) -> &'static str {
    match m {
        Metric::ZeroTo60MphS => "0-60 mph (s, 1-ft rollout)",
        Metric::ZeroTo100KmhS => "0-100 km/h (s)",
        Metric::QuarterMileS => "Quarter mile (s, 1-ft rollout)",
        Metric::TopSpeedKmh => "Top speed (km/h)",
    }
}

fn opt(x: Option<f64>, digits: usize) -> String {
    x.map_or("not reached".into(), |v| format!("{v:.digits$}"))
}

impl Report {
    /// The report as Markdown.
    pub fn to_markdown(&self) -> String {
        let mut s = String::new();
        s += &format!("## {}\n\n", self.vehicle);
        s += "### Against real-world figures\n\n| Metric | Real | Simulated | Difference | Source |\n|---|---|---|---|---|\n";
        for c in &self.comparisons {
            let err = c.error().map_or("".into(), |e| {
                format!(
                    "{:+.1}%{}",
                    e * 100.0,
                    if e.abs() > 0.10 { " ⚠" } else { "" }
                )
            });
            s += &format!(
                "| {} | {} | {} | {} | {} |\n",
                metric_label(c.metric),
                c.reference,
                opt(c.simulated, 2),
                err,
                c.source
            );
        }
        s += "\n⚠ marks a difference over 10%. How each real figure was obtained:\n\n";
        for c in &self.comparisons {
            s += &format!("- {}: {}\n", metric_label(c.metric), c.conditions);
        }
        let a = &self.acceleration;
        let b = &self.braking;
        let k = &self.cornering;
        s += "\n### Other results (no reference figure in the file yet)\n\n| Test | Result |\n|---|---|\n";
        s += &format!(
            "| Quarter-mile trap speed | {} km/h |\n",
            opt(a.quarter_mile_trap_kmh, 1)
        );
        s += &format!(
            "| 100-0 km/h braking distance | {:.1} m (peak {:.2} g) |\n",
            b.distance_m, b.peak_decel_g
        );
        s += &format!(
            "| Max steady lateral acceleration at {:.0} km/h | {:.2} g |\n",
            k.speed_kmh, k.max_lateral_g
        );
        s += "\n### Energy balance\n\nError between the change in the car's mechanical energy and crank work minus every booked loss, as a share of the energy that flowed.\n\n| Run | Balance error |\n|---|---|\n";
        s += &format!(
            "| Acceleration | {:.3}% |\n| Braking | {:.3}% |\n| Cornering | {:.3}% |\n",
            a.energy_balance_error * 100.0,
            b.energy_balance_error * 100.0,
            k.energy_balance_error * 100.0
        );
        let e = &a.energy;
        let total = e.losses_j().max(1.0);
        s += "\n### Where the energy went (acceleration run)\n\n| Flow | kJ | Share of losses |\n|---|---|---|\n";
        s += &format!(
            "| Fuel burned | {:.0} | |\n| Crank work | {:.0} | |\n",
            e.fuel_j / 1e3,
            e.crank_work_j / 1e3
        );
        for (name, j) in [
            ("Aero drag", e.aero_drag_j),
            ("Rolling resistance", e.rolling_j),
            ("Gearbox and diff", e.drivetrain_j),
            ("Tyre slip", e.tyre_slip_j),
            ("Clutch", e.clutch_j),
            ("Dampers", e.dampers_j),
            ("Brakes", e.brakes_j),
        ] {
            // Adding 0.0 turns a rounded -0 into 0.
            s += &format!(
                "| {name} | {:.0} | {:.1}% |\n",
                (j / 1e3).round() + 0.0,
                (j / total * 1000.0).round() / 10.0 + 0.0
            );
        }
        if let Some(eff) = e.engine_efficiency() {
            s += &format!("\nEngine efficiency over the run: {:.1}%.\n", eff * 100.0);
        }
        s
    }
}
