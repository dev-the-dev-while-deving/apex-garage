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
