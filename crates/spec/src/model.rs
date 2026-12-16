use serde::{Deserialize, Serialize};

/// Where a value comes from. Serialized as one extra key next to `v`:
/// `{"v": 1062, "src": "mazda-usa-2020"}`, `{"v": 0.46, "est": "why"}` or `{"v": 1.02, "measured": "lab-run-7"}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Q<T = f64> {
    pub v: T,
    #[serde(flatten)]
    pub prov: Provenance,
}

/// A curve of `[x, y]` points with one provenance for the whole curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Axle {
    Front,
    Rear,
}

/// Brake disc material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiscMaterial {
    /// Cast iron, as on road cars: works from cold, fades when very hot.
    #[default]
    Iron,
    /// Carbon-carbon, as on racing cars: weak when cold, at its best from about 400 to 1,000 °C.
    Carbon,
}

/// Kind of vehicle. Only cars for now; the component model is not car-specific.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VehicleKind {
    Car,
}

/// A reference for published or measured values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Source {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A motor-generator on the crankshaft with an energy store: it adds power when there is energy stored and
/// recovers it under braking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Hybrid {
    /// Most power the motor gives, and takes back as a generator, kW.
    pub motor_kw: Q,
    /// Usable energy store, MJ.
    pub store_mj: Q,
    /// One-way efficiency between the crank and the store (motor or generator, inverter and battery together).
    pub efficiency: Q,
    /// Power recovered from the exhaust at full throttle and sent to the store (an F1 MGU-H), kW.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exhaust_recovery_kw: Option<Q>,
}

/// Magic-formula tyre shape factors `[B, C, E]` for longitudinal and lateral force.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TyreShape {
    pub long_bce: [f64; 3],
    pub lat_bce: [f64; 3],
    #[serde(flatten)]
    pub prov: Provenance,
}

/// Differential type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Open,
    LimitedSlip,
    Locked,
}

