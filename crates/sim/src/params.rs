//! Simulation parameters derived from a vehicle spec.
//!
//! The spec is what people author; these are what the physics reads. Sandbox mode edits them live.

use apex_spec::{Axle, Component, DiffKind, Vehicle};
use glam::DVec3;

use crate::tyre::TyreModel;

/// Why a spec could not be turned into simulation parameters.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamsError {
    /// A required slot is empty. Run the validator first for a full report.
    Missing(&'static str),
}

impl std::fmt::Display for ParamsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParamsError::Missing(s) => write!(f, "vehicle has no {s} component"),
        }
    }
}

impl std::error::Error for ParamsError {}

#[derive(Clone, Debug, PartialEq)]
pub struct EngineParams {
    /// Full-throttle torque curve, `[rpm, Nm]`.
    pub torque_curve: Vec<[f64; 2]>,
    pub idle_rpm: f64,
    pub redline_rpm: f64,
    pub inertia: f64,
    pub peak_efficiency: f64,
    pub fuel_energy_j_per_kg: f64,
    /// Multiplier on the torque curve from the fitted exhaust (1 for stock).
    pub torque_scale: f64,
    /// Swept volume as a four-stroke would count it, litres (a rotary's quoted volume doubled), when known.
    pub displacement_l: Option<f64>,
    /// Share of full-throttle torque that waits for boost (0 for an engine without noticeable lag).
    pub boost_share: f64,
    /// Boost time constant at peak-torque rpm, seconds (0: boost follows the throttle at once).
    pub spool_s: f64,
    /// Motor-generator and energy store on the crank, if fitted. The torque curve includes its share.
    pub hybrid: Option<HybridParams>,
    /// Cached unscaled peak torque from `torque_curve`, Nm.
    pub peak_curve_torque: f64,
    /// Cached engine speed at peak torque from `torque_curve`, rpm.
    pub peak_torque_rpm: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HybridParams {
    /// Most motor (and generator) power, W.
    pub motor_w: f64,
    /// Usable store, J.
    pub store_j: f64,
    /// One-way efficiency between crank and store.
    pub efficiency: f64,
    /// Exhaust energy recovery into the store at full throttle, W.
    pub exhaust_w: f64,
}

/// Most of the combined torque curve the motor can stand for at any rpm. Model assumption: at low revs its
/// power over crank speed would exceed what the motor's torque limit allows (the F1 rules cap MGU-K torque at
/// 200 Nm), so its share is held at half the curve.
const ELECTRIC_SHARE_CAP: f64 = 0.5;

impl EngineParams {
    /// Upper RPM limit used when sampling an engine's operating range.
    /// Exceeds `apex_spec::validate_vehicle`'s 25,000 RPM limit with headroom for sandbox edits
    /// while ensuring sampling loops always terminate quickly.
    pub const MAX_SAMPLE_RPM: f64 = 50_000.0;

    /// Computes `(peak_curve_torque, peak_torque_rpm)` from a torque curve slice.
    pub fn compute_curve_peaks(torque_curve: &[[f64; 2]]) -> (f64, f64) {
        let peak_torque_rpm =
            torque_curve
                .iter()
                .fold([0.0, 0.0], |a, p| if p[1] > a[1] { *p } else { a })[0];
        let peak_curve_torque = torque_curve.iter().map(|p| p[1]).fold(0.0, f64::max);
        (peak_curve_torque, peak_torque_rpm)
    }

    pub fn full_torque(&self, rpm: f64) -> f64 {
        self.torque_scale * self.curve_torque(rpm)
    }

    fn curve_torque(&self, rpm: f64) -> f64 {
        let p = &self.torque_curve;
        if p.is_empty() {
            return 0.0;
        }
        if p.len() == 1 || rpm <= p[0][0] {
            return p[0][1];
        }
        let idx = p.partition_point(|pt| pt[0] < rpm);
        if idx == 0 || idx >= p.len() {
            return p[p.len() - 1][1];
        }
        let w0 = p[idx - 1];
        let w1 = p[idx];
        let t = (rpm - w0[0]) / (w1[0] - w0[0]);
        w0[1] + t * (w1[1] - w0[1])
    }

    /// Engine speed at peak torque.
    pub fn peak_torque_rpm(&self) -> f64 {
        self.peak_torque_rpm
    }

