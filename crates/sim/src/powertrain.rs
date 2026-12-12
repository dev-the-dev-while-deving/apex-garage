//! Engine, clutch and gearbox state. The physics that uses it lives in `vehicle.rs`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PowertrainState {
    /// Engine speed, rad/s.
    pub engine_omega: f64,
    /// Current gear: -1 reverse, 0 neutral, 1 and up forward.
    pub gear: i32,
    /// Gear being shifted into, while `shift_timer` runs.
    pub target_gear: i32,
    pub shift_timer: f64,
    /// True when the clutch is fully engaged and not slipping.
    pub clutch_locked: bool,
    /// Clutch engagement this step, 0 to 1.
    pub engagement: f64,
    /// The automatic clutch's own engagement, carried between steps.
    pub auto_clutch: f64,
    /// Throttle actually applied after idle control, rev limiter and assists.
    pub effective_throttle: f64,
    /// Engine torque this step, Nm.
    pub engine_torque: f64,
    /// How far the turbo is to the boost the throttle asks for, 0 to 1 (follows the throttle at once on an
    /// engine without noticeable lag).
    #[serde(default)]
    pub boost: f64,
    /// Energy in the hybrid store, J (0 without one).
    #[serde(default)]
    pub store_j: f64,
}

impl PowertrainState {
    pub fn new(idle_rpm: f64) -> Self {
        Self {
            engine_omega: rpm_to_omega(idle_rpm),
            gear: 1,
            target_gear: 1,
            shift_timer: 0.0,
            clutch_locked: false,
            engagement: 0.0,
            auto_clutch: 0.0,
            effective_throttle: 0.0,
            engine_torque: 0.0,
            boost: 0.0,
            store_j: 0.0,
        }
    }

    pub fn rpm(&self) -> f64 {
        omega_to_rpm(self.engine_omega)
    }

    pub fn shifting(&self) -> bool {
        self.shift_timer > 0.0
    }

    /// Start a shift. Returns false if one is already in progress or the gear doesn't exist.
    pub fn request_shift(&mut self, to: i32, top_gear: i32, shift_time: f64) -> bool {
        if self.shifting() || to < -1 || to > top_gear || to == self.gear {
            return false;
        }
        self.target_gear = to;
        self.shift_timer = shift_time.max(1e-6);
        self.clutch_locked = false;
        // The automatic clutch re-engages smoothly after the shift instead of snapping in.
        self.auto_clutch = 0.0;
        true
    }
}

pub fn rpm_to_omega(rpm: f64) -> f64 {
    rpm * std::f64::consts::TAU / 60.0
}

pub fn omega_to_rpm(omega: f64) -> f64 {
    omega * 60.0 / std::f64::consts::TAU
}
