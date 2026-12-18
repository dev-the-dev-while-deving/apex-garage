//! The garage: the built-in parts catalogue, checking uploaded parts, building a car from parts, and the
//! performance figures the before/after comparison shows. Pure functions over JSON text, so the page can call them
//! through the worker and the tests can call them directly.

use apex_sim::{validation, ParamsError, VehicleParams};
#[cfg(feature = "full-catalog")]
use apex_spec::{Component, Report, Severity};
use apex_spec::{Part, Vehicle};
use serde_json::{json, Value};

/// Every part that ships with the game. Kept in `parts/`, checked by the validator in CI and by the tests.
#[cfg(feature = "full-catalog")]
pub const CATALOGUE: &[&str] = &[
    include_str!("../../../parts/engine-i3-1500.json"),
    include_str!("../../../parts/engine-i4-2000-hirev.json"),
    include_str!("../../../parts/engine-i6-3000.json"),
    include_str!("../../../parts/engine-flat4-2000.json"),
    include_str!("../../../parts/engine-flat6-4000.json"),
    include_str!("../../../parts/engine-v6-3500.json"),
    include_str!("../../../parts/engine-v8-5000-crossplane.json"),
    include_str!("../../../parts/engine-v8-4500-flatplane.json"),
    include_str!("../../../parts/engine-v10-5200.json"),
    include_str!("../../../parts/engine-v12-6500.json"),
    include_str!("../../../parts/engine-rotary-twin-1300.json"),
    include_str!("../../../parts/exhaust-sport-catback.json"),
    include_str!("../../../parts/exhaust-straight-pipe.json"),
    include_str!("../../../parts/exhaust-unequal-headers.json"),
    include_str!("../../../parts/exhaust-true-dual.json"),
    include_str!("../../../parts/exhaust-quiet-touring.json"),
    include_str!("../../../parts/example-sticky-tyres.json"),
    include_str!("../../../parts/coilovers-front.json"),
    include_str!("../../../parts/coilovers-rear.json"),
    include_str!("../../../parts/lsd-clutch.json"),
    include_str!("../../../parts/brakes-big-front.json"),
    include_str!("../../../parts/brakes-big-rear.json"),
    include_str!("../../../parts/aero-kit.json"),
    include_str!("../../../parts/gearbox-close-ratio.json"),
    include_str!("../../../parts/steering-quick-rack.json"),
    include_str!("../../../parts/body-lightweight.json"),
];

include!("upgrades_list.rs");

/// The upgrades that fit a car, as JSON objects (the files themselves), in catalogue order.
pub fn upgrades_for(car_id: &str) -> Vec<Value> {
    UPGRADES
        .iter()
        .filter_map(|t| serde_json::from_str::<Value>(t).ok())
        .filter(|u| {
            u["fits"]
                .as_array()
                .is_some_and(|f| f.is_empty() || f.iter().any(|x| x == car_id))
        })
        .collect()
}

/// Whether a JSON file is an upgrade (rather than a part).
fn is_upgrade(v: &Value) -> bool {
    v["format"]
        .as_str()
        .is_some_and(|f| f.starts_with("apex-upgrade/"))
}

#[cfg(feature = "full-catalog")]
fn issues(r: &Report, severity: Severity) -> Vec<Value> {
    r.issues
        .iter()
        .filter(|i| i.severity == severity)
        .map(|i| json!({ "path": i.path, "message": i.message }))
        .collect()
}

#[cfg(feature = "full-catalog")]
fn report_json(r: &Report) -> Value {
    json!({
        "errors": issues(r, Severity::Error),
        "warnings": issues(r, Severity::Warning),
        "published": r.published,
        "measured": r.measured,
        "estimated": r.estimated,
    })
}

/// Check a part file. Always answers: `ok` is false when the file can't be read or has errors.
/// Gives the part's id, name, description and slot when it could be read.
#[cfg(feature = "full-catalog")]
pub fn check_part(text: &str) -> Value {
    let part: Part = match apex_spec::parse_part(text) {
        Ok(p) => p,
        Err(e) => {
            return json!({
                "ok": false,
                "errors": [{ "path": "", "message": e.to_string() }],
                "warnings": [],
                "published": 0, "measured": 0, "estimated": 0,
            })
        }
    };
    let r = apex_spec::validate_part(&part);
    let mut v = report_json(&r);
    if let Some(o) = v.as_object_mut() {
        o.insert("ok".into(), (r.errors().count() == 0).into());
        o.insert("id".into(), part.id.clone().into());
        o.insert("name".into(), part.name.clone().into());
        o.insert("description".into(), part.description.clone().into());
        o.insert("slot".into(), part.component.slot().into());
    }
    v
}

