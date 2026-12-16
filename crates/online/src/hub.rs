//! Checks for what players share: a build uploaded to the share hub is rebuilt here from its stock car, the
//! built-in parts it names and the part files it carries, through the same validator and physics as the game,
//! and its class and drive-cycle efficiency are measured here. Nothing the browser says about the build (its class, its figures) is trusted.

use std::sync::OnceLock;

use apex_web_sim::{garage, STOCK_CARS};
use serde_json::{json, Value};

struct StockClassEntry {
    vehicle: apex_spec::Vehicle,
    class: OnceLock<Value>,
}

fn stock_class_entries() -> &'static [StockClassEntry] {
    static ENTRIES: OnceLock<Vec<StockClassEntry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        STOCK_CARS
            .iter()
            .filter_map(|t| {
                apex_spec::parse_vehicle(t)
                    .ok()
                    .map(|vehicle| StockClassEntry {
                        vehicle,
                        class: OnceLock::new(),
                    })
            })
            .collect()
    })
}

/// Memoized `garage::class_of` for unmodified built-in stock vehicles.
/// Matches exact `Vehicle` equality so modified cars sharing a stock `id` are never served from cache.
fn cached_stock_class(car: &apex_spec::Vehicle) -> Option<Result<Value, String>> {
    let entry = stock_class_entries()
        .iter()
        .find(|e| e.vehicle.id == car.id && e.vehicle == *car)?;
    if let Some(v) = entry.class.get() {
        return Some(Ok(v.clone()));
    }
    match garage::class_of(&entry.vehicle) {
        Ok(v) => {
            let _ = entry.class.set(v.clone());
            Some(Ok(v))
        }
        Err(e) => Some(Err(e.to_string())),
    }
}

/// Slots in the order parts are fitted (matches the garage's slot order).
const SLOT_ORDER: &[&str] = &[
    "engine",
    "exhaust",
    "transmission",
    "differential",
    "tyre.front",
    "tyre.rear",
    "suspension.front",
    "suspension.rear",
    "brakes.front",
    "brakes.rear",
    "steering",
    "aero",
    "body",
];

/// Largest part file a shared build may carry, bytes.
const MAX_PART: usize = 64 * 1024;

fn id_of(text: &str) -> Option<String> {
    serde_json::from_str::<Value>(text)
        .ok()?
        .get("id")?
        .as_str()
        .map(str::to_string)
}

struct RebuiltBuild {
    car_id: String,
    vehicle: apex_spec::Vehicle,
    pi: Value,
    class: Value,
    parts: usize,
    custom: bool,
}

