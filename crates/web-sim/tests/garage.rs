use apex_web_sim::{garage, sound::SoundProfile, MX5};
use serde_json::Value;

fn part(id: &str) -> &'static str {
    garage::CATALOGUE
        .iter()
        .find(|p| p.contains(&format!("\"id\": \"{id}\"")))
        .unwrap_or_else(|| panic!("no part {id}"))
}

#[test]
fn every_built_in_part_passes_the_validator_and_fits_the_standard_car() {
    for text in garage::CATALOGUE {
        let r = garage::check_part(text);
        assert_eq!(r["ok"], true, "{}: {}", r["id"], r["errors"]);
        let car = garage::build_vehicle(MX5, &format!("[{text}]"))
            .unwrap_or_else(|e| panic!("{}: {e}", r["id"]));
        let perf = garage::performance(&car).unwrap();
        assert!(
            perf["top_speed_kmh"].as_f64().unwrap() > 150.0,
            "{}: {perf}",
            r["id"]
        );
    }
}

#[test]
fn a_broken_part_is_rejected_with_reasons() {
    let r = garage::check_part("{ not json");
    assert_eq!(r["ok"], false);
    let bad = part("engine-v8-5000-crossplane").replace("\"v\": 7000", "\"v\": -7000");
    let r = garage::check_part(&bad);
    assert_eq!(r["ok"], false);
    assert!(!r["errors"].as_array().unwrap().is_empty());
    assert!(garage::build_vehicle(MX5, &format!("[{bad}]")).is_err());
}

#[test]
fn a_bigger_engine_makes_the_car_heavier_nose_heavy_and_faster() {
    let stock = garage::performance(&apex_spec::parse_vehicle(MX5).unwrap()).unwrap();
    let v8 =
        garage::build_vehicle(MX5, &format!("[{}]", part("engine-v8-5000-crossplane"))).unwrap();
    let v8 = garage::performance(&v8).unwrap();
    let f = |v: &Value, k: &str| v[k].as_f64().unwrap();
    assert!((f(&v8, "mass_kg") - f(&stock, "mass_kg") - 88.0).abs() < 1.0);
    assert!(f(&v8, "front_weight_pct") > f(&stock, "front_weight_pct") + 2.0);
    assert!(f(&v8, "peak_power_kw") > 2.0 * f(&stock, "peak_power_kw"));
    assert!(f(&v8, "quarter_mile_s") < f(&stock, "quarter_mile_s") - 1.0);
}

#[test]
fn each_engine_type_has_its_own_beat() {
    // Pulses per crank revolution and how evenly they are spaced on one bank: what tells the engines apart by ear.
    let mut seen = Vec::new();
    for id in [
        "engine-i3-1500",
        "engine-i6-3000",
        "engine-flat4-2000",
        "engine-v6-3500",
        "engine-v8-5000-crossplane",
        "engine-v8-4500-flatplane",
        "engine-v10-5200",
        "engine-v12-6500",
        "engine-rotary-twin-1300",
    ] {
        let car = garage::build_vehicle(
            MX5,
            &format!("[{},{}]", part(id), part("exhaust-true-dual")),
        )
        .unwrap();
        let p = SoundProfile::from_spec(&car).unwrap();
        let per_rev = p.pulses.len() as f64 * 360.0 / p.cycle_deg;
        let mut left: Vec<f64> = p
            .pulses
            .iter()
            .filter(|x| x.bank == -1)
            .map(|x| x.angle)
            .collect();
        left.sort_by(f64::total_cmp);
        let gaps: Vec<i64> = left
            .windows(2)
            .map(|w| (w[1] - w[0]).round() as i64)
            .collect();
        seen.push((id, per_rev, gaps));
    }
    let v8x = &seen[4];
    let v8f = &seen[5];
    assert_eq!(v8x.1, 4.0);
    assert_eq!(v8f.1, 4.0);
    // Cross-plane: each bank fires unevenly. Flat-plane: each bank fires every 180°, like a four.
    assert!(v8x.2.iter().any(|&g| g != v8x.2[0]), "{v8x:?}");
    assert!(v8f.2.iter().all(|&g| g == 180), "{v8f:?}");
    assert_eq!(seen[7].1, 6.0, "V12 fires six times a revolution");
    assert_eq!(
        seen[8].1, 2.0,
        "twin-rotor fires twice per output-shaft turn"
    );
}

