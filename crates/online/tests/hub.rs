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
    // Custom-part builds skip the NEDC efficiency run since they are kept off the efficiency board.
    let ok = ok.unwrap();
    assert!(ok.get("l_per_100km").is_none(), "{ok}");
    assert!(ok.get("mj_per_km").is_none(), "{ok}");
    let broken = file.replace("\"v\": 7000", "\"v\": -7000");
    assert!(check_build(
        &json!({ "car": MX5, "build": { "engine": "my-v6" }, "parts": { "my-v6": broken } })
    )
    .is_err());
}

#[test]
fn showroom_upgrades_are_accepted_and_checked() {
    let stock = check_build(&json!({ "car": MX5, "build": {} })).unwrap();
    let upgraded = check_build(&json!({
        "car": MX5,
        "build": { "up.wing": "mx5-wing", "up.engine": "mx5-turbo" }
    }))
    .unwrap();
    assert!(
        upgraded["pi"].as_u64() > stock["pi"].as_u64(),
        "{upgraded} {stock}"
    );
    assert_eq!(upgraded["parts"], 2);
    assert!(upgraded["l_per_100km"].as_f64().is_some(), "{upgraded}");
    assert!(upgraded["mj_per_km"].as_f64().is_some(), "{upgraded}");

    // Mixing a legacy part swap with a showroom upgrade also works.
    let mixed = check_build(&json!({
        "car": MX5,
        "build": { "differential": "lsd-clutch", "up.wing": "mx5-wing" }
    }))
    .unwrap();
    assert_eq!(mixed["parts"], 2);

    // Mismatched group, wrong car, unknown upgrade, and bare "up." slot are all refused.
    let refuse = |v| check_build(&v).unwrap_err();
    assert!(
        refuse(json!({ "car": MX5, "build": { "up.wing": "mx5-turbo" } }))
            .contains("does not fit the up.wing slot")
    );
    assert!(
        refuse(json!({ "car": MX5, "build": { "up.wing": "gt4-wing" } })).contains("does not fit")
    );
    assert!(
        refuse(json!({ "car": MX5, "build": { "up.wing": "no-such-wing" } }))
            .contains("not built in")
    );
    assert!(refuse(json!({ "car": MX5, "build": { "up.": "mx5-wing" } })).contains("slot"));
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

#[test]
fn vehicle_class_rejects_unvalidated_extreme_and_malformed_rpms() {
    let mutate_engine = |f: fn(&mut serde_json::Value)| -> String {
        let mut v: serde_json::Value = serde_json::from_str(apex_web_sim::MX5).unwrap();
        for c in v["components"].as_array_mut().unwrap() {
            if c.get("type").and_then(|t| t.as_str()) == Some("engine") {
                f(c);
            }
        }
        serde_json::to_string(&v).unwrap()
    };

    // Extreme redline_rpm previously caused an unbounded RPM sampling loop.
    let extreme = mutate_engine(|c| {
        c["redline_rpm"]["v"] = json!(1.0e18);
    });
    let err = vehicle_class(&extreme).unwrap_err();
    assert!(err.contains("redline_rpm"), "{err}");

    // Negative redline and idle RPMs are rejected.
    let neg_redline = mutate_engine(|c| {
        c["redline_rpm"]["v"] = json!(-7000.0);
    });
    assert!(vehicle_class(&neg_redline).is_err());

    let neg_idle = mutate_engine(|c| {
        c["idle_rpm"]["v"] = json!(-800.0);
    });
    assert!(vehicle_class(&neg_idle).is_err());

    // Inverted idle >= redline is rejected.
    let inverted = mutate_engine(|c| {
        c["idle_rpm"]["v"] = json!(8000.0);
        c["redline_rpm"]["v"] = json!(7500.0);
    });
    assert!(vehicle_class(&inverted).is_err());
}
