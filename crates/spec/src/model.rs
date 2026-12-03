use serde::{Deserialize, Serialize};

/// Where a value comes from. Serialized as one extra key next to `v`:
/// `{"v": 1062, "src": "mazda-usa-2020"}`, `{"v": 0.46, "est": "why"}` or `{"v": 1.02, "measured": "lab-run-7"}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Provenance {
    /// Published by a manufacturer or reputable reference. Holds a source id from the file's `sources`.
    #[serde(rename = "src")]
    Published(String),
    /// Measured by someone (test rig, track test, telemetry). Holds a source id.
    #[serde(rename = "measured")]
    Measured(String),
    /// Estimated. Holds the reasoning, so others can check or improve it.
    #[serde(rename = "est")]
    Estimated(String),
}

impl Provenance {
    /// The source id, for published and measured values.
    pub fn source_id(&self) -> Option<&str> {
        match self {
            Provenance::Published(s) | Provenance::Measured(s) => Some(s),
            Provenance::Estimated(_) => None,
        }
    }
}

/// A value with its provenance. Units are part of the field name (`mass_kg`, `torque_nm`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Q<T = f64> {
    pub v: T,
    #[serde(flatten)]
    pub prov: Provenance,
}

/// A curve of `[x, y]` points with one provenance for the whole curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub points: Vec<[f64; 2]>,
    #[serde(flatten)]
    pub prov: Provenance,
}

impl Curve {
    /// Linear interpolation, clamped to the first and last point.
    pub fn sample(&self, x: f64) -> f64 {
        let p = &self.points;
        match p.len() {
            0 => 0.0,
            1 => p[0][1],
            _ => {
                if x <= p[0][0] {
                    return p[0][1];
                }
                for w in p.windows(2) {
                    let ([x0, y0], [x1, y1]) = (w[0], w[1]);
                    if x <= x1 {
                        let t = if x1 > x0 { (x - x0) / (x1 - x0) } else { 0.0 };
                        return y0 + t * (y1 - y0);
                    }
                }
                p[p.len() - 1][1]
            }
        }
    }
}

/// Which axle an axle-mounted component belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axle {
    Front,
    Rear,
}

/// Kind of vehicle. Only cars for now; the component model is not car-specific.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleKind {
    Car,
}

/// A reference for published or measured values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Magic-formula tyre shape factors `[B, C, E]` for longitudinal and lateral force.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TyreShape {
    pub long_bce: [f64; 3],
    pub lat_bce: [f64; 3],
    #[serde(flatten)]
    pub prov: Provenance,
}

/// Differential type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Open,
    LimitedSlip,
    Locked,
}

/// One component. Serialized with a `"type"` key, e.g. `{"type": "engine", ...}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Component {
    /// Combustion engine. `torque_curve` is `[rpm, Nm]` at full throttle.
    Engine {
        torque_curve: Curve,
        idle_rpm: Q,
        redline_rpm: Q,
        /// Rotating inertia of crank, flywheel and clutch.
        inertia_kgm2: Q,
        /// Best brake thermal efficiency: share of fuel energy turned into work.
        peak_efficiency: Q,
        /// Fuel energy per kilogram.
        fuel_energy_mj_per_kg: Q,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mass_kg: Option<Q>,
    },
    /// Gearbox. Forward ratios from first gear up.
    Transmission {
        gear_ratios: Q<Vec<f64>>,
        reverse_ratio: Q,
        /// Share of power that reaches the output shaft.
        efficiency: Q,
        shift_time_s: Q,
    },
    /// Final drive and differential.
    Differential {
        final_drive: Q,
        kind: Q<DiffKind>,
        driven_axle: Axle,
        /// How strongly a limited-slip diff resists wheel speed difference, 0 (open) to 1 (locked).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locking: Option<Q>,
    },
    /// Tyre and wheel assembly for one axle (both sides).
    Tyre {
        axle: Axle,
        width_mm: Q,
        aspect_pct: Q,
        rim_in: Q,
        /// Peak friction coefficient on dry asphalt, cornering (lateral).
        peak_mu: Q,
        /// Peak friction coefficient under braking and acceleration. Road tyres usually grip 5-15% more this
        /// way than in cornering. Defaults to `peak_mu`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        peak_mu_long: Option<Q>,
        rolling_resistance: Q,
        /// Rotating inertia of one wheel, tyre and brake disc.
        wheel_inertia_kgm2: Q,
        /// Load at which `peak_mu` applies, per tyre.
        nominal_load_n: Q,
        /// How fast grip per newton falls as load rises: mu = peak_mu x (1 - load_sensitivity x (load - nominal) / nominal).
        load_sensitivity: Q,
        shape: TyreShape,
    },
    /// Suspension for one axle. Rates are measured at the wheel (wheel rates), per side.
    Suspension {
        axle: Axle,
        design: Q<String>,
        spring_rate_n_per_m: Q,
        /// Damping when the wheel moves up into the body.
        damper_bump_ns_per_m: Q,
        /// Damping when the wheel moves down away from the body.
        damper_rebound_ns_per_m: Q,
        /// Anti-roll bar rate at the wheel: extra force per metre of left/right compression difference.
        anti_roll_bar_n_per_m: Q,
        /// Total wheel travel from full droop to the bump stop.
        travel_m: Q,
    },
    /// Brakes for one axle (both sides).
    Brakes {
        axle: Axle,
        disc_diameter_mm: Q,
        /// Maximum braking torque for the whole axle.
        max_torque_nm: Q,
    },
    /// Steering system.
    Steering { ratio: Q, lock_to_lock_turns: Q },
    /// Body and mass properties of the complete vehicle.
    Body {
        mass_kg: Q,
        /// Share of mass on the front axle, 0 to 1.
        front_weight_share: Q,
        cg_height_m: Q,
        wheelbase_m: Q,
        track_front_m: Q,
        track_rear_m: Q,
        length_m: Q,
        width_m: Q,
        height_m: Q,
        yaw_inertia_kgm2: Q,
        roll_inertia_kgm2: Q,
        pitch_inertia_kgm2: Q,
    },
    /// Aerodynamics. Lift areas are lift coefficient times area; negative means downforce.
    Aero {
        drag_coefficient: Q,
        frontal_area_m2: Q,
        lift_area_front_m2: Q,
        lift_area_rear_m2: Q,
    },
}

