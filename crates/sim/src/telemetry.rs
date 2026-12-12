//! A snapshot of a vehicle for the UI, renderer and tests.

use serde::{Deserialize, Serialize};

use crate::energy::EnergyLedger;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WheelTelemetry {
    pub load_n: f64,
    pub slip_ratio: f64,
    pub slip_angle_deg: f64,
    pub long_force_n: f64,
    pub lat_force_n: f64,
    pub compression_m: f64,
    pub contact: bool,
    pub rpm: f64,
    /// Brake disc temperature, °C (ambient while brake heat is off).
    #[serde(default)]
    pub brake_temp_c: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Telemetry {
    pub time_s: f64,
    pub position: [f64; 3],
    /// Unit quaternion `[x, y, z, w]`.
    pub orientation: [f64; 4],
    pub speed_kmh: f64,
    pub forward_speed_ms: f64,
    pub long_accel_g: f64,
    pub lat_accel_g: f64,
    pub yaw_rate_deg_s: f64,
    pub engine_rpm: f64,
    pub gear: i32,
    pub throttle: f64,
    pub clutch_engagement: f64,
    pub steer_angle_deg: f64,
    /// FL, FR, RL, RR.
    pub wheels: [WheelTelemetry; 4],
    pub energy: EnergyLedger,
    pub litres_per_100km: Option<f64>,
    pub kwh_per_100km: Option<f64>,
}