/// What a part changes on a car: each number of the part's slot that differs, with the car's value before and
/// after (after adapting an upgrade to this car), as JSON `[{field, before, after}]`. Lists (gear ratios) are
/// summed up by their first and last entries.
#[cfg(feature = "full-catalog")]
pub fn part_changes(base: &str, part: &str) -> Result<Value, String> {
    let car = apex_spec::parse_vehicle(base).map_err(|e| e.to_string())?;
    if let Ok(v) = serde_json::from_str::<Value>(part) {
        if is_upgrade(&v) {
            return upgrade_changes(&car, v);
        }
    }
    let part: Part = apex_spec::parse_part(part).map_err(|e| e.to_string())?;
    let part = match part.relative_to.as_deref().and_then(stock_car) {
        Some(reference) => car.try_adapt_part(&part, &reference)?,
        None => part,
    };
    let slot = part.component.slot();
    let before = match car.component(&slot) {
        Some(c) => serde_json::to_value(c).map_err(|e| e.to_string())?,
        None => Value::Null,
    };
    let after = serde_json::to_value(&part.component).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let Some(fields) = after.as_object() else {
        return Ok(json!(out));
    };
    for (k, a) in fields {
        let b = before
            .get(k)
            .and_then(|q| q.get("v"))
            .cloned()
            .unwrap_or(Value::Null);
        let a = a.get("v").cloned().unwrap_or(Value::Null);
        if a == b || a.is_null() {
            continue;
        }
        out.push(json!({ "field": k, "before": b, "after": a }));
    }
    // Mass moves with the engine and exhaust.
    let fitted = {
        let mut c = car.clone();
        c.fit(&part);
        c
    };
    if let (Some(Component::Body { mass_kg: m0, .. }), Some(Component::Body { mass_kg: m1, .. })) =
        (car.component("body"), fitted.component("body"))
    {
        if slot != "body" && (m0.v - m1.v).abs() > 1e-6 {
            out.push(json!({ "field": "car mass_kg", "before": m0.v, "after": m1.v }));
        }
    }
    Ok(json!(out))
}

/// What an upgrade changes on a car: every changed number, as `[{field, before, after}]` with the slot in front
/// of the field ("aero lift_area_rear_m2").
#[cfg(feature = "full-catalog")]
fn upgrade_changes(car: &Vehicle, v: Value) -> Result<Value, String> {
    let u: apex_spec::Upgrade = serde_json::from_value(v).map_err(|e| format!("upgrade: {e}"))?;
    let mut after = car.clone();
    after.apply_upgrade(&u)?;
    let mut out = Vec::new();
    for c in &after.components {
        let slot = c.slot();
        let a = serde_json::to_value(c).map_err(|e| e.to_string())?;
        let b = match car.component(&slot) {
            Some(c) => serde_json::to_value(c).map_err(|e| e.to_string())?,
            None => Value::Null,
        };
        let Some(fields) = a.as_object() else {
            continue;
        };
        for (k, av) in fields {
            let (Some(x), y) = (av.get("v"), b.get(k).and_then(|q| q.get("v"))) else {
                continue;
            };
            if Some(x) != y {
                out.push(json!({ "field": format!("{} {k}", slot.replace('.', " ")), "before": y.cloned().unwrap_or(Value::Null), "after": x }));
            }
        }
    }
    Ok(json!(out))
}

/// A stock car by id.
fn stock_car(id: &str) -> Option<Vehicle> {
    crate::STOCK_CARS
        .iter()
        .filter_map(|t| apex_spec::parse_vehicle(t).ok())
        .find(|v| v.id == id)
}

