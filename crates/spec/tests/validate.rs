use apex_spec::*;

const MX5: &str = include_str!("../../../vehicles/mx5-nd2.json");
const TYRES: &str = include_str!("../../../parts/example-sticky-tyres.json");

fn mx5() -> Vehicle {
    parse_vehicle(MX5).expect("standard car parses")
}

fn has_error(r: &Report, path: &str) -> bool {
    r.errors().any(|i| i.path == path)
}

/// Mutate one numeric field of a component in a slot, via JSON so tests stay readable.
fn with_field(slot: &str, field: &str, value: serde_json::Value) -> Vehicle {
    let mut json: serde_json::Value = serde_json::from_str(MX5).unwrap();
    let v = mx5();
    let idx = v.components.iter().position(|c| c.slot() == slot).unwrap();
    json["components"][idx][field] = value;
    serde_json::from_value(json).unwrap()
}

#[test]
fn standard_car_is_clean() {
    let r = validate_vehicle(&mx5());
    assert!(r.issues.is_empty(), "unexpected issues: {:#?}", r.issues);
    assert!(
        r.published >= 20,
        "expected most measurable values to be sourced"
    );
}

#[test]
fn standard_car_round_trips() {
    let v = mx5();
    let again = parse_vehicle(&serde_json::to_string(&v).unwrap()).unwrap();
    assert_eq!(v, again);
}

#[test]
fn every_car_slot_is_filled_once() {
    let v = mx5();
    for slot in CAR_SLOTS {
        assert_eq!(
            v.components.iter().filter(|c| c.slot() == slot).count(),
            1,
            "{slot}"
        );
    }
}

#[test]
fn missing_slot_is_an_error() {
    let mut v = mx5();
    v.components.retain(|c| c.slot() != "aero");
    assert!(has_error(&validate_vehicle(&v), "components[aero]"));
}

#[test]
fn duplicate_slot_is_an_error() {
    let mut v = mx5();
    let engine = v.component("engine").unwrap().clone();
    v.components.push(engine);
    assert!(has_error(&validate_vehicle(&v), "components[engine]"));
}

#[test]
fn impossible_mass_is_an_error() {
    let v = with_field(
        "body",
        "mass_kg",
        serde_json::json!({"v": -5, "est": "typo"}),
    );
    assert!(has_error(&validate_vehicle(&v), "components[body].mass_kg"));
}

#[test]
fn unusual_mass_is_only_a_warning() {
    let v = with_field(
        "body",
        "mass_kg",
        serde_json::json!({"v": 400, "est": "carbon-fibre special"}),
    );
    let r = validate_vehicle(&v);
    assert!(r.is_ok());
    assert!(r.warnings().any(|i| i.path == "components[body].mass_kg"));
}

#[test]
fn unknown_source_is_an_error() {
    let v = with_field(
        "body",
        "mass_kg",
        serde_json::json!({"v": 1062, "src": "nowhere"}),
    );
    assert!(has_error(&validate_vehicle(&v), "components[body].mass_kg"));
}

#[test]
fn estimate_without_reason_is_an_error() {
    let v = with_field(
        "body",
        "cg_height_m",
        serde_json::json!({"v": 0.46, "est": " "}),
    );
    assert!(has_error(
        &validate_vehicle(&v),
        "components[body].cg_height_m"
    ));
}

#[test]
fn gear_ratios_must_decrease() {
    let v = with_field(
        "transmission",
        "gear_ratios",
        serde_json::json!({"v": [3.0, 3.5], "est": "x"}),
    );
    assert!(has_error(
        &validate_vehicle(&v),
        "components[transmission].gear_ratios"
    ));
}

#[test]
fn torque_curve_rpm_must_increase() {
    let v = with_field(
        "engine",
        "torque_curve",
        serde_json::json!({"points": [[3000, 200], [2000, 180]], "est": "x"}),
    );
    assert!(has_error(
        &validate_vehicle(&v),
        "components[engine].torque_curve"
    ));
}

#[test]
fn wrong_format_tag_is_an_error() {
    let mut v = mx5();
    v.format = "apex-vehicle/9".into();
    assert!(has_error(&validate_vehicle(&v), "format"));
}

#[test]
fn malformed_json_is_rejected_before_validation() {
    assert!(parse_vehicle("{\"format\": 1}").is_err());
}

#[test]
fn example_part_is_valid_and_fits() {
    let part = parse_part(TYRES).unwrap();
    assert!(validate_part(&part).is_ok());
    let mut v = mx5();
    v.fit(&part);
    let r = validate_vehicle(&v);
    assert!(r.is_ok(), "{:#?}", r.issues);
    match v.component("tyre.rear").unwrap() {
        Component::Tyre { width_mm, .. } => assert_eq!(width_mm.v, 225.0),
        _ => unreachable!(),
    }
    assert_eq!(
        v.components.len(),
        CAR_SLOTS.len() + 1,
        "the slots plus the stock exhaust"
    );
}

#[test]
fn torque_curve_hits_published_peaks() {
    let Component::Engine { torque_curve, .. } = mx5().component("engine").unwrap().clone() else {
        unreachable!()
    };
    assert!((torque_curve.sample(4000.0) - 205.0).abs() < 1e-9);
    let kw = 7000.0 * torque_curve.sample(7000.0) * std::f64::consts::TAU / 60.0 / 1000.0;
    assert!((kw - 135.3).abs() < 0.5, "power at 7000 rpm was {kw:.1} kW");
    assert!((torque_curve.sample(3500.0) - 200.0).abs() < 1e-9);
    assert_eq!(torque_curve.sample(100.0), 135.0);
}

