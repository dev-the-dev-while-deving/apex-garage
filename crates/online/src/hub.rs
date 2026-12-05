//! Checks for what players share: a build uploaded to the share hub is rebuilt here from its stock car, the
//! built-in parts it names and the part files it carries, through the same validator and physics as the game,
//! and its class and drive-cycle efficiency are measured here. Nothing the browser says about the build (its class, its figures) is trusted.

use apex_web_sim::{garage, STOCK_CARS};
use serde_json::{json, Value};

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

/// Check a shared build (`{name, car, build: {slot: id}, parts: {id: file text}}`) and measure its class.
/// Answers `{car, pi, class, parts}` or why it was refused.
pub fn check_build(payload: &Value) -> Result<Value, String> {
    let car_id = payload["car"].as_str().ok_or("the build names no car")?;
    let base = STOCK_CARS
        .iter()
        .find(|t| apex_spec::parse_vehicle(t).is_ok_and(|v| v.id == car_id))
        .ok_or_else(|| format!("there is no car \"{car_id}\""))?;
    let build = payload["build"]
        .as_object()
        .ok_or("the build lists no parts")?;
    let carried = payload["parts"].as_object();
    let mut texts = Vec::new();
    for slot in build.keys() {
        if !SLOT_ORDER.contains(&slot.as_str()) {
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
            (None, Some(t)) if t.len() <= MAX_PART => {
                if id_of(t).as_deref() != Some(id) {
                    return Err(format!("the file for part \"{id}\" has another id"));
                }
                t.to_string()
            }
            (None, Some(_)) => return Err(format!("the file for part \"{id}\" is too big")),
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
    let car = garage::build_vehicle(base, &format!("[{}]", texts.join(",")))?;
    let class = garage::class_of(&car).map_err(|e| e.to_string())?;
    // Its efficiency on the NEDC cycle, driven here: the hub's efficiency boards rank by this.
    let eff = garage::efficiency(&car)?;
    Ok(json!({
        "car": car_id, "pi": class["pi"], "class": class["class"], "parts": texts.len(),
        "l_per_100km": eff["l_per_100km"], "mj_per_km": eff["mj_per_km"],
    }))
}

/// The class of a finished vehicle file (what a player brings to an online room).
pub fn vehicle_class(vehicle: &str) -> Result<Value, String> {
    let car = apex_spec::parse_vehicle(vehicle).map_err(|e| e.to_string())?;
    garage::class_of(&car).map_err(|e| e.to_string())
}