/// One component. Serialized with a `"type"` key, e.g. `{"type": "engine", ...}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
        /// Swept volume, litres (for a rotary, the chambers' volume as quoted, e.g. 1.3 for a 13B). Sets the
        /// engine's internal friction, so it matters for fuel use and engine braking. Without it, friction is
        /// estimated from peak torque, which overstates it for turbocharged engines.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        displacement_l: Option<Q>,
        /// Number of cylinders (rotors for a rotary). Shapes the engine sound.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cylinders: Option<Q<u32>>,
        /// Cylinder layout. Shapes the engine sound.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<Q<EngineLayout>>,
        /// Angle between the cylinder banks of a V engine, degrees.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bank_angle_deg: Option<Q>,
        /// Firing order, cylinder numbers from 1. For V and flat engines, odd-numbered cylinders are on the
        /// left bank and even-numbered on the right unless `left_bank` says otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        firing_order: Option<Q<Vec<u32>>>,
        /// Crank angle, degrees over the 720° four-stroke cycle, at which each cylinder in `firing_order` fires.
        /// Leave it out for an evenly firing engine. Needed for odd-firing engines (cross-plane V8 banks, old V6s,
        /// big-bang motors).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        firing_angles_deg: Option<Q<Vec<f64>>>,
        /// Cylinders on the left bank, for V and flat engines whose numbering is not odd-left, even-right.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left_bank: Option<Q<Vec<u32>>>,
        /// For a turbocharged engine whose boost builds noticeably: the share of full-throttle torque that only
        /// comes once the turbo is on boost (1 - off-boost torque / on-boost torque, typically 0.2 to 0.45).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        boost_share: Option<Q>,
        /// Time constant of boost building after the throttle opens, seconds, at peak-torque rpm. It is longer
        /// at lower revs (less exhaust flow) and shorter above. Leave out for an engine whose boost lag is
        /// negligible.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spool_s: Option<Q>,
        /// A motor-generator on the crank with its own energy store (an F1 MGU-K and battery). The torque curve
        /// then includes the motor's share; it falls away while the store is empty.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hybrid: Option<Box<Hybrid>>,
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
        /// Distance the tyre rolls while its braking or driving force builds up (longitudinal relaxation
        /// length). Also sets how stiffly a stopped tyre holds the car. Defaults to 0.15 m.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relaxation_length_long_m: Option<Q>,
        /// Distance the tyre rolls while its cornering force builds up (lateral relaxation length). Defaults to
        /// 0.4 m.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relaxation_length_lat_m: Option<Q>,
        /// Camber stiffness as a share of cornering stiffness: how much sideways force leaning the wheel one
        /// radian gives, compared with one radian of slip angle. Road tyres are around 0.05 to 0.15. Defaults to 0.1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        camber_stiffness_ratio: Option<Q>,
        /// Tread depth, mm: grooves that clear water from under the tyre. A slick has none and aquaplanes at a
        /// much lower speed on standing water. Defaults to 6 mm (a part-worn road tyre).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tread_depth_mm: Option<Q>,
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
        /// Roll centre height above the ground. Cornering force is passed into the body here, so a higher roll
        /// centre means less body roll and more jacking. Defaults to 0 (forces act at the ground).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roll_centre_height_m: Option<Q>,
        /// Anti-dive (front) or anti-squat (rear), percent: the share of the pitch load transfer that goes through
        /// the links instead of the springs, for braking (front) or driving (rear) force on this axle.
        /// Defaults to 0.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anti_pitch_pct: Option<Q>,
        /// Static camber, degrees. Negative leans the top of the wheel in. Defaults to 0.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        static_camber_deg: Option<Q>,
        /// How far the wheel leans with the body as it rolls, degrees of wheel lean per degree of roll: 1 leans
        /// fully with the body, 0 stays upright (good camber recovery). Defaults to 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roll_camber: Option<Q>,
    },
    /// Brakes for one axle (both sides).
    Brakes {
        axle: Axle,
        disc_diameter_mm: Q,
        /// Maximum braking torque for the whole axle.
        max_torque_nm: Q,
        /// What the discs are made of, which sets the temperature they work at. Defaults to cast iron.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        disc_material: Option<DiscMaterial>,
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
        /// Body shape the renderer draws. Left out, a roadster.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<Q<BodyStyle>>,
    },
    /// Aerodynamics. Lift areas are lift coefficient times area; negative means downforce.
    Aero {
        drag_coefficient: Q,
        frontal_area_m2: Q,
        lift_area_front_m2: Q,
        lift_area_rear_m2: Q,
        /// Static ride height at which the lift areas apply, m. Give it with `ride_height_gain` for a car whose
        /// floor and wings work close to the ground.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ride_height_m: Option<Q>,
        /// Ground effect: fractional change in downforce per fraction of ride height lost. 0.5 means downforce
        /// rises 50% when the ride height halves. The floor stalls below 30% of the static ride height.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ride_height_gain: Option<Q>,
    },
    /// Exhaust system, from the manifold back. Optional: a car without one uses a stock-sounding default.
    Exhaust {
        /// Header design. Unequal-length headers on a flat or V engine give the off-beat rumble.
        header: Q<HeaderKind>,
        /// Mass of the whole system. Fitting a lighter or heavier exhaust changes the car's mass by the difference.
        mass_kg: Q,
        /// Engine torque at every rpm is multiplied by this. 1.0 for the stock system; a freer-flowing system
        /// gives a little more, a restrictive one less.
        torque_scale: Q,
        sound: ExhaustSound,
    },
}

/// Body shape, for drawing the car.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BodyStyle {
    /// Open two-seater with a long bonnet and short tail.
    Roadster,
    /// Tall five-door with the roof running to a blunt tail.
    Hatchback,
    /// Front-engined coupe with a long bonnet and a fastback roof.
    Coupe,
    /// Mid-engined coupe: short nose, cabin forward, engine behind the seats.
    MidEngine,
    /// Open-wheel single-seater with wings.
    Formula,
}

/// Cylinder layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum EngineLayout {
    Inline,
    V,
    Flat,
    Rotary,
}

/// Exhaust header design.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HeaderKind {
    /// Equal-length runners: pulses arrive evenly spaced.
    EqualLength,
    /// Unequal-length runners: pulses arrive bunched, giving a burble.
    UnequalLength,
    /// Each bank has its own pipe all the way out (no crossover), so each bank's firing rhythm is heard separately.
    DualSeparate,
}