#[test]
fn every_part_file_in_the_folder_is_in_the_catalogue() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../parts");
    let n = std::fs::read_dir(dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "json")
        })
        .count();
    assert_eq!(n, garage::CATALOGUE.len());
}

#[test]
fn the_part_kit_range_table_is_up_to_date() {
    let mut reports: Vec<_> = apex_web_sim::STOCK_CARS
        .iter()
        .map(|t| apex_spec::validate_vehicle(&apex_spec::parse_vehicle(t).unwrap()))
        .collect();
    for text in garage::CATALOGUE {
        reports.push(apex_spec::validate_part(
            &apex_spec::parse_part(text).unwrap(),
        ));
    }
    let want = apex_spec::ranges_markdown(&reports);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../kit/RANGES.md");
    let have = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        have.ends_with(&want),
        "kit/RANGES.md is out of date: regenerate it with the command at its top"
    );
}

/// A component's numbers and choices without their provenance notes.
fn strip(v: Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.into_iter()
                .filter(|(k, _)| k != "est" && k != "src" && k != "measured")
                .map(|(k, v)| (k, strip(v)))
                .collect(),
        ),
        other => other,
    }
}

/// Every built-in part on every stock car: the build passes the validator, the part changes the parameters the
/// physics drives with (not just the file), and a driving session uses exactly those parameters.
#[test]
fn every_part_reaches_the_physics_on_every_stock_car() {
    use apex_sim::VehicleParams;
    let track = apex_spec::parse_track(apex_web_sim::TEST_LOOP).unwrap();
    for base in apex_web_sim::STOCK_CARS {
        let stock = VehicleParams::from_spec(&apex_spec::parse_vehicle(base).unwrap()).unwrap();
        for text in garage::CATALOGUE {
            let id = serde_json::from_str::<Value>(text).unwrap()["id"].clone();
            let car = garage::build_vehicle(base, &format!("[{text}]"))
                .unwrap_or_else(|e| panic!("{id} on {}: {e}", stock.name));
            let fitted = VehicleParams::from_spec(&car).unwrap();
            // A part may leave the physics alone only where it matches what the car already has.
            let same_slot = serde_json::from_str::<apex_spec::Part>(text)
                .unwrap()
                .component
                .slot();
            let values = |c: Option<&apex_spec::Component>| strip(serde_json::to_value(c).unwrap());
            let unchanged = values(
                apex_spec::parse_vehicle(base)
                    .unwrap()
                    .component(&same_slot),
            ) == values(car.component(&same_slot));
            assert!(
                fitted != stock || unchanged,
                "{id} on {}: the part changed nothing the physics reads",
                stock.name
            );
            let session = apex_web_sim::Session::new(car, &track, apex_sim::Mode::Fun).unwrap();
            let driving = &session.world().vehicles()[0].params;
            assert_eq!(
                driving, &fitted,
                "{id} on {}: the session drives different numbers",
                stock.name
            );
        }
    }
}

