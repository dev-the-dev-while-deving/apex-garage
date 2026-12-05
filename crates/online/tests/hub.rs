use apex_online::hub::{check_build, vehicle_class};
use serde_json::json;

const MX5: &str = "mazda-mx5-nd2-sport-6mt";

#[test]
fn a_build_of_built_in_parts_is_measured_here() {
    let stock = check_build(&json!({ "car": MX5, "build": {} })).unwrap();
    assert_eq!(stock["class"], "C");
    let v8 =
        check_build(&json!({ "car": MX5, "build": { "engine": "engine-v8-5000-crossplane" } }))
            .unwrap();
    assert!(v8["pi"].as_u64() > stock["pi"].as_u64(), "{v8} {stock}");
    assert_eq!(v8["parts"], 1);
    // Its drive-cycle efficiency is measured here too: the big V8 burns more on the same cycle.
    let l = |v: &serde_json::Value| v["l_per_100km"].as_f64().unwrap();
    assert!(l(&stock) > 4.0 && l(&stock) < 9.0, "{stock}");
    assert!(l(&v8) > l(&stock), "{v8} {stock}");
    assert!(v8["mj_per_km"].as_f64().unwrap() > stock["mj_per_km"].as_f64().unwrap());
}

#[test]
fn a_carried_part_file_is_validated() {
    let file =
        include_str!("../../../parts/engine-v6-3500.json").replace("engine-v6-3500", "my-v6");
    let ok = check_build(
        &json!({ "car": MX5, "build": { "engine": "my-v6" }, "parts": { "my-v6": file } }),
    );
    assert!(ok.is_ok(), "{ok:?}");
    let broken = file.replace("\"v\": 7000", "\"v\": -7000");
    assert!(check_build(
        &json!({ "car": MX5, "build": { "engine": "my-v6" }, "parts": { "my-v6": broken } })
    )
    .is_err());
}

#[test]
fn bad_builds_are_refused_with_a_reason() {
    let refuse = |v| check_build(&v).unwrap_err();
    assert!(refuse(json!({ "build": {} })).contains("no car"));
    assert!(refuse(json!({ "car": "batmobile", "build": {} })).contains("no car"));
    assert!(refuse(json!({ "car": MX5, "build": { "engine": "nope" } })).contains("missing"));
    assert!(refuse(json!({ "car": MX5, "build": { "wings": "aero-kit" } })).contains("slot"));
    // A built-in part in the wrong slot.
    assert!(
        refuse(json!({ "car": MX5, "build": { "exhaust": "aero-kit" } })).contains("does not fit")
    );
    // A carried file whose id doesn't match.
    let file = include_str!("../../../parts/aero-kit.json");
    assert!(
        refuse(json!({ "car": MX5, "build": { "aero": "mine" }, "parts": { "mine": file } }))
            .contains("another id")
    );
}

#[test]
fn the_class_of_a_vehicle_file() {
    let c = vehicle_class(apex_web_sim::MX5).unwrap();
    assert_eq!(c["class"], "C");
    assert!(vehicle_class("{").is_err());
}