/// How an exhaust sounds. One provenance covers the block, since these are tuning values, usually estimated
/// from recordings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ExhaustSound {
    /// Loudness relative to the stock MX-5 system, 0.2 to 4.
    pub loudness: f64,
    /// How much the silencers soften the sound, 0 (straight pipe) to 1 (very quiet).
    pub muffling: f64,
    /// Main pipe resonance in hertz: the drone you hear at cruise. Longer, wider pipes are lower.
    pub resonance_hz: f64,
    /// Pops and crackles on a closed throttle at high rpm, 0 (none) to 1 (lots).
    pub crackle: f64,
    #[serde(flatten)]
    pub prov: Provenance,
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
            Component::Exhaust { .. } => "exhaust".into(),
        }
    }
}

impl Component {
    /// The component's own mass, where the format records one.
    pub fn mass(&self) -> Option<f64> {
        match self {
            Component::Engine { mass_kg, .. } => mass_kg.as_ref().map(|m| m.v),
            Component::Exhaust { mass_kg, .. } => Some(mass_kg.v),
            _ => None,
        }
    }

    /// Where a change in this component's mass lands: the share carried by the front axle. Model assumption for
    /// a front-engined car: an engine sits just behind the front axle, an exhaust runs most of the car's length.
    fn front_share_of_mass(&self) -> f64 {
        match self {
            Component::Engine { .. } => 0.85,
            Component::Exhaust { .. } => 0.35,
            _ => 0.5,
        }
    }
}