/// Fit parts to a base vehicle, in order, and check the result. `parts` is a JSON array of part files (objects).
/// Fails if a part or the finished car does not pass the validator.
pub fn build_vehicle(base: &str, parts: &str) -> Result<Vehicle, String> {
    let mut car = apex_spec::parse_vehicle(base).map_err(|e| e.to_string())?;
    let list: Vec<Value> = serde_json::from_str(parts).map_err(|e| format!("parts list: {e}"))?;
    let mut groups: Vec<String> = Vec::new();
    for p in list {
        if is_upgrade(&p) {
            let u: apex_spec::Upgrade =
                serde_json::from_value(p).map_err(|e| format!("upgrade: {e}"))?;
            let r = apex_spec::validate_upgrade(&u);
            if let Some(e) = r.errors().next() {
                return Err(format!("{}: {} {}", u.id, e.path, e.message));
            }
            // One per group, so two wings never add their downforce together.
            if groups.contains(&u.group) {
                return Err(format!("two upgrades in the {} group", u.group));
            }
            groups.push(u.group.clone());
            car.apply_upgrade(&u)?;
            continue;
        }
        let part: Part = serde_json::from_value(p).map_err(|e| format!("part: {e}"))?;
        let r = apex_spec::validate_part(&part);
        if let Some(e) = r.errors().next() {
            return Err(format!("{}: {} {}", part.id, e.path, e.message));
        }
        // An upgrade written for another car makes the same change to this car's own component.
        let part = match part.relative_to.as_deref().and_then(stock_car) {
            Some(reference) => car.try_adapt_part(&part, &reference)?,
            None => part,
        };
        car.fit(&part);
    }
    let r = apex_spec::validate_vehicle(&car);
    if let Some(e) = r.errors().next() {
        return Err(format!("the finished car: {} {}", e.path, e.message));
    }
    Ok(car)
}

/// Peak power from the full-throttle curve (with the exhaust's torque scale), sampled every 50 rpm: `(kW, rpm)`.
fn peak_power(p: &VehicleParams) -> (f64, f64) {
    let (w, rpm) = p.engine.peak_power();
    (w / 1000.0, rpm)
}

/// A dyno sheet: the engine's full-throttle torque and power from idle to the redline, at the crank and (through
/// the gearbox's efficiency) at the wheels, every 100 rpm.
#[cfg(feature = "full-catalog")]
pub fn dyno(car: &Vehicle) -> Result<Value, ParamsError> {
    let p = VehicleParams::from_spec(car)?;
    let e = &p.engine;
    let eff = p.transmission.efficiency;
    let (mut rpm, mut torque, mut power, mut wheel) = (vec![], vec![], vec![], vec![]);
    if e.idle_rpm.is_finite() && e.redline_rpm.is_finite() {
        let lo = e
            .idle_rpm
            .clamp(0.0, apex_sim::params::EngineParams::MAX_SAMPLE_RPM);
        let hi = e
            .redline_rpm
            .clamp(0.0, apex_sim::params::EngineParams::MAX_SAMPLE_RPM);
        let start = (lo / 100.0).ceil() * 100.0;
        if start <= hi + 1e-6 {
            let steps = (((hi + 1e-6) - start) / 100.0).floor() as usize;
            for i in 0..=steps {
                let r = start + i as f64 * 100.0;
                let t = e.full_torque(r);
                let kw = t * r * std::f64::consts::TAU / 60.0 / 1000.0;
                rpm.push(r);
                torque.push((t * 10.0).round() / 10.0);
                power.push((kw * 10.0).round() / 10.0);
                wheel.push((kw * eff * 10.0).round() / 10.0);
            }
        }
    }
    let (kw, kw_rpm) = peak_power(&p);
    let (nm, nm_rpm) =
        rpm.iter().zip(&torque).fold(
            (0.0f64, 0.0f64),
            |b, (&r, &t)| if t > b.0 { (t, r) } else { b },
        );
    Ok(json!({
        "rpm": rpm,
        "torque_nm": torque,
        "power_kw": power,
        "wheel_kw": wheel,
        "idle_rpm": e.idle_rpm,
        "redline_rpm": e.redline_rpm,
        "peak_power_kw": kw,
        "peak_power_rpm": kw_rpm,
        "peak_torque_nm": nm,
        "peak_torque_rpm": nm_rpm,
        "efficiency": eff,
    }))
}

