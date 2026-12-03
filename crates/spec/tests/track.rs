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