pub(crate) fn provenance_note(p: &Provenance) -> String {
    match p {
        Provenance::Published(s) => format!("Published value (source {s})"),
        Provenance::Measured(s) => format!("Measured value (source {s})"),
        Provenance::Estimated(why) => {
            // Keep the first reason only, so swapping parts back and forth doesn't grow the note.
            let first = why.split(" with the ").next().unwrap_or(why);
            first.to_string()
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

/// Slots a car may fill but doesn't have to.
pub const OPTIONAL_SLOTS: [&str; 1] = ["exhaust"];

/// A real-world performance figure used to check the physics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    #[serde(rename = "zero_to_60_mph_s")]
    ZeroTo60MphS,
    #[serde(rename = "zero_to_100_kmh_s")]
    ZeroTo100KmhS,
    QuarterMileS,
    TopSpeedKmh,
    /// Fuel use over the NEDC drive cycle, litres per 100 km (the combined figure).
    #[serde(rename = "nedc_l_per_100km")]
    NedcLPer100Km,
}

/// A complete vehicle file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
    /// What the fitted upgrades look like, one per group (see [`crate::Upgrade`]). Stock cars have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<crate::Look>,
}

impl Vehicle {
    /// Turn an upgrade part (one with `relative_to`) into the component it makes on this car: each number changes
    /// by the same ratio it changes the reference car's component (or by the same amount, for signed values,
    /// positions and masses), and words and choices are taken from the part. A list of a different length from
    /// the reference car's (gear ratios on a car with more gears) is left as this car has it. On the reference car
    /// itself this gives exactly the part's values. Parts without `relative_to` come back unchanged.
    ///
    /// Returns an error if adapting produces a non-finite number or an invalid component shape.
    pub fn try_adapt_part(&self, part: &Part, reference: &Vehicle) -> Result<Part, String> {
        let slot = part.component.slot();
        let (Some(car), Some(refc)) = (self.component(&slot), reference.component(&slot)) else {
            return Ok(part.clone());
        };
        if part.relative_to.is_none() {
            return Ok(part.clone());
        }
        let to = |c: &Component| {
            serde_json::to_value(c).map_err(|e| format!("part serialization failed: {e}"))
        };
        let (pv, cv, rv) = (to(&part.component)?, to(car)?, to(refc)?);
        // Start from this car's component, so fields the part doesn't mention stay as the car has them.
        let mut out = cv.clone();
        let o = out
            .as_object_mut()
            .ok_or_else(|| "component is not an object".to_string())?;
        let p_obj = pv
            .as_object()
            .ok_or_else(|| "part component is not an object".to_string())?;
        for (k, p) in p_obj {
            o.insert(k.clone(), p.clone());
            let (Some(c), Some(r)) = (cv.get(k), rv.get(k)) else {
                continue;
            };
            if c == r && !KEEP_FIELDS.contains(&k.as_str()) {
                // This car has the reference car's value: the part's own value and provenance apply as they are.
                continue;
            }
            if KEEP_FIELDS.contains(&k.as_str()) {
                o.insert(k.clone(), c.clone());
                continue;
            }
            let (Some(pn), Some(cn), Some(rn)) = (p.get("v"), c.get("v"), r.get("v")) else {
                continue;
            };
            let add = ADD_FIELDS.contains(&k.as_str());
            let one = |p: f64, c: f64, r: f64| {
                if !add && r > 0.0 && p > 0.0 && c > 0.0 {
                    c * p / r
                } else {
                    c + (p - r)
                }
            };
            let v = match (pn, cn, rn) {
                (
                    serde_json::Value::Number(p),
                    serde_json::Value::Number(c),
                    serde_json::Value::Number(r),
                ) => {
                    let (Some(p), Some(c), Some(r)) = (p.as_f64(), c.as_f64(), r.as_f64()) else {
                        continue;
                    };
                    if (p - r).abs() < 1e-12 {
                        cn.clone()
                    } else {
                        let adapted = one(p, c, r);
                        if !adapted.is_finite() {
                            return Err(format!(
                                "{}: adapting {slot}.{k} produced a non-finite number",
                                part.id
                            ));
                        }
                        serde_json::json!(adapted)
                    }
                }
                (
                    serde_json::Value::Array(p),
                    serde_json::Value::Array(c),
                    serde_json::Value::Array(r),
                ) => {
                    let nums = |a: &Vec<serde_json::Value>| {
                        a.iter().map(|x| x.as_f64()).collect::<Option<Vec<f64>>>()
                    };
                    match (nums(p), nums(c), nums(r)) {
                        (Some(p), Some(c), Some(r)) if p.len() == r.len() && c.len() == r.len() => {
                            let mut adapted = Vec::with_capacity(p.len());
                            for ((&p, &c), &r) in p.iter().zip(&c).zip(&r) {
                                let val = one(p, c, r);
                                if !val.is_finite() {
                                    return Err(format!(
                                        "{}: adapting {slot}.{k} produced a non-finite number",
                                        part.id
                                    ));
                                }
                                adapted.push(val);
                            }
                            serde_json::json!(adapted)
                        }
                        _ => cn.clone(),
                    }
                }
                _ => continue,
            };
            if &v == cn && pn != cn {
                // A list this car can't take (different length): keep the car's own, with its own provenance.
                o.insert(k.clone(), c.clone());
                continue;
            }
            let why = match p.get("est").or(p.get("src")) {
                Some(serde_json::Value::String(e)) => format!(
                    "{e} Adapted from {}: the same {} as on that car.",
                    part.relative_to.as_deref().unwrap_or(""),
                    if add { "change" } else { "ratio" }
                ),
                _ => "Adapted from the part's reference car.".into(),
            };
            o.insert(k.clone(), serde_json::json!({ "v": v, "est": why }));
        }
        let mut adapted = part.clone();
        adapted.component = serde_json::from_value(out)
            .map_err(|e| format!("{}: adapted component is invalid: {e}", part.id))?;
        Ok(adapted)
    }

    /// Infallible wrapper over [`Vehicle::try_adapt_part`]: returns the original part unchanged if adapting fails.
    pub fn adapt_part(&self, part: &Part, reference: &Vehicle) -> Part {
        self.try_adapt_part(part, reference)
            .unwrap_or_else(|_| part.clone())
    }

    /// The component in a slot, if present.
    pub fn component(&self, slot: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.slot() == slot)
    }

    /// Fit a part: replace the component in the part's slot (or add it), and bring its sources along.
    /// If both the old and the new component give their mass, the body's mass and weight distribution change by
    /// the difference (and become estimated values that say so).
    pub fn fit(&mut self, part: &Part) {
        let slot = part.component.slot();
        if let (Some(old), Some(new)) = (
            self.component(&slot).and_then(Component::mass),
            part.component.mass(),
        ) {
            let delta = new - old;
            let front = part.component.front_share_of_mass();
            if let Some(Component::Body {
                mass_kg,
                front_weight_share,
                ..
            }) = self.components.iter_mut().find(|c| c.slot() == "body")
            {
                if delta.abs() > 1e-9 {
                    let m0 = mass_kg.v;
                    let m1 = (m0 + delta).max(1.0);
                    let share = (front_weight_share.v * m0 + front * delta) / m1;
                    let why = format!(
                        "{} with the {} part fitted: {:+.1} kg, {:.0}% of it on the front axle",
                        provenance_note(&mass_kg.prov),
                        slot,
                        delta,
                        front * 100.0
                    );
                    mass_kg.v = m1;
                    mass_kg.prov = Provenance::Estimated(why.clone());
                    front_weight_share.v = share.clamp(0.05, 0.95);
                    front_weight_share.prov = Provenance::Estimated(why);
                }
            }
        }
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Part {
    pub format: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub component: Component,
    /// The id of the vehicle this part's values were written for. When set, the part is an upgrade rather than a
    /// replacement: fitted to any car, it makes the same change to that car's own component as it makes to the
    /// reference car's (see [`Vehicle::adapt_part`]). Left out, the part's values are used as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_to: Option<String>,
    #[serde(default)]
    pub sources: Vec<Source>,
}

/// Fields an upgrade changes by adding its difference rather than by scaling: signed values, positions, and
/// masses (a lighter panel saves the same kilograms on any car).
const ADD_FIELDS: &[&str] = &[
    "lift_area_front_m2",
    "lift_area_rear_m2",
    "static_camber_deg",
    "roll_centre_height_m",
    "anti_pitch_pct",
    "roll_camber",
    "cg_height_m",
    "front_weight_share",
    "mass_kg",
];

/// Fields an upgrade never changes: they describe the car, not the part.
const KEEP_FIELDS: &[&str] = &[
    "driven_axle",
    "axle",
    "type",
    "cylinders",
    "firing_order",
    "left_bank",
];

#[cfg(test)]
mod tests {
    use super::*;

    const MX5: &str = include_str!("../../../vehicles/mx5-nd2.json");
    const LFA: &str = include_str!("../../../vehicles/v10-supercar-lfa.json");

    #[test]
    fn try_adapt_part_handles_engine_integer_fields_and_overflow_without_panicking() {
        let mx5 = crate::parse_vehicle(MX5).unwrap();
        let lfa = crate::parse_vehicle(LFA).unwrap();

        // Engine part relative to MX-5 (4 cyl) fitted to LFA (10 cyl): must not panic trying to
        // write a float into integer fields like cylinders / firing_order / left_bank.
        let engine_comp = mx5.component("engine").unwrap().clone();
        let engine_part = Part {
            format: crate::PART_FORMAT.into(),
            id: "test-engine-upgrade".into(),
            name: "Test engine upgrade".into(),
            description: String::new(),
            component: engine_comp,
            relative_to: Some(mx5.id.clone()),
            sources: mx5.sources.clone(),
        };
        let adapted = lfa.try_adapt_part(&engine_part, &mx5).unwrap();
        if let Component::Engine { cylinders, .. } = &adapted.component {
            assert_eq!(cylinders.as_ref().map(|c| c.v), Some(10));
        } else {
            panic!("expected engine component");
        }

        // Overflowing numeric scaling must return Err cleanly instead of panicking on from_value.
        let mut huge_spring = mx5.component("suspension.front").unwrap().clone();
        if let Component::Suspension {
            spring_rate_n_per_m,
            ..
        } = &mut huge_spring
        {
            spring_rate_n_per_m.v = f64::MAX;
        }
        let bad_part = Part {
            format: crate::PART_FORMAT.into(),
            id: "overflow-springs".into(),
            name: "Overflow springs".into(),
            description: String::new(),
            component: huge_spring,
            relative_to: Some(mx5.id.clone()),
            sources: vec![],
        };
        assert!(lfa.try_adapt_part(&bad_part, &mx5).is_err());
        // Infallible wrapper falls back cleanly without panicking.
        let fallback = lfa.adapt_part(&bad_part, &mx5);
        assert_eq!(fallback.id, bad_part.id);
    }
}
