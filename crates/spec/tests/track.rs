use apex_spec::{parse_track, TRACK_FORMAT};

fn test_loop() -> apex_spec::Track {
    parse_track(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tracks/test-loop.json"
        ))
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn test_loop_is_valid() {
    let t = test_loop();
    assert_eq!(t.format, TRACK_FORMAT);
    assert!(t.problems().is_empty(), "{:?}", t.problems());
}

#[test]
fn centreline_is_closed_and_evenly_spaced() {
    let t = test_loop();
    let line = t.centreline(2.0);
    let len = t.length();
    assert!((900.0..1400.0).contains(&len), "length {len}");
    // Even spacing, including the closing gap back to the start.
    for i in 0..line.len() {
        let (a, b) = (line[i].pos, line[(i + 1) % line.len()].pos);
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        assert!((1.5..2.5).contains(&d), "gap {d} at {i}");
    }
    // Starts at the first control point heading towards the second.
    assert!(line[0].pos[0].abs() < 1e-6 && line[0].pos[1].abs() < 1e-6);
    assert!(line[0].dir[0] > 0.99);
    // A closed loop turns through one full turn: the curvature integrates to 2 pi (anticlockwise).
    let turn: f64 = line
        .iter()
        .map(|p| p.curvature * 2.0 * len / line.len() as f64 / 2.0)
        .sum();
    assert!(
        (turn - std::f64::consts::TAU).abs() < 0.1,
        "total turn {turn}"
    );
}

#[test]
fn problems_are_reported() {
    let mut t = test_loop();
    t.format = "apex-track/9".into();
    t.width_m = 1.0;
    t.control_points.truncate(3);
    let p = t.problems();
    assert_eq!(p.len(), 3, "{p:?}");
}

fn custom(points: &[[f64; 2]]) -> apex_spec::Track {
    let mut t = test_loop();
    t.id = "custom".into();
    t.control_points = points.to_vec();
    t
}

#[test]
fn a_figure_of_eight_runs_into_itself() {
    let t = custom(&[
        [0.0, 0.0],
        [200.0, 200.0],
        [400.0, 0.0],
        [200.0, -200.0],
        [0.0, 200.0],
        [-200.0, 0.0],
        [0.0, -200.0],
    ]);
    assert!(t.crossing().is_some());
    assert!(
        t.problems().iter().any(|p| p.contains("runs into itself")),
        "{:?}",
        t.problems()
    );
}

#[test]
fn a_tight_hairpin_is_not_a_crossing() {
    // Long straights joined by hairpins of about 12 m radius.
    let t = custom(&[
        [0.0, 0.0],
        [300.0, 0.0],
        [312.0, 12.0],
        [300.0, 24.0],
        [0.0, 24.0],
        [-12.0, 12.0],
    ]);
    assert!(t.crossing().is_none(), "{:?}", t.crossing());
}

#[test]
fn a_tiny_circuit_is_too_short() {
    let t = custom(&[[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]]);
    assert!(
        t.problems().iter().any(|p| p.contains("at least 200 m")),
        "{:?}",
        t.problems()
    );
}

fn hill_loop() -> apex_spec::Track {
    apex_spec::parse_track(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tracks/hill-loop.json"
        ))
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn flat_files_stay_flat_and_round_trip_without_heights() {
    let t = test_loop();
    assert!(t.heights_m.is_empty() && !t.is_hilly());
    let json = serde_json::to_string(&t).unwrap();
    assert!(json.contains("[0.0,0.0]"), "{json}");
    assert_eq!(apex_spec::parse_track(&json).unwrap(), t);
    assert!(t
        .centreline(2.0)
        .iter()
        .all(|p| p.z == 0.0 && p.grade == 0.0));
}

#[test]
fn hills_read_round_trip_and_follow_the_points() {
    let t = hill_loop();
    assert!(t.problems().is_empty(), "{:?}", t.problems());
    assert_eq!(t.heights_m.len(), t.control_points.len());
    assert_eq!(
        apex_spec::parse_track(&serde_json::to_string(&t).unwrap()).unwrap(),
        t
    );
    let line = t.centreline(2.0);
    let top = line.iter().map(|p| p.z).fold(f64::MIN, f64::max);
    assert!((19.0..22.0).contains(&top), "top {top}");
    // There is a crest (negative vertical curvature) and a dip somewhere.
    assert!(line.iter().any(|p| p.vertical_curvature < -0.001));
    assert!(line.iter().any(|p| p.vertical_curvature > 0.001));
    // The terrain under the road is the road's height, level across, and eases to 0 m far away.
    let ter = apex_spec::Terrain::new(&t);
    for p in line.iter().step_by(7) {
        let n = [-p.dir[1], p.dir[0]];
        for off in [0.0, 3.0, -5.0] {
            let h = ter.height(p.pos[0] + n[0] * off, p.pos[1] + n[1] * off);
            assert!(
                (h - p.z).abs() < 0.05,
                "at {} off {off}: {h} vs {}",
                p.s,
                p.z
            );
        }
    }
    assert_eq!(ter.height(5000.0, 5000.0), 0.0);
    // Beyond the kerbs the land slopes down from the top of the hill, smoothly.
    let p = line.iter().max_by(|a, b| a.z.total_cmp(&b.z)).unwrap();
    let n = [-p.dir[1], p.dir[0]];
    let mut last = p.z;
    for k in 1..40 {
        let off = 6.4 + k as f64 * 2.0;
        let h = ter.height(p.pos[0] + n[0] * off, p.pos[1] + n[1] * off);
        assert!(
            h <= last + 1e-6 && last - h < 2.5,
            "off {off}: {h} after {last}"
        );
        last = h;
    }
    assert!(last < p.z * 0.5);
}

#[test]
fn too_steep_and_too_high_are_refused() {
    let mut t = hill_loop();
    t.heights_m[4] = 60.0;
    assert!(
        t.problems().iter().any(|p| p.contains("steeper")),
        "{:?}",
        t.problems()
    );
    t.heights_m[4] = 500.0;
    assert!(t.problems().iter().any(|p| p.contains("-200 to 200")));
}