    pub fn peak_torque(&self) -> f64 {
        self.torque_scale * self.peak_curve_torque
    }

    /// Peak full-throttle crank power sampled every 50 rpm from idle to redline: `(watts, rpm)`.
    /// Bounded so malformed or non-finite RPM bounds cannot loop indefinitely.
    pub fn peak_power(&self) -> (f64, f64) {
        if !self.idle_rpm.is_finite() || !self.redline_rpm.is_finite() {
            return (0.0, 0.0);
        }
        let lo = self.idle_rpm.clamp(0.0, Self::MAX_SAMPLE_RPM);
        let hi = self.redline_rpm.clamp(0.0, Self::MAX_SAMPLE_RPM);
        if lo > hi {
            return (0.0, 0.0);
        }
        let step = 50.0;
        let steps = ((hi - lo) / step).floor() as usize;
        let mut best = (0.0_f64, 0.0_f64);
        for i in 0..=steps {
            let rpm = lo + i as f64 * step;
            let w = self.full_torque(rpm) * rpm * std::f64::consts::TAU / 60.0;
            if w.is_finite() && w > best.0 {
                best = (w, rpm);
            }
        }
        best
    }

    /// Engine friction and pumping torque when closed-throttle (engine braking).
    /// Model assumption: 10 Nm plus 3.5 Nm per 1000 rpm for a 2-litre engine, scaled by swept volume, since
    /// friction mean effective pressure varies little between engines (Heywood, Internal Combustion Engine
    /// Fundamentals, ch. 13). Without a displacement, engine size is estimated from peak torque at 100 Nm per
    /// litre, a naturally aspirated engine's (it overstates a turbocharged engine's friction).
    pub fn friction_torque(&self, rpm: f64) -> f64 {
        let scale = match self.displacement_l {
            Some(d) => d / 2.0,
            None => self.peak_torque() / 200.0,
        };
        (10.0 + 3.5 * rpm.max(0.0) / 1000.0) * scale
    }

    /// Net crank torque for a throttle position: full curve at 1, engine braking at 0.
    pub fn torque(&self, rpm: f64, throttle: f64) -> f64 {
        self.torque_on_boost(rpm, throttle, 1.0)
    }

    /// Net crank torque with the turbo `boost` (0 to 1) of the way to the boost the throttle asks for. Off boost
    /// the engine makes `1 - boost_share` of its curve.
    pub fn torque_on_boost(&self, rpm: f64, throttle: f64, boost: f64) -> f64 {
        let lag = 1.0 - self.boost_share * (1.0 - boost.clamp(0.0, 1.0));
        throttle * lag * self.full_torque(rpm) - (1.0 - throttle) * self.friction_torque(rpm)
    }

    /// Boost after `dt` seconds, chasing the throttle. Exhaust flow drives the turbo, so it spools slower at low
    /// revs and faster high up (time constant scaled by peak-torque rpm over rpm, held between 0.5x and 3x).
    pub fn spool(&self, boost: f64, throttle: f64, rpm: f64, dt: f64) -> f64 {
        if self.spool_s <= 0.0 || self.boost_share <= 0.0 {
            return throttle;
        }
        let tau = self.spool_s * (self.peak_torque_rpm() / rpm.max(1.0)).clamp(0.5, 3.0);
        // Boost bleeds off (wastegate, blow-off valve) faster than it builds.
        let tau = if throttle < boost { tau * 0.3 } else { tau };
        boost + (throttle - boost) * (dt / tau).min(1.0)
    }

    /// Crank torque the hybrid motor gives at full throttle (0 without one): its power over crank speed, held to
    /// a share of the combined curve.
    pub fn electric_torque(&self, rpm: f64) -> f64 {
        let Some(h) = &self.hybrid else {
            return 0.0;
        };
        let omega = rpm.max(1.0) * std::f64::consts::TAU / 60.0;
        (h.motor_w / omega).min(ELECTRIC_SHARE_CAP * self.full_torque(rpm))
    }

    /// Indicated efficiency used for fuel use, chosen so brake efficiency at full load and peak torque equals `peak_efficiency`.
    fn indicated_efficiency(&self, throttle: f64) -> f64 {
        let peak_rpm = self.peak_torque_rpm();
        let base =
            self.peak_efficiency * (1.0 + self.friction_torque(peak_rpm) / self.peak_torque());
        // Part throttle loses efficiency to pumping.
        base * (0.7 + 0.3 * throttle)
    }