/// An upgrade written for the standard car keeps its exact values there, and makes the same kind of change on
/// another car instead of turning it into the standard car.
#[test]
fn upgrades_adapt_to_the_car_they_are_fitted_to() {
    let mx5 = garage::build_vehicle(MX5, &format!("[{}]", part("body-lightweight"))).unwrap();
    let want: apex_spec::Part = serde_json::from_str(part("body-lightweight")).unwrap();
    assert_eq!(mx5.component("body"), Some(&want.component));

    let lfa = apex_web_sim::STOCK_CARS[5];
    let stock = apex_spec::parse_vehicle(lfa).unwrap();
    let light = garage::build_vehicle(lfa, &format!("[{}]", part("body-lightweight"))).unwrap();
    let mass = |v: &apex_spec::Vehicle| match v.component("body") {
        Some(apex_spec::Component::Body {
            mass_kg,
            wheelbase_m,
            ..
        }) => (mass_kg.v, wheelbase_m.v),
        _ => unreachable!(),
    };
    let (m0, wb0) = mass(&stock);
    let (m1, wb1) = mass(&light);
    assert!((m0 - m1 - 40.0).abs() < 1e-6, "40 kg lighter: {m0} -> {m1}");
    assert_eq!(wb0, wb1, "keeps its own wheelbase");

    // A limited-slip diff on the front-drive hot hatch keeps it front-drive and keeps its final drive.
    let gti = apex_web_sim::STOCK_CARS[1];
    let car = garage::build_vehicle(gti, &format!("[{}]", part("lsd-clutch"))).unwrap();
    match car.component("differential") {
        Some(apex_spec::Component::Differential {
            driven_axle,
            final_drive,
            ..
        }) => {
            assert_eq!(*driven_axle, apex_spec::Axle::Front);
            assert!((final_drive.v - 4.17).abs() < 1e-9);
        }
        _ => unreachable!(),
    }
}

/// The garage lists what a part changes, adapted to the car it goes on.
#[test]
fn part_changes_lists_before_and_after_on_this_car() {
    let gt = apex_web_sim::STOCK_CARS[4];
    let rows = garage::part_changes(gt, part("brakes-big-front")).unwrap();
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["field"] == "max_torque_nm")
        .expect("brake torque changes");
    let (b, a) = (
        row["before"].as_f64().unwrap(),
        row["after"].as_f64().unwrap(),
    );
    assert!(
        (b - 4200.0).abs() < 1e-9 && (a / b - 4250.0 / 3000.0).abs() < 1e-9,
        "{row}"
    );
}

#[test]
fn the_dyno_sheet_matches_the_performance_figures() {
    let car = apex_spec::parse_vehicle(MX5).unwrap();
    let d = garage::dyno(&car).unwrap();
    let perf = garage::performance(&car).unwrap();
    let rpm = d["rpm"].as_array().unwrap();
    let power = d["power_kw"].as_array().unwrap();
    let wheel = d["wheel_kw"].as_array().unwrap();
    assert_eq!(rpm.len(), power.len());
    assert!(rpm.len() > 40, "idle to redline every 100 rpm");
    assert!(rpm[0].as_f64().unwrap() >= d["idle_rpm"].as_f64().unwrap());
    assert!(rpm.last().unwrap().as_f64().unwrap() <= d["redline_rpm"].as_f64().unwrap());
    // The sheet's peak is the garage's peak (to within the sheet's 100 rpm steps).
    let sheet_peak = power
        .iter()
        .map(|v| v.as_f64().unwrap())
        .fold(0.0, f64::max);
    let peak = perf["peak_power_kw"].as_f64().unwrap();
    assert!(
        (sheet_peak - peak).abs() / peak < 0.02,
        "{sheet_peak} vs {peak}"
    );
    // The MX-5 2.0 makes 135 kW (published); the wheels see less through the gearbox.
    assert!((125.0..145.0).contains(&peak), "{peak} kW");
    assert!(wheel
        .iter()
        .zip(power)
        .all(|(w, p)| w.as_f64().unwrap() <= p.as_f64().unwrap()));
}

#[test]
fn classes_follow_the_index_boundaries() {
    assert_eq!(garage::class_name(100), "D");
    assert_eq!(garage::class_name(399), "D");
    assert_eq!(garage::class_name(400), "C");
    assert_eq!(garage::class_name(599), "B");
    assert_eq!(garage::class_name(600), "A");
    assert_eq!(garage::class_name(899), "S2");
    assert_eq!(garage::class_name(999), "X");
    assert_eq!(garage::performance_index(1e9, 4000.0), 100);
    assert_eq!(garage::performance_index(1.0, 4000.0), 999);
}