/// The circuit performance classes are measured on (not raced).
#[cfg(feature = "full-catalog")]
pub const CLASS_TRACK: &str = include_str!("../../../tracks/class-reference.json");

/// Performance classes, slowest first, with the lowest index each starts at.
#[cfg(feature = "full-catalog")]
pub const CLASSES: &[(&str, u32)] = &[
    ("D", 100),
    ("C", 400),
    ("B", 500),
    ("A", 600),
    ("S1", 700),
    ("S2", 800),
    ("X", 900),
];

/// The class a performance index falls in.
#[cfg(feature = "full-catalog")]
pub fn class_name(pi: u32) -> &'static str {
    CLASSES
        .iter()
        .rev()
        .find(|(_, from)| pi >= *from)
        .map_or("D", |(c, _)| c)
}

/// The performance index (100 to 999) for an estimated lap of the class circuit, s. It rises 52 points for every
/// 1 m/s of average speed, from 420 for the stock MX-5 (a lap at 34.75 m/s), so the stock road cars spread from C to
/// A and anything near a racing car reaches X.
#[cfg(feature = "full-catalog")]
pub fn performance_index(lap_s: f64, length_m: f64) -> u32 {
    let v = length_m / lap_s.max(1.0);
    (420.0 + 52.0 * (v - 34.75)).round().clamp(100.0, 999.0) as u32
}

#[cfg(feature = "full-catalog")]
fn class_track() -> &'static apex_spec::Track {
    static TRACK: std::sync::OnceLock<apex_spec::Track> = std::sync::OnceLock::new();
    TRACK.get_or_init(|| apex_spec::parse_track(CLASS_TRACK).expect("the class circuit loads"))
}

#[cfg(feature = "full-catalog")]
fn class_from_limits(limits: &apex_sim::racing_line::CarLimits) -> Value {
    let line = apex_sim::racing_line::racing_line(class_track(), limits);
    let lap = apex_sim::racing_line::lap_time(&line);
    let length: f64 = (0..line.len())
        .map(|i| {
            let (a, b) = (line[i].pos, line[(i + 1) % line.len()].pos);
            (a[0] - b[0]).hypot(a[1] - b[1])
        })
        .sum();
    let pi = performance_index(lap, length);
    json!({ "lap_s": lap, "pi": pi, "class": class_name(pi) })
}

/// Build [`apex_sim::racing_line::CarLimits`] from already-completed braking and cornering runs, matching
/// [`apex_sim::racing_line::CarLimits::from_spec`] identically without re-running the tests.
#[cfg(feature = "full-catalog")]
fn limits_from_runs(
    p: &VehicleParams,
    brake: &validation::BrakingRun,
    corner: &validation::CorneringRun,
) -> apex_sim::racing_line::CarLimits {
    const G: f64 = 9.81;
    let v0: f64 = 100.0 / 3.6;
    let peak = p.engine.peak_power().0;
    let front_share = p.cg_to_rear / p.wheelbase;
    let (driven_share, k) = match p.transmission.driven_axle {
        apex_spec::Axle::Front => (front_share, -1.0),
        apex_spec::Axle::Rear => (1.0 - front_share, 1.0),
    };
    let lateral = corner.max_lateral_g * G;
    let mu = lateral / G * 1.1;
    let transfer = (1.0 - k * mu * p.cg_height / p.wheelbase).max(0.5);
    apex_sim::racing_line::CarLimits {
        mass: p.mass,
        lateral,
        braking: (v0 * v0 / (2.0 * brake.distance_m.max(1.0))).max(lateral * 0.7),
        wheel_power: peak * p.transmission.efficiency,
        traction: mu * G * driven_share / transfer,
        drag_area: p.aero.drag_area,
        downforce_area: -(p.aero.lift_area_front + p.aero.lift_area_rear),
    }
}

/// A car's class: its estimated flying lap of the class circuit from the racing line its limits allow, and the
/// index and class that lap gives. The same for every player, so online rooms can limit cars by it.
#[cfg(feature = "full-catalog")]
pub fn class_of(car: &Vehicle) -> Result<Value, ParamsError> {
    let limits = apex_sim::racing_line::CarLimits::from_spec(car)?;
    Ok(class_from_limits(&limits))
}

