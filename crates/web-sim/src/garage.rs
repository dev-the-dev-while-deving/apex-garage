//! The garage: the built-in parts catalogue, checking uploaded parts, building a car from parts, and the
//! performance figures the before/after comparison shows. Pure functions over JSON text, so the page can call them
//! through the worker and the tests can call them directly.

use apex_sim::{validation, ParamsError, VehicleParams};
use apex_spec::{Component, Part, Report, Severity, Vehicle};
use serde_json::{json, Value};

/// Every part that ships with the game. Kept in `parts/`, checked by the validator in CI and by the tests.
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

fn issues(r: &Report, severity: Severity) -> Vec<Value> {
    r.issues
        .iter()
        .filter(|i| i.severity == severity)
        .map(|i| json!({ "path": i.path, "message": i.message }))
        .collect()
}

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
    let o = v.as_object_mut().expect("object");
    o.insert("ok".into(), (r.errors().count() == 0).into());
    o.insert("id".into(), part.id.clone().into());
    o.insert("name".into(), part.name.clone().into());
    o.insert("description".into(), part.description.clone().into());
    o.insert("slot".into(), part.component.slot().into());
    v
}

/// What a part changes on a car: each number of the part's slot that differs, with the car's value before and
/// after (after adapting an upgrade to this car), as JSON `[{field, before, after}]`. Lists (gear ratios) are
/// summed up by their first and last entries.
pub fn part_changes(base: &str, part: &str) -> Result<Value, String> {
    let car = apex_spec::parse_vehicle(base).map_err(|e| e.to_string())?;
    let part: Part = apex_spec::parse_part(part).map_err(|e| e.to_string())?;
    let part = match part.relative_to.as_deref().and_then(stock_car) {
        Some(reference) => car.adapt_part(&part, &reference),
        None => part,
    };
    let slot = part.component.slot();
    let before = car
        .component(&slot)
        .map(|c| serde_json::to_value(c).expect("serializes"))
        .unwrap_or(Value::Null);
    let after = serde_json::to_value(&part.component).expect("serializes");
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
    for p in list {
        let part: Part = serde_json::from_value(p).map_err(|e| format!("part: {e}"))?;
        let r = apex_spec::validate_part(&part);
        if let Some(e) = r.errors().next() {
            return Err(format!("{}: {} {}", part.id, e.path, e.message));
        }
        // An upgrade written for another car makes the same change to this car's own component.
        let part = match part.relative_to.as_deref().and_then(stock_car) {
            Some(reference) => car.adapt_part(&part, &reference),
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
    let e = &p.engine;
    let mut best = (0.0, 0.0);
    let mut rpm = e.idle_rpm;
    while rpm <= e.redline_rpm {
        let kw = e.full_torque(rpm) * rpm * std::f64::consts::TAU / 60.0 / 1000.0;
        if kw > best.0 {
            best = (kw, rpm);
        }
        rpm += 50.0;
    }
    best
}

/// A dyno sheet: the engine's full-throttle torque and power from idle to the redline, at the crank and (through
/// the gearbox's efficiency) at the wheels, every 100 rpm.
pub fn dyno(car: &Vehicle) -> Result<Value, ParamsError> {
    let p = VehicleParams::from_spec(car)?;
    let e = &p.engine;
    let eff = p.transmission.efficiency;
    let (mut rpm, mut torque, mut power, mut wheel) = (vec![], vec![], vec![], vec![]);
    let mut r = (e.idle_rpm / 100.0).ceil() * 100.0;
    while r <= e.redline_rpm + 1e-6 {
        let t = e.full_torque(r);
        let kw = t * r * std::f64::consts::TAU / 60.0 / 1000.0;
        rpm.push(r);
        torque.push((t * 10.0).round() / 10.0);
        power.push((kw * 10.0).round() / 10.0);
        wheel.push((kw * eff * 10.0).round() / 10.0);
        r += 100.0;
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

/// The figures the garage compares: the car's make-up and the robot driver's test runs, all in realistic mode
/// (the same runs `docs/validation.md` reports).
pub fn performance(car: &Vehicle) -> Result<Value, ParamsError> {
    let p = VehicleParams::from_spec(car)?;
    let (kw, kw_rpm) = peak_power(&p);
    let r = validation::run(car)?;
    Ok(json!({
        "mass_kg": p.mass,
        "front_weight_pct": 100.0 * p.cg_to_rear / p.wheelbase,
        "peak_power_kw": kw,
        "peak_power_rpm": kw_rpm,
        "peak_torque_nm": p.engine.peak_torque(),
        "peak_torque_rpm": p.engine.peak_torque_rpm(),
        "redline_rpm": p.engine.redline_rpm,
        "kw_per_tonne": kw / p.mass * 1000.0,
        "zero_to_100_kmh_s": r.acceleration.zero_to_100_kmh_s,
        "quarter_mile_s": r.acceleration.quarter_mile_s,
        "top_speed_kmh": r.acceleration.top_speed_kmh,
        "braking_100_0_m": r.braking.distance_m,
        "max_lateral_g": r.cornering.max_lateral_g,
        "roll_deg_per_g": r.cornering.roll_gradient_deg_per_g,
        "understeer_deg_per_g": r.cornering.understeer_gradient_deg_per_g,
        "max_squat_deg": r.acceleration.max_squat_deg,
        "max_dive_deg": r.braking.max_dive_deg,
    }))
}