#[test]
fn stock_cars_land_in_sensible_classes() {
    let class = |text: &str| garage::class_of(&apex_spec::parse_vehicle(text).unwrap()).unwrap();
    let pi = |text: &str| class(text)["pi"].as_u64().unwrap();
    let find = |id: &str| {
        *apex_web_sim::STOCK_CARS
            .iter()
            .find(|t| t.contains(&format!("\"id\": \"{id}\"")))
            .unwrap_or_else(|| panic!("no car {id}"))
    };
    let mx5 = class(MX5);
    assert_eq!(mx5["class"], "C", "{mx5}");
    // The lap is a flying lap of a 4.6 km circuit: a road car takes about two minutes.
    let lap = mx5["lap_s"].as_f64().unwrap();
    assert!((110.0..150.0).contains(&lap), "{lap}");
    assert_eq!(class(find("f1-2025"))["class"], "X");
    assert!(pi(find("flat6-cayman-gt4")) > pi(MX5) + 100);
    assert!(pi(find("v10-supercar-lfa")) > pi(MX5));
    // The index is part of the garage's figures.
    let perf = garage::performance(&apex_spec::parse_vehicle(MX5).unwrap()).unwrap();
    assert_eq!(perf["pi"], mx5["pi"]);
}

#[test]
fn upgrades_raise_the_index() {
    let stock = garage::class_of(&apex_spec::parse_vehicle(MX5).unwrap()).unwrap()["pi"]
        .as_u64()
        .unwrap();
    for id in ["body-lightweight", "engine-v8-5000-crossplane"] {
        let car = garage::build_vehicle(MX5, &format!("[{}]", part(id))).unwrap();
        let pi = garage::class_of(&car).unwrap()["pi"].as_u64().unwrap();
        assert!(pi >= stock + 5, "{id}: {pi} against {stock}");
    }
}

fn stock(id: &str) -> &'static str {
    apex_web_sim::STOCK_CARS
        .iter()
        .find(|t| t.contains(&format!("\"id\": \"{id}\"")))
        .unwrap_or_else(|| panic!("no car {id}"))
}

/// Every upgrade passes the validator, fits the car it names, leaves a car that validates and still drives,
/// and records what it looks like (except the F1 car's setup sheet).
#[test]
fn every_upgrade_fits_its_car_and_shows_on_it() {
    for text in garage::UPGRADES {
        let u = apex_spec::parse_upgrade(text).unwrap_or_else(|e| panic!("{e}: {text}"));
        let r = apex_spec::validate_upgrade(&u);
        assert!(r.errors().next().is_none(), "{}: {:?}", u.id, r.issues);
        for car_id in &u.fits {
            let car = garage::build_vehicle(stock(car_id), &format!("[{text}]"))
                .unwrap_or_else(|e| panic!("{}: {e}", u.id));
            assert!(car.looks.iter().any(|l| l.group == u.group), "{}", u.id);
            let perf = garage::performance(&car).unwrap();
            assert!(
                perf["top_speed_kmh"].as_f64().unwrap() > 150.0,
                "{}: {perf}",
                u.id
            );
        }
        // The F1 car's dawn-garage setup sheet changes settings (wing angle, gearing, bias...), not parts you see.
        let setup = u.fits.iter().any(|f| f == "f1-2025");
        assert!(
            setup
                || !u.look.pieces.is_empty()
                || u.look.rim.is_some()
                || u.look.tyre.is_some()
                || u.look.ride_mm != 0.0,
            "{} must show on the car",
            u.id
        );
    }
}