/// The figures the garage compares: the car's make-up and the robot driver's test runs, all in realistic mode
/// (the same runs `docs/validation.md` reports). Runs acceleration, braking and cornering once each and reuses
/// braking and cornering to score the performance class, skipping the 1,180 s NEDC cycle (see [`efficiency`]).
pub fn performance(car: &Vehicle) -> Result<Value, ParamsError> {
    let p = VehicleParams::from_spec(car)?;
    let (kw, kw_rpm) = peak_power(&p);
    let acceleration = validation::acceleration(car, apex_sim::Mode::Realistic, 120.0)?;
    let braking = validation::braking(car, apex_sim::Mode::Realistic)?;
    let cornering = validation::cornering(car, apex_sim::Mode::Realistic, 60.0, 2)?;
    #[cfg_attr(not(feature = "full-catalog"), allow(unused_mut))]
    let mut out = json!({
        "mass_kg": p.mass,
        "front_weight_pct": 100.0 * p.cg_to_rear / p.wheelbase,
        "peak_power_kw": kw,
        "peak_power_rpm": kw_rpm,
        "peak_torque_nm": p.engine.peak_torque(),
        "peak_torque_rpm": p.engine.peak_torque_rpm(),
        "redline_rpm": p.engine.redline_rpm,
        "kw_per_tonne": kw / p.mass * 1000.0,
        "zero_to_100_kmh_s": acceleration.zero_to_100_kmh_s,
        "quarter_mile_s": acceleration.quarter_mile_s,
        "top_speed_kmh": acceleration.top_speed_kmh,
        "braking_100_0_m": braking.distance_m,
        "max_lateral_g": cornering.max_lateral_g,
        "roll_deg_per_g": cornering.roll_gradient_deg_per_g,
        "understeer_deg_per_g": cornering.understeer_gradient_deg_per_g,
        "max_squat_deg": acceleration.max_squat_deg,
        "max_dive_deg": braking.max_dive_deg,
    });
    #[cfg(feature = "full-catalog")]
    {
        let limits = limits_from_runs(&p, &braking, &cornering);
        let class = class_from_limits(&limits);
        if let Some(o) = out.as_object_mut() {
            o.insert("pi".into(), class["pi"].clone());
            o.insert("lap_s".into(), class["lap_s"].clone());
            o.insert("class".into(), class["class"].clone());
        }
    }
    Ok(out)
}

/// The dawn garage's test-strip figures: runs acceleration, braking and cornering in realistic mode without
/// computing the unused racing-line class score.
pub fn strip_performance(car: &Vehicle) -> Result<Value, ParamsError> {
    let acceleration = validation::acceleration(car, apex_sim::Mode::Realistic, 120.0)?;
    let braking = validation::braking(car, apex_sim::Mode::Realistic)?;
    let cornering = validation::cornering(car, apex_sim::Mode::Realistic, 60.0, 2)?;
    Ok(json!({
        "zero_to_100_kmh_s": acceleration.zero_to_100_kmh_s,
        "top_speed_kmh": acceleration.top_speed_kmh,
        "braking_100_0_m": braking.distance_m,
        "max_lateral_g": cornering.max_lateral_g,
    }))
}

/// The car's efficiency: the NEDC drive cycle in Realistic mode (see [`apex_sim::cycle`]), as
/// `{l_per_100km, mj_per_km, engine_efficiency, rms_error_kmh, losses_mj: {...}}`. The share hub's efficiency
/// boards use the same run, repeated on the server.
#[cfg(feature = "full-catalog")]
pub fn efficiency(car: &apex_spec::Vehicle) -> Result<serde_json::Value, String> {
    let r = apex_sim::cycle::drive(
        car,
        apex_sim::Mode::Realistic,
        &apex_sim::cycle::Trace::nedc(),
    )
    .map_err(|e| e.to_string())?;
    let e = &r.energy;
    let mj = |j: f64| (j / 1e6 * 1000.0).round() / 1000.0;
    Ok(serde_json::json!({
        "cycle": r.cycle,
        "l_per_100km": (r.litres_per_100km * 100.0).round() / 100.0,
        "mj_per_km": (r.mj_per_km * 1000.0).round() / 1000.0,
        "engine_efficiency": e.engine_efficiency().unwrap_or(0.0),
        "distance_m": r.distance_m,
        "rms_error_kmh": r.rms_error_kmh,
        "fuel_mj": mj(e.fuel_j),
        "losses_mj": {
            "engine": mj(e.fuel_j - e.crank_work_j - e.engine_braking_j),
            "aero_drag": mj(e.aero_drag_j),
            "rolling": mj(e.rolling_j),
            "brakes": mj(e.brakes_j),
            "drivetrain": mj(e.drivetrain_j + e.clutch_j),
            "tyre_slip": mj(e.tyre_slip_j),
            "engine_braking": mj(e.engine_braking_j),
        },
    }))
}