/// Rebuild a vehicle from `{car, build: {slot: id}, parts?: {id: file text}}` using stock cars,
/// built-in catalogue parts, built-in upgrades, and validated carried part files.
/// `custom` is `true` whenever `parts` is non-empty.
fn reconstruct_build(payload: &Value) -> Result<RebuiltBuild, String> {
    let car_id = payload["car"].as_str().ok_or("the build names no car")?;
    let base = STOCK_CARS
        .iter()
        .find(|t| apex_spec::parse_vehicle(t).is_ok_and(|v| v.id == car_id))
        .ok_or_else(|| format!("there is no car \"{car_id}\""))?;
    let build = payload["build"]
        .as_object()
        .ok_or("the build lists no parts")?;
    let carried = match payload.get("parts") {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => {
            for (id, v) in map {
                let Some(t) = v.as_str() else {
                    return Err(format!("the file for part \"{id}\" is not text"));
                };
                if t.len() > MAX_PART {
                    return Err(format!("the file for part \"{id}\" is too big"));
                }
            }
            Some(map)
        }
        Some(_) => return Err("parts must be an object".into()),
    };
    let mut texts = Vec::new();
    for slot in build.keys() {
        if !SLOT_ORDER.contains(&slot.as_str())
            && !slot.strip_prefix("up.").is_some_and(|g| !g.is_empty())
        {
            return Err(format!("there is no slot \"{slot}\""));
        }
    }
    for slot in SLOT_ORDER {
        let Some(id) = build.get(*slot).and_then(Value::as_str) else {
            continue;
        };
        let built_in = garage::CATALOGUE
            .iter()
            .find(|t| id_of(t).as_deref() == Some(id));
        let text = match (
            built_in,
            carried.and_then(|p| p.get(id)).and_then(Value::as_str),
        ) {
            (Some(t), _) => t.to_string(),
            (None, Some(t)) => {
                if id_of(t).as_deref() != Some(id) {
                    return Err(format!("the file for part \"{id}\" has another id"));
                }
                t.to_string()
            }
            (None, None) => {
                return Err(format!(
                    "part \"{id}\" is not built in and its file is missing"
                ))
            }
        };
        let r = garage::check_part(&text);
        if r["ok"] != true {
            return Err(format!(
                "part \"{id}\" does not pass: {}",
                r["errors"][0]["message"]
            ));
        }
        if r["slot"] != *slot {
            return Err(format!("part \"{id}\" does not fit the {slot} slot"));
        }
        texts.push(text);
    }
    // Per-car upgrades apply after part swaps, matching the garage's build order.
    let mut up_slots: Vec<(&str, &str)> = build
        .keys()
        .filter_map(|s| s.strip_prefix("up.").map(|g| (s.as_str(), g)))
        .collect();
    up_slots.sort_unstable();
    for (slot, group) in up_slots {
        let Some(id) = build.get(slot).and_then(Value::as_str) else {
            continue;
        };
        let text = garage::UPGRADES
            .iter()
            .copied()
            .find(|t| id_of(t).as_deref() == Some(id))
            .ok_or_else(|| format!("upgrade \"{id}\" is not built in"))?;
        let u: apex_spec::Upgrade =
            serde_json::from_str(text).map_err(|e| format!("upgrade \"{id}\": {e}"))?;
        if u.group != group {
            return Err(format!("upgrade \"{id}\" does not fit the {slot} slot"));
        }
        if !u.fits.is_empty() && !u.fits.iter().any(|c| c == car_id) {
            return Err(format!("upgrade \"{id}\" does not fit \"{car_id}\""));
        }
        texts.push(text.to_string());
    }
    let vehicle = garage::build_vehicle(base, &format!("[{}]", texts.join(",")))?;
    let class = if texts.is_empty() {
        match cached_stock_class(&vehicle) {
            Some(res) => res?,
            None => garage::class_of(&vehicle).map_err(|e| e.to_string())?,
        }
    } else {
        garage::class_of(&vehicle).map_err(|e| e.to_string())?
    };
    let custom = carried.is_some_and(|p| !p.is_empty());
    Ok(RebuiltBuild {
        car_id: car_id.to_string(),
        vehicle,
        pi: class["pi"].clone(),
        class: class["class"].clone(),
        parts: texts.len(),
        custom,
    })
}

/// Rebuild a vehicle from `{car, build: {slot: id}, parts?: {id: file text}}` and measure its class.
/// Answers `{car, vehicle, pi, class, parts, custom}` where `vehicle` is the rebuilt vehicle JSON string
/// and `custom` is true whenever `parts` is non-empty.
pub fn rebuild_vehicle(payload: &Value) -> Result<Value, String> {
    let b = reconstruct_build(payload)?;
    let vehicle = serde_json::to_string(&b.vehicle).map_err(|e| e.to_string())?;
    Ok(json!({
        "car": b.car_id,
        "vehicle": vehicle,
        "pi": b.pi,
        "class": b.class,
        "parts": b.parts,
        "custom": b.custom,
    }))
}

/// Check a shared build (`{name, car, build: {slot: id}, parts: {id: file text}}`) and measure its class.
/// Answers `{car, pi, class, parts}` or why it was refused.
pub fn check_build(payload: &Value) -> Result<Value, String> {
    let b = reconstruct_build(payload)?;
    // Builds with custom imported parts are kept off the efficiency board, so skip the NEDC run.
    if b.custom {
        return Ok(json!({
            "car": b.car_id, "pi": b.pi, "class": b.class, "parts": b.parts,
        }));
    }
    // Its efficiency on the NEDC cycle, driven here: the hub's efficiency boards rank by this.
    let eff = garage::efficiency(&b.vehicle)?;
    Ok(json!({
        "car": b.car_id, "pi": b.pi, "class": b.class, "parts": b.parts,
        "l_per_100km": eff["l_per_100km"], "mj_per_km": eff["mj_per_km"],
    }))
}

/// The class of a finished vehicle file (what a player brings to an online room).
pub fn vehicle_class(vehicle: &str) -> Result<Value, String> {
    let car = apex_spec::parse_vehicle(vehicle).map_err(|e| e.to_string())?;
    let report = apex_spec::validate_vehicle(&car);
    let errors: Vec<String> = report
        .errors()
        .map(|i| format!("{}: {}", i.path, i.message))
        .collect();
    if !errors.is_empty() {
        return Err(format!("this car has problems: {}", errors.join("; ")));
    }
    if let Some(res) = cached_stock_class(&car) {
        return res;
    }
    garage::class_of(&car).map_err(|e| e.to_string())
}