/// Each road car gets its own list, and a full kit of one upgrade per group builds.
#[test]
fn each_car_has_its_own_upgrades_and_a_full_kit_builds() {
    for t in apex_web_sim::STOCK_CARS {
        let car = apex_spec::parse_vehicle(t).unwrap();
        let ups = garage::upgrades_for(&car.id);
        if car.id == "f1-2025" {
            continue;
        }
        assert!(ups.len() >= 7, "{}: {}", car.id, ups.len());
        let mut seen = std::collections::HashSet::new();
        let kit: Vec<String> = ups
            .iter()
            .filter(|u| seen.insert(u["group"].as_str().unwrap().to_string()))
            .map(|u| u.to_string())
            .collect();
        let built = garage::build_vehicle(t, &format!("[{}]", kit.join(","))).unwrap();
        assert_eq!(built.looks.len(), kit.len());
        // Two from one group are refused.
        let wheels: Vec<String> = ups
            .iter()
            .filter(|u| u["group"] == "suspension")
            .map(|u| u.to_string())
            .collect();
        assert!(garage::build_vehicle(t, &format!("[{}]", wheels.join(","))).is_err());
    }
}

/// The physics follows the parts: a wing costs top speed, coilovers drop the centre of gravity and cut roll,
/// a carbon bonnet takes weight off the nose.
#[test]
fn upgrades_change_the_physics_the_way_the_real_parts_do() {
    let gt4 = stock("flat6-cayman-gt4");
    let ups = garage::upgrades_for("flat6-cayman-gt4");
    let get = |id: &str| ups.iter().find(|u| u["id"] == id).unwrap().to_string();
    let base = apex_spec::parse_vehicle(gt4).unwrap();
    let p0 = garage::performance(&base).unwrap();
    let f = |v: &Value, k: &str| v[k].as_f64().unwrap();
    let winged = garage::build_vehicle(gt4, &format!("[{}]", get("gt4-wing"))).unwrap();
    let p1 = garage::performance(&winged).unwrap();
    assert!(f(&p1, "top_speed_kmh") < f(&p0, "top_speed_kmh"), "{p1}");
    let lowered = garage::build_vehicle(gt4, &format!("[{}]", get("gt4-coilovers"))).unwrap();
    let cg = |v: &apex_spec::Vehicle| match v.component("body") {
        Some(apex_spec::Component::Body { cg_height_m, .. }) => cg_height_m.v,
        _ => unreachable!(),
    };
    assert!(cg(&lowered) < cg(&base) - 0.02);
    let p2 = garage::performance(&lowered).unwrap();
    assert!(
        f(&p2, "roll_deg_per_g") < f(&p0, "roll_deg_per_g") * 0.9,
        "{p2} {p0}"
    );
    // Stickier tyres are the biggest single gain: seconds a lap.
    let slicks = garage::build_vehicle(gt4, &format!("[{}]", get("gt4-tyres-slick"))).unwrap();
    let p4 = garage::performance(&slicks).unwrap();
    assert!(f(&p4, "lap_s") < f(&p0, "lap_s") - 2.0, "{p4}");
    let light = garage::build_vehicle(gt4, &format!("[{}]", get("gt4-bonnet"))).unwrap();
    let p3 = garage::performance(&light).unwrap();
    assert!(f(&p3, "mass_kg") < f(&p0, "mass_kg"));
    assert!(f(&p3, "front_weight_pct") < f(&p0, "front_weight_pct"));
}