impl Component {
    /// The slot this component fills, e.g. `engine` or `tyre.front`. A vehicle has exactly one component per slot.
    pub fn slot(&self) -> String {
        let axle = |a: &Axle| match a {
            Axle::Front => "front",
            Axle::Rear => "rear",
        };
        match self {
            Component::Engine { .. } => "engine".into(),
            Component::Transmission { .. } => "transmission".into(),
            Component::Differential { .. } => "differential".into(),
            Component::Tyre { axle: a, .. } => format!("tyre.{}", axle(a)),
            Component::Suspension { axle: a, .. } => format!("suspension.{}", axle(a)),
            Component::Brakes { axle: a, .. } => format!("brakes.{}", axle(a)),
            Component::Steering { .. } => "steering".into(),
            Component::Body { .. } => "body".into(),
            Component::Aero { .. } => "aero".into(),
        }
    }
}

/// The slots a car must fill, one component each.
pub const CAR_SLOTS: [&str; 12] = [
    "engine",
    "transmission",
    "differential",
    "tyre.front",
    "tyre.rear",
    "suspension.front",
    "suspension.rear",
    "brakes.front",
    "brakes.rear",
    "steering",
    "body",
    "aero",
];

/// A real-world performance figure used to check the physics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub metric: Metric,
    pub v: f64,
    /// Source id from the file's `sources`.
    pub src: String,
    /// How the figure was obtained (who, which variant, conditions).
    pub conditions: String,
}

/// Performance metrics the validation suite understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    #[serde(rename = "zero_to_60_mph_s")]
    ZeroTo60MphS,
    #[serde(rename = "zero_to_100_kmh_s")]
    ZeroTo100KmhS,
    QuarterMileS,
    TopSpeedKmh,
}

/// A complete vehicle file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vehicle {
    pub format: String,
    pub id: String,
    pub name: String,
    pub kind: VehicleKind,
    #[serde(default)]
    pub description: String,
    pub components: Vec<Component>,
    #[serde(default)]
    pub reference_performance: Vec<Reference>,
    #[serde(default)]
    pub sources: Vec<Source>,
}

impl Vehicle {
    /// The component in a slot, if present.
    pub fn component(&self, slot: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.slot() == slot)
    }

    /// Fit a part: replace the component in the part's slot (or add it), and bring its sources along.
    pub fn fit(&mut self, part: &Part) {
        let slot = part.component.slot();
        self.components.retain(|c| c.slot() != slot);
        self.components.push(part.component.clone());
        for s in &part.sources {
            if !self.sources.iter().any(|x| x.id == s.id) {
                self.sources.push(s.clone());
            }
        }
    }
}

/// A part file: one component on its own, the unit players upload and swap.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub format: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub component: Component,
    #[serde(default)]
    pub sources: Vec<Source>,
}