#[test]
fn springs_too_soft_for_the_car_are_an_error() {
    let v = with_field(
        "suspension.front",
        "spring_rate_n_per_m",
        serde_json::json!({"v": 5000, "est": "too soft"}),
    );
    assert!(has_error(
        &validate_vehicle(&v),
        "components[suspension.front].spring_rate_n_per_m"
    ));
}

#[test]
fn fitting_a_heavier_part_changes_mass_and_balance() {
    let mut v = mx5();
    let (m0, f0) = match v.component("body").unwrap() {
        Component::Body {
            mass_kg,
            front_weight_share,
            ..
        } => (mass_kg.v, front_weight_share.v),
        _ => unreachable!(),
    };
    let Component::Exhaust {
        header,
        torque_scale,
        sound,
        ..
    } = v.component("exhaust").unwrap().clone()
    else {
        unreachable!()
    };
    let part = Part {
        relative_to: None,
        format: apex_spec::PART_FORMAT.into(),
        id: "heavy-exhaust".into(),
        name: "Heavy exhaust".into(),
        description: String::new(),
        component: Component::Exhaust {
            header,
            mass_kg: Q {
                v: 28.0,
                prov: Provenance::Estimated("test".into()),
            },
            torque_scale,
            sound,
        },
        sources: vec![],
    };
    v.fit(&part);
    let (m1, f1, prov) = match v.component("body").unwrap() {
        Component::Body {
            mass_kg,
            front_weight_share,
            ..
        } => (mass_kg.v, front_weight_share.v, mass_kg.prov.clone()),
        _ => unreachable!(),
    };
    assert!(
        (m1 - m0 - 10.0).abs() < 1e-9,
        "10 kg heavier exhaust: {m0} -> {m1}"
    );
    assert!(f1 < f0, "weight moves rearward");
    assert!(matches!(prov, Provenance::Estimated(ref s) if s.contains("exhaust")));
    assert!(validate_vehicle(&v).is_ok());
}

#[test]
fn engine_layout_is_checked() {
    let mut v = mx5();
    for c in &mut v.components {
        if let Component::Engine { firing_order, .. } = c {
            firing_order.as_mut().unwrap().v = vec![1, 3, 3, 2];
        }
    }
    let r = validate_vehicle(&v);
    assert!(r.errors().any(|i| i.path.contains("firing_order")));
}

#[test]
fn the_part_kit_schema_is_up_to_date() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../kit/part.schema.json");
    let have: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        have,
        apex_spec::part_schema(),
        "regenerate with: cargo run -p apex-spec --example part_schema > kit/part.schema.json"
    );
}

#[test]
fn torque_curve_point_count_is_bounded_for_vehicles_and_parts() {
    let make_points = |n: usize| -> Vec<[f64; 2]> {
        (0..n)
            .map(|i| {
                let rpm = 800.0 + (i as f64) * (6700.0 / (n.saturating_sub(1).max(1) as f64));
                [rpm, 200.0]
            })
            .collect()
    };

    // At the exact limit (256 points), both vehicle and part validate cleanly.
    let ok_v = with_field(
        "engine",
        "torque_curve",
        serde_json::json!({"points": make_points(MAX_TORQUE_CURVE_POINTS), "est": "dense curve"}),
    );
    let r = validate_vehicle(&ok_v);
    assert!(r.is_ok(), "{:#?}", r.issues);

    let engine_comp = ok_v.component("engine").unwrap().clone();
    let ok_part = Part {
        relative_to: None,
        format: apex_spec::PART_FORMAT.into(),
        id: "dense-engine".into(),
        name: "Dense engine".into(),
        description: String::new(),
        component: engine_comp,
        sources: ok_v.sources.clone(),
    };
    let r = validate_part(&ok_part);
    assert!(r.is_ok(), "{:#?}", r.issues);

    // Above the limit (257 points), both vehicle and part fail validation on torque_curve.
    let bad_v = with_field(
        "engine",
        "torque_curve",
        serde_json::json!({"points": make_points(MAX_TORQUE_CURVE_POINTS + 1), "est": "too dense"}),
    );
    assert!(has_error(
        &validate_vehicle(&bad_v),
        "components[engine].torque_curve"
    ));

    let bad_part = Part {
        component: bad_v.component("engine").unwrap().clone(),
        ..ok_part
    };
    assert!(has_error(
        &validate_part(&bad_part),
        "component[engine].torque_curve"
    ));
}

#[test]
fn gear_count_warns_above_12_and_errors_above_max_gears() {
    let make_gears = |n: usize| -> Vec<f64> {
        (0..n)
            .map(|i| 5.0 - (i as f64) * (4.0 / (n as f64)))
            .collect()
    };

    // 13..=MAX_GEARS emits a warning but still passes validation.
    let warn_v = with_field(
        "transmission",
        "gear_ratios",
        serde_json::json!({"v": make_gears(MAX_GEARS), "est": "many gears"}),
    );
    let r = validate_vehicle(&warn_v);
    assert!(r.is_ok(), "{:#?}", r.issues);
    assert!(r
        .warnings()
        .any(|i| i.path == "components[transmission].gear_ratios"));

    // Above MAX_GEARS emits an error.
    let bad_v = with_field(
        "transmission",
        "gear_ratios",
        serde_json::json!({"v": make_gears(MAX_GEARS + 1), "est": "too many gears"}),
    );
    assert!(has_error(
        &validate_vehicle(&bad_v),
        "components[transmission].gear_ratios"
    ));
}