    /// Fuel power in watts. Fuel is cut on a closed throttle above idle, as modern engines do.
    pub fn fuel_power(&self, rpm: f64, throttle: f64) -> f64 {
        self.fuel_power_on_boost(rpm, throttle, 1.0)
    }

    /// Fuel power with the turbo part-way to boost: less air, so less fuel for the torque made.
    pub fn fuel_power_on_boost(&self, rpm: f64, throttle: f64, boost: f64) -> f64 {
        let omega = rpm.max(0.0) * std::f64::consts::TAU / 60.0;
        if rpm < 1.0 || (throttle < 0.01 && rpm > self.idle_rpm + 300.0) {
            return 0.0;
        }
        // Indicated torque is what combustion produces: net torque plus what friction eats.
        // The hybrid motor's share of the curve is electric, not fuel.
        let indicated = (self.torque_on_boost(rpm, throttle, boost) + self.friction_torque(rpm)
            - throttle * self.electric_torque(rpm))
        .max(0.0);
        indicated * omega / self.indicated_efficiency(throttle)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransmissionParams {
    pub gear_ratios: Vec<f64>,
    pub reverse_ratio: f64,
    pub efficiency: f64,
    pub shift_time: f64,
    pub final_drive: f64,
    pub diff: DiffKind,
    /// 0 (open) to 1 (locked), limited-slip only.
    pub diff_locking: f64,
    pub driven_axle: Axle,
    /// Clutch torque capacity. Model assumption: 1.6 x peak engine torque.
    pub clutch_capacity: f64,
}

impl TransmissionParams {
    /// Overall ratio, engine to wheel, for a gear. Negative in reverse, zero in neutral.
    pub fn ratio(&self, gear: i32) -> f64 {
        match gear {
            0 => 0.0,
            g if g < 0 => -self.reverse_ratio * self.final_drive,
            g => self.gear_ratios.get(g as usize - 1).copied().unwrap_or(0.0) * self.final_drive,
        }
    }

    pub fn top_gear(&self) -> i32 {
        self.gear_ratios.len() as i32
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SuspensionParams {
    pub spring: f64,
    pub bump: f64,
    pub rebound: f64,
    pub anti_roll: f64,
    pub travel: f64,
    /// Roll centre height above the ground, m.
    pub roll_centre: f64,
    /// Tangent of the side-view swing-arm angle: vertical force through the links per newton of braking (front)
    /// or driving (rear) force at this corner.
    pub anti_pitch_tan: f64,
    /// Static camber, rad (negative is top-in).
    pub static_camber: f64,
    /// Wheel lean per unit of body roll.
    pub roll_camber: f64,
}

/// One wheel corner.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerParams {
    pub axle: Axle,
    /// +1 for left, -1 for right.
    pub side: f64,
    /// Suspension mount point in the body frame (origin at the centre of gravity).
    pub mount: DVec3,
    pub tyre: TyreModel,
    pub wheel_inertia: f64,
    pub suspension: SuspensionParams,
    /// Brake torque for this wheel at full pedal, with the disc in its working range.
    pub brake_torque: f64,
    /// What the brake disc is made of (sets its working temperature, see `condition`).
    pub disc: apex_spec::DiscMaterial,
    pub driven: bool,
    pub steered: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AeroParams {
    /// Drag coefficient times frontal area.
    pub drag_area: f64,
    pub lift_area_front: f64,
    pub lift_area_rear: f64,
    /// Static ride height the lift areas apply at, m (0 when there is no ground effect).
    pub ride_height: f64,
    /// Fractional change in downforce per fraction of ride height lost.
    pub ride_height_gain: f64,
    /// Static suspension compression at the front and rear axle, m: ride height changes are measured from here.
    pub static_compression: [f64; 2],
}

impl AeroParams {
    /// Multiplier on an axle's lift area for the given suspension compression beyond static, m.
    /// Downforce rises as the floor nears the ground, then the floor stalls below 30% of the static height.
    pub fn ground_effect(&self, extra_compression: f64) -> f64 {
        if self.ride_height <= 0.0 || self.ride_height_gain == 0.0 {
            return 1.0;
        }
        let h = ((self.ride_height - extra_compression) / self.ride_height).clamp(0.0, 2.0);
        let mut m = 1.0 + self.ride_height_gain * (1.0 - h);
        if h < 0.3 {
            m -= 3.0 * self.ride_height_gain * (0.3 - h);
        }
        m.max(0.3)
    }
}

/// Everything the physics needs, derived from a spec.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleParams {
    pub name: String,
    pub mass: f64,
    /// Roll, pitch, yaw inertia about the centre of gravity.
    pub inertia: DVec3,
    pub cg_height: f64,
    pub wheelbase: f64,
    /// Distance from the centre of gravity to the front and rear axles.
    pub cg_to_front: f64,
    pub cg_to_rear: f64,
    pub engine: EngineParams,
    pub transmission: TransmissionParams,
    /// FL, FR, RL, RR.
    pub corners: [CornerParams; 4],
    /// Maximum road-wheel steering angle in radians.
    pub max_steer: f64,
    pub aero: AeroParams,
    /// Body outline for contacts with other cars and barriers.
    pub footprint: crate::contact::Footprint,
    /// Height of the roof above the centre of gravity, m: the top of the box the body touches the ground with
    /// when the car rolls over.
    pub roof_above_cg: f64,
}

macro_rules! get {
    ($v:expr, $slot:literal, $pat:pat => $out:expr) => {
        match $v.component($slot) {
            Some($pat) => $out,
            _ => return Err(ParamsError::Missing($slot)),
        }
    };
}

impl VehicleParams {
    pub fn from_spec(v: &Vehicle) -> Result<Self, ParamsError> {
        let engine = get!(v, "engine", Component::Engine { torque_curve, idle_rpm, redline_rpm, inertia_kgm2, peak_efficiency, fuel_energy_mj_per_kg, displacement_l, layout, boost_share, spool_s, hybrid, .. } => {
            let (peak_curve_torque, peak_torque_rpm) = EngineParams::compute_curve_peaks(&torque_curve.points);
            EngineParams {
                hybrid: hybrid.as_ref().map(|h| HybridParams {
                    motor_w: h.motor_kw.v * 1.0e3,
                    store_j: h.store_mj.v * 1.0e6,
                    efficiency: h.efficiency.v,
                    exhaust_w: h.exhaust_recovery_kw.as_ref().map_or(0.0, |q| q.v * 1.0e3),
                }),
                boost_share: boost_share.as_ref().map_or(0.0, |q| q.v),
                spool_s: spool_s.as_ref().map_or(0.0, |q| q.v),
                displacement_l: displacement_l.as_ref().map(|d| {
                    let rotary = matches!(layout.as_ref().map(|l| l.v), Some(apex_spec::EngineLayout::Rotary));
                    if rotary { 2.0 * d.v } else { d.v }
                }),
                torque_curve: torque_curve.points.clone(),
                idle_rpm: idle_rpm.v,
                redline_rpm: redline_rpm.v,
                inertia: inertia_kgm2.v,
                peak_efficiency: peak_efficiency.v,
                fuel_energy_j_per_kg: fuel_energy_mj_per_kg.v * 1.0e6,
                torque_scale: match v.component("exhaust") {
                    Some(Component::Exhaust { torque_scale, .. }) => torque_scale.v,
                    _ => 1.0,
                },
                peak_curve_torque,
                peak_torque_rpm,
            }
        });
        let (gear_ratios, reverse_ratio, efficiency, shift_time) = get!(v, "transmission", Component::Transmission { gear_ratios, reverse_ratio, efficiency, shift_time_s } =>
            (gear_ratios.v.clone(), reverse_ratio.v, efficiency.v, shift_time_s.v));
        let (final_drive, diff, diff_locking, driven_axle) = get!(v, "differential", Component::Differential { final_drive, kind, driven_axle, locking } =>
            (final_drive.v, kind.v, locking.as_ref().map(|l| l.v).unwrap_or(0.0), *driven_axle));
        let transmission = TransmissionParams {
            gear_ratios,
            reverse_ratio,
            efficiency,
            shift_time,
            final_drive,
            diff,
            diff_locking,
            driven_axle,
            clutch_capacity: 1.6 * engine.peak_torque(),
        };
        let (mass, front_share, cg_height, wheelbase, track_f, track_r, yaw, roll, pitch) = get!(v, "body", Component::Body {
            mass_kg, front_weight_share, cg_height_m, wheelbase_m, track_front_m, track_rear_m, yaw_inertia_kgm2, roll_inertia_kgm2, pitch_inertia_kgm2, ..
        } => (mass_kg.v, front_weight_share.v, cg_height_m.v, wheelbase_m.v, track_front_m.v, track_rear_m.v, yaw_inertia_kgm2.v, roll_inertia_kgm2.v, pitch_inertia_kgm2.v));
        let max_steer = get!(v, "steering", Component::Steering { ratio, lock_to_lock_turns } =>
            lock_to_lock_turns.v / 2.0 * std::f64::consts::TAU / ratio.v);
        let aero = get!(v, "aero", Component::Aero { drag_coefficient, frontal_area_m2, lift_area_front_m2, lift_area_rear_m2, ride_height_m, ride_height_gain } => AeroParams {
            drag_area: drag_coefficient.v * frontal_area_m2.v,
            lift_area_front: lift_area_front_m2.v,
            lift_area_rear: lift_area_rear_m2.v,
            ride_height: ride_height_m.as_ref().map_or(0.0, |q| q.v),
            ride_height_gain: ride_height_gain.as_ref().map_or(0.0, |q| q.v),
            static_compression: [0.0; 2],
        });

        let mut aero = aero;
        for (i, share) in [front_share, 1.0 - front_share].into_iter().enumerate() {
            let spring = match v.component(if i == 0 {
                "suspension.front"
            } else {
                "suspension.rear"
            }) {
                Some(Component::Suspension {
                    spring_rate_n_per_m,
                    ..
                }) => spring_rate_n_per_m.v,
                _ => 1.0,
            };
            aero.static_compression[i] = mass * 9.81 * share / 2.0 / spring;
        }
        let cg_to_front = wheelbase * (1.0 - front_share);
        let cg_to_rear = wheelbase * front_share;

        let mut corners = Vec::with_capacity(4);
        for (axle, side) in [
            (Axle::Front, 1.0),
            (Axle::Front, -1.0),
            (Axle::Rear, 1.0),
            (Axle::Rear, -1.0),
        ] {
            let (tslot, sslot, bslot) = match axle {
                Axle::Front => ("tyre.front", "suspension.front", "brakes.front"),
                Axle::Rear => ("tyre.rear", "suspension.rear", "brakes.rear"),
            };
            let (tyre, wheel_inertia) = match v.component(tslot) {
                Some(
                    c @ Component::Tyre {
                        wheel_inertia_kgm2, ..
                    },
                ) => (TyreModel::from_component(c), wheel_inertia_kgm2.v),
                _ => {
                    return Err(ParamsError::Missing(if axle == Axle::Front {
                        "tyre.front"
                    } else {
                        "tyre.rear"
                    }))
                }
            };
            let suspension = match v.component(sslot) {
                Some(Component::Suspension {
                    spring_rate_n_per_m,
                    damper_bump_ns_per_m,
                    damper_rebound_ns_per_m,
                    anti_roll_bar_n_per_m,
                    travel_m,
                    roll_centre_height_m,
                    anti_pitch_pct,
                    static_camber_deg,
                    roll_camber,
                    ..
                }) => SuspensionParams {
                    spring: spring_rate_n_per_m.v,
                    bump: damper_bump_ns_per_m.v,
                    rebound: damper_rebound_ns_per_m.v,
                    anti_roll: anti_roll_bar_n_per_m.v,
                    travel: travel_m.v,
                    roll_centre: roll_centre_height_m.as_ref().map_or(0.0, |q| q.v),
                    // 100% means the links carry all of the pitch load transfer: tan = h / L.
                    anti_pitch_tan: anti_pitch_pct.as_ref().map_or(0.0, |q| q.v) / 100.0
                        * cg_height
                        / wheelbase,
                    static_camber: static_camber_deg.as_ref().map_or(0.0, |q| q.v).to_radians(),
                    roll_camber: roll_camber.as_ref().map_or(1.0, |q| q.v),
                },
                _ => {
                    return Err(ParamsError::Missing(if axle == Axle::Front {
                        "suspension.front"
                    } else {
                        "suspension.rear"
                    }))
                }
            };
            let (brake_torque, disc) = match v.component(bslot) {
                Some(Component::Brakes {
                    max_torque_nm,
                    disc_material,
                    ..
                }) => (max_torque_nm.v / 2.0, disc_material.unwrap_or_default()),
                _ => {
                    return Err(ParamsError::Missing(if axle == Axle::Front {
                        "brakes.front"
                    } else {
                        "brakes.rear"
                    }))
                }
            };
            let (x, track, share) = match axle {
                Axle::Front => (cg_to_front, track_f, front_share),
                Axle::Rear => (-cg_to_rear, track_r, 1.0 - front_share),
            };
            // Place the mount so that, at rest on flat ground, the wheel centre sits one radius above the ground.
            let static_load = mass * 9.81 * share / 2.0;
            let rest_length = suspension.travel - static_load / suspension.spring;
            let mount = DVec3::new(
                x,
                side * track / 2.0,
                -cg_height + tyre.radius + rest_length,
            );
            corners.push(CornerParams {
                axle,
                side,
                mount,
                tyre,
                wheel_inertia,
                suspension,
                brake_torque,
                disc,
                driven: axle == driven_axle,
                steered: axle == Axle::Front,
            });
        }

        Ok(Self {
            name: v.name.clone(),
            mass,
            inertia: DVec3::new(roll, pitch, yaw),
            cg_height,
            wheelbase,
            cg_to_front,
            cg_to_rear,
            engine,
            transmission,
            corners: corners.try_into().expect("four corners"),
            max_steer,
            aero,
            roof_above_cg: match v.component("body") {
                Some(Component::Body { height_m, .. }) => (height_m.v - cg_height).max(0.3),
                _ => 1.2 - cg_height,
            },
            // Without body dimensions, a box just round the wheels.
            footprint: crate::contact::Footprint::from_spec(v).unwrap_or(
                crate::contact::Footprint {
                    half_length: wheelbase / 2.0 + 0.8,
                    half_width: track_f.max(track_r) / 2.0 + 0.15,
                },
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::EngineParams;

    fn sample_engine(idle_rpm: f64, redline_rpm: f64) -> EngineParams {
        let torque_curve = vec![[1000.0, 150.0], [4500.0, 200.0], [7500.0, 170.0]];
        let (peak_curve_torque, peak_torque_rpm) = EngineParams::compute_curve_peaks(&torque_curve);
        EngineParams {
            torque_curve,
            idle_rpm,
            redline_rpm,
            inertia: 0.15,
            peak_efficiency: 0.35,
            fuel_energy_j_per_kg: 44.0e6,
            torque_scale: 1.0,
            displacement_l: Some(2.0),
            boost_share: 0.0,
            spool_s: 0.0,
            hybrid: None,
            peak_curve_torque,
            peak_torque_rpm,
        }
    }

    #[test]
    fn peak_power_handles_malformed_and_extreme_rpm_bounds() {
        let valid = sample_engine(800.0, 7500.0).peak_power();
        assert!(valid.0 > 130_000.0 && valid.1 > 6000.0, "{valid:?}");

        // Extreme redline is clamped instead of looping indefinitely.
        let extreme = sample_engine(800.0, 1.0e18).peak_power();
        assert!(extreme.0.is_finite() && extreme.1 <= EngineParams::MAX_SAMPLE_RPM);

        // Non-finite, negative, or inverted bounds return cleanly without panicking or looping.
        assert_eq!(sample_engine(f64::NAN, 7500.0).peak_power(), (0.0, 0.0));
        assert_eq!(sample_engine(800.0, f64::NAN).peak_power(), (0.0, 0.0));
        assert_eq!(sample_engine(800.0, f64::INFINITY).peak_power(), (0.0, 0.0));
        assert_eq!(
            sample_engine(f64::NEG_INFINITY, 7500.0).peak_power(),
            (0.0, 0.0)
        );
        assert_eq!(sample_engine(8000.0, 7500.0).peak_power(), (0.0, 0.0));
        assert_eq!(sample_engine(-500.0, -100.0).peak_power(), (0.0, 0.0));
        let neg_idle = sample_engine(-500.0, 7500.0).peak_power();
        assert!(neg_idle.0.is_finite() && neg_idle.0 > 0.0);
    }

    fn linear_curve_torque(p: &[[f64; 2]], rpm: f64) -> f64 {
        if p.is_empty() {
            return 0.0;
        }
        if rpm <= p[0][0] {
            return p[0][1];
        }
        for w in p.windows(2) {
            if rpm <= w[1][0] {
                let t = (rpm - w[0][0]) / (w[1][0] - w[0][0]);
                return w[0][1] + t * (w[1][1] - w[0][1]);
            }
        }
        p[p.len() - 1][1]
    }

    #[test]
    fn curve_torque_and_peaks_handle_edge_cases() {
        // Empty curve
        let mut e = sample_engine(800.0, 7500.0);
        e.torque_curve = vec![];
        let (pt, pr) = EngineParams::compute_curve_peaks(&e.torque_curve);
        e.peak_curve_torque = pt;
        e.peak_torque_rpm = pr;
        assert_eq!(e.full_torque(3000.0), 0.0);
        assert_eq!(e.peak_torque(), 0.0);
        assert_eq!(e.peak_torque_rpm(), 0.0);

        // Single-point curve
        e.torque_curve = vec![[3000.0, 180.0]];
        let (pt, pr) = EngineParams::compute_curve_peaks(&e.torque_curve);
        e.peak_curve_torque = pt;
        e.peak_torque_rpm = pr;
        e.torque_scale = 1.05;
        assert_eq!(e.full_torque(500.0), 1.05 * 180.0);
        assert_eq!(e.full_torque(3000.0), 1.05 * 180.0);
        assert_eq!(e.full_torque(8000.0), 1.05 * 180.0);
        assert_eq!(e.full_torque(f64::NAN), 1.05 * 180.0);
        assert_eq!(e.peak_torque(), 1.05 * 180.0);
        assert_eq!(e.peak_torque_rpm(), 3000.0);

        // Multi-point curve boundary and NaN behavior matches linear reference bit-for-bit.
        let mut m = sample_engine(800.0, 7500.0);
        m.torque_scale = 1.03;
        for rpm in [
            -100.0,
            0.0,
            999.9,
            1000.0,
            1000.1,
            2750.0,
            4500.0,
            6000.0,
            7500.0,
            9000.0,
            f64::NAN,
        ] {
            let expected = m.torque_scale * linear_curve_torque(&m.torque_curve, rpm);
            assert_eq!(
                m.full_torque(rpm).to_bits(),
                expected.to_bits(),
                "mismatch at rpm={rpm}"
            );
        }
        assert_eq!(m.peak_torque().to_bits(), (1.03 * 200.0_f64).to_bits());
        assert_eq!(m.peak_torque_rpm().to_bits(), 4500.0_f64.to_bits());
    }

    #[test]
    fn stock_vehicles_match_linear_curve_and_peak_scans() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vehicles");
        let mut count = 0usize;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let v = apex_spec::parse_vehicle(&text).unwrap();
            let p = super::VehicleParams::from_spec(&v).unwrap();
            let e = &p.engine;

            let expected_peak_rpm =
                e.torque_curve
                    .iter()
                    .fold([0.0, 0.0], |a, pt| if pt[1] > a[1] { *pt } else { a })[0];
            let expected_peak_torque =
                e.torque_scale * e.torque_curve.iter().map(|pt| pt[1]).fold(0.0, f64::max);
            assert_eq!(
                e.peak_torque_rpm().to_bits(),
                expected_peak_rpm.to_bits(),
                "{}",
                path.display()
            );
            assert_eq!(
                e.peak_torque().to_bits(),
                expected_peak_torque.to_bits(),
                "{}",
                path.display()
            );

            // Sample below first point, at every knot, midpoints, above last point, and across idle..redline.
            let mut rpms = vec![0.0, e.idle_rpm - 200.0, e.redline_rpm + 500.0, f64::NAN];
            for pt in &e.torque_curve {
                rpms.push(pt[0]);
            }
            for w in e.torque_curve.windows(2) {
                rpms.push(0.5 * (w[0][0] + w[1][0]));
            }
            for rpm in rpms {
                let expected = e.torque_scale * linear_curve_torque(&e.torque_curve, rpm);
                assert_eq!(
                    e.full_torque(rpm).to_bits(),
                    expected.to_bits(),
                    "{} at rpm={rpm}",
                    path.display()
                );
            }
            count += 1;
        }
        assert!(count > 0, "expected stock vehicles in vehicles/");
    }
}