/// The hard limits of the test drive: past these a part has broken the car, whatever its file says. Loose on
/// purpose (an F1 car stays inside them); the validator's ranges catch ordinary mistakes first.
#[cfg(feature = "full-catalog")]
const DRIVE_LIMITS: DriveLimits = DriveLimits {
    min_zero_to_100_s: 1.2,
    max_top_speed_kmh: 450.0,
    min_top_speed_kmh: 40.0,
    min_braking_m: 15.0,
    max_lateral_g: 6.0,
    max_energy_error: 0.01,
};

#[cfg(feature = "full-catalog")]
struct DriveLimits {
    min_zero_to_100_s: f64,
    max_top_speed_kmh: f64,
    min_top_speed_kmh: f64,
    min_braking_m: f64,
    max_lateral_g: f64,
    max_energy_error: f64,
}

/// The test drive of the upload checker: fit one part to a car and let the robot driver run it (standing start,
/// a stop from 100 km/h, a steady corner), then check that the physics still holds: every figure finite, the
/// energy books closing, and nothing past [`DRIVE_LIMITS`]. Answers
/// `{ok, errors: [text], warnings: [text], figures: [{key, before, after}]}`, the figures for the car without and
/// with the part.
#[cfg(feature = "full-catalog")]
pub fn test_drive(base: &str, part: &str) -> Value {
    let fail = |e: String| json!({ "ok": false, "errors": [e], "warnings": [], "figures": [] });
    let stock = match apex_spec::parse_vehicle(base) {
        Ok(c) => c,
        Err(e) => return fail(format!("the car: {e}")),
    };
    let fitted = match build_vehicle(base, &format!("[{part}]")) {
        Ok(c) => c,
        Err(e) => return fail(format!("it does not fit this car: {e}")),
    };
    let drive = |car: &Vehicle| -> Result<[f64; 5], ParamsError> {
        let a = validation::acceleration(car, apex_sim::Mode::Realistic, 120.0)?;
        let b = validation::braking(car, apex_sim::Mode::Realistic)?;
        let c = validation::cornering(car, apex_sim::Mode::Realistic, 60.0, 2)?;
        let energy = a
            .energy_balance_error
            .abs()
            .max(b.energy_balance_error.abs())
            .max(c.energy_balance_error.abs());
        Ok([
            a.zero_to_100_kmh_s.unwrap_or(f64::INFINITY),
            a.top_speed_kmh,
            b.distance_m,
            c.max_lateral_g,
            energy,
        ])
    };
    let before = match drive(&stock) {
        Ok(f) => f,
        Err(e) => return fail(format!("the car: {e}")),
    };
    let after = match drive(&fitted) {
        Ok(f) => f,
        Err(e) => return fail(format!("the robot driver could not drive it: {e}")),
    };
    let l = &DRIVE_LIMITS;
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let [t100, top, stop, lat, energy] = after;
    if after[1..].iter().any(|x| !x.is_finite()) || t100.is_nan() {
        errors.push(
            "the physics gave a number that is not finite: something in the file is out of balance"
                .into(),
        );
    }
    if energy > l.max_energy_error {
        errors.push(format!(
            "the energy books did not close ({:.1}% off): the part makes energy from nothing or loses it without a cause",
            energy * 100.0
        ));
    }
    if t100 < l.min_zero_to_100_s {
        errors.push(format!(
            "0-100 km/h in {t100:.2} s: faster than tyres can push a car"
        ));
    } else if t100.is_infinite() {
        warnings.push("the car never reached 100 km/h".into());
    }
    if top > l.max_top_speed_kmh {
        errors.push(format!(
            "top speed {top:.0} km/h is past what the game allows ({:.0})",
            l.max_top_speed_kmh
        ));
    }
    // Allowed (a small engine in a heavy car with tall gears may not pull away), but the player should know.
    if top < l.min_top_speed_kmh {
        warnings.push(format!(
            "on this car the robot driver only reached {top:.0} km/h: the gearing or engine may not suit it"
        ));
    }
    if stop < l.min_braking_m {
        errors.push(format!(
            "stops from 100 km/h in {stop:.1} m: shorter than grip allows"
        ));
    }
    if lat > l.max_lateral_g {
        errors.push(format!("corners at {lat:.1} g: more than any car can"));
    }
    // Big changes are allowed but worth a second look.
    if before[0].is_finite() && t100.is_finite() && t100 < before[0] * 0.6 {
        warnings.push(format!(
            "0-100 km/h drops from {:.1} s to {t100:.1} s: check the numbers are right",
            before[0]
        ));
    }
    if lat > before[3] * 1.3 {
        warnings.push(format!(
            "cornering grip rises from {:.2} g to {lat:.2} g: check the numbers are right",
            before[3]
        ));
    }
    let keys = [
        "zero_to_100_kmh_s",
        "top_speed_kmh",
        "braking_100_0_m",
        "max_lateral_g",
    ];
    let num = |x: f64| if x.is_finite() { json!(x) } else { Value::Null };
    let figures: Vec<Value> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| json!({ "key": k, "before": num(before[i]), "after": num(after[i]) }))
        .collect();
    json!({ "ok": errors.is_empty(), "errors": errors, "warnings": warnings, "figures": figures })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f1() -> &'static str {
        crate::STOCK_CARS
            .iter()
            .find(|t| t.contains("\"id\": \"f1-2025\""))
            .unwrap()
    }

    fn with(id: &str) -> Vehicle {
        let u = upgrades_for("f1-2025")
            .into_iter()
            .find(|u| u["id"] == id)
            .unwrap();
        build_vehicle(f1(), &format!("[{u}]")).unwrap()
    }

    #[test]
    fn the_f1_setup_sheet_has_two_choices_in_six_groups_and_each_builds() {
        let ups = upgrades_for("f1-2025");
        assert_eq!(ups.len(), 12);
        let mut groups: Vec<&str> = ups.iter().map(|u| u["group"].as_str().unwrap()).collect();
        groups.dedup();
        assert_eq!(groups.len(), 6);
        for u in &ups {
            build_vehicle(f1(), &format!("[{u}]")).unwrap();
        }
    }

    #[test]
    fn f1_setup_choices_move_the_numbers_the_way_they_say() {
        let num = |v: &Vehicle, k: &str| performance(v).unwrap()[k].as_f64().unwrap();
        let base = apex_spec::parse_vehicle(f1()).unwrap();
        let top = num(&base, "top_speed_kmh");
        assert!(num(&with("f1-wing-low"), "top_speed_kmh") > top + 3.0);
        assert!(num(&with("f1-gears-short"), "top_speed_kmh") < top - 3.0);
        assert!(num(&with("f1-wing-high"), "max_lateral_g") >= num(&base, "max_lateral_g"));
    }

    #[cfg(feature = "full-catalog")]
    #[test]
    fn malformed_custom_part_adaptation_returns_error_without_panicking() {
        let mut mx5_part: Value = serde_json::from_str(
            CATALOGUE
                .iter()
                .find(|p| p.contains("\"id\": \"coilovers-front\""))
                .unwrap(),
        )
        .unwrap();
        // Force a massive value that overflows f64 when scaled onto a stiffer-sprung car.
        mx5_part["component"]["spring_rate_n_per_m"]["v"] = json!(1.0e308);
        let bad_json = mx5_part.to_string();
        let lfa = crate::STOCK_CARS
            .iter()
            .find(|t| t.contains("\"id\": \"v10-supercar-lfa\""))
            .unwrap();
        assert!(part_changes(lfa, &bad_json).is_err());
        assert!(build_vehicle(lfa, &format!("[{bad_json}]")).is_err());
    }
}