#[test]
fn a_turbo_kit_adds_power_on_boost_with_lag() {
    let f = |v: &Value, k: &str| v[k].as_f64().unwrap();
    for (car, short) in [
        ("mazda-mx5-nd2-sport-6mt", "mx5"),
        ("hot-hatch-gti-mk8", "gti"),
        ("rotary-rx8", "rx8"),
        ("flat6-cayman-gt4", "gt4"),
        ("v8-gt-amg-gt", "amg"),
        ("v10-supercar-lfa", "lfa"),
    ] {
        let json = stock(car);
        let ups = garage::upgrades_for(car);
        let get = |id: &str| ups.iter().find(|u| u["id"] == id).unwrap().to_string();
        let p0 = garage::performance(&apex_spec::parse_vehicle(json).unwrap()).unwrap();
        let tune =
            garage::build_vehicle(json, &format!("[{}]", get(&format!("{short}-tune")))).unwrap();
        let turbo =
            garage::build_vehicle(json, &format!("[{}]", get(&format!("{short}-turbo")))).unwrap();
        assert!(apex_spec::validate_vehicle(&turbo).is_ok(), "{car}");
        let pt = garage::performance(&tune).unwrap();
        let pk = garage::performance(&turbo).unwrap();
        // A turbo kit is the big power step: well past the realistic tune.
        assert!(
            f(&pk, "peak_power_kw") > f(&p0, "peak_power_kw") * 1.25,
            "{car} {pk}"
        );
        assert!(f(&pk, "peak_power_kw") > f(&pt, "peak_power_kw"), "{car}");
        assert!(f(&pk, "lap_s") < f(&pt, "lap_s"), "{car} {pk} {pt}");
        // Boost builds behind the throttle: a tenth of a second after flooring it, the turbo is still spooling.
        let e = apex_sim::VehicleParams::from_spec(&turbo).unwrap().engine;
        let rpm = e.peak_torque_rpm();
        let mut b = 0.0;
        for _ in 0..100 {
            b = e.spool(b, 1.0, rpm, 0.001);
        }
        assert!(b > 0.05 && b < 0.4, "{car} boost {b}");
        assert!(
            e.torque_on_boost(rpm, 1.0, b) < 0.9 * e.full_torque(rpm),
            "{car}"
        );
        let stock_e = apex_sim::VehicleParams::from_spec(&apex_spec::parse_vehicle(json).unwrap())
            .unwrap()
            .engine;
        assert_eq!(
            stock_e.spool(0.0, 1.0, rpm, 0.001),
            1.0,
            "{car}: stock boost follows the throttle"
        );
    }
}

#[test]
fn the_test_drive_passes_built_in_parts_and_catches_a_broken_car() {
    let r = garage::test_drive(MX5, part("engine-v8-5000-crossplane"));
    assert_eq!(r["ok"], true, "{r}");
    let figs = r["figures"].as_array().unwrap();
    assert_eq!(figs.len(), 4);
    let t = &figs[0];
    assert!(
        t["after"].as_f64().unwrap() < t["before"].as_f64().unwrap(),
        "{t}"
    );

    // No built-in part is refused on the standard car or the F1 car (every stock car passes; this keeps it quick).
    let cars = apex_web_sim::STOCK_CARS;
    for car in [MX5, cars[cars.len() - 1]] {
        for text in garage::CATALOGUE {
            let r = garage::test_drive(car, text);
            assert_eq!(r["ok"], true, "{r}");
        }
    }

    // A part that doesn't fit at all is an error, not a crash.
    let r = garage::test_drive(MX5, "{\"format\": \"apex-part/0.2\"}");
    assert_eq!(r["ok"], false);
    assert!(!r["errors"].as_array().unwrap().is_empty());
}

#[test]
fn strip_performance_matches_performance_test_strip_fields() {
    let f1 = stock("f1-2025");
    let f1_ups = garage::upgrades_for("f1-2025");
    let low_wing = f1_ups
        .iter()
        .find(|u| u["id"] == "f1-wing-low")
        .unwrap()
        .to_string();
    let cars = [
        apex_spec::parse_vehicle(MX5).unwrap(),
        apex_spec::parse_vehicle(f1).unwrap(),
        garage::build_vehicle(f1, &format!("[{low_wing}]")).unwrap(),
    ];
    for car in &cars {
        let full = garage::performance(car).unwrap();
        let strip = garage::strip_performance(car).unwrap();
        for key in [
            "top_speed_kmh",
            "zero_to_100_kmh_s",
            "braking_100_0_m",
            "max_lateral_g",
        ] {
            assert_eq!(
                strip[key], full[key],
                "{}: strip_performance mismatch on {key}",
                car.id
            );
        }
        assert!(strip.get("pi").is_none());
        assert!(strip.get("class").is_none());
        assert!(strip.get("lap_s").is_none());
    }
}
