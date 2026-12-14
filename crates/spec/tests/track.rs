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

fn track_file(name: &str) -> apex_spec::Track {
    parse_track(
        &std::fs::read_to_string(format!(
            "{}/../../tracks/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap()
}

const REAL: [&str; 8] = [
    "silverstone",
    "suzuka",
    "spa",
    "monza",
    "interlagos",
    "spielberg",
    "nurburgring-gp",
    "catalunya",
];

#[test]
fn real_circuits_are_valid_and_the_right_length() {
    // Published lap lengths, m.
    let published = [
        5891.0, 5807.0, 7004.0, 5793.0, 4309.0, 4318.0, 5148.0, 4657.0,
    ];
    for (name, want) in REAL.iter().zip(published) {
        let t = track_file(name);
        assert!(t.problems().is_empty(), "{name}: {:?}", t.problems());
        assert!(!t.source.is_empty(), "{name} needs a source");
        let len = t.length();
        assert!(
            (len - want).abs() / want < 0.01,
            "{name}: {len:.0} m, published {want} m"
        );
    }
}

#[test]
fn barriers_keep_cars_in_and_leave_the_road_clear() {
    for name in ["test-loop", "hill-loop", "silverstone", "suzuka", "monza"] {
        let t = track_file(name);
        let ter = apex_spec::Terrain::new(&t);
        assert!(ter.has_walls(), "{name}");
        let runoff = t.runoff_m.unwrap();
        let line = t.centreline(2.0);
        let len = t.length();
        for p in line.iter().step_by(5) {
            let left = [-p.dir[1], p.dir[0]];
            let z = p.z + 0.5;
            // Anywhere on the road and kerbs is clear of the walls.
            for off in [
                -(t.width_m / 2.0 + t.kerb_width_m),
                0.0,
                t.width_m / 2.0 + t.kerb_width_m,
            ] {
                let (x, y) = (p.pos[0] + left[0] * off, p.pos[1] + left[1] * off);
                assert!(
                    ter.wall(x, y, z).is_none(),
                    "{name}: wall on the road at s {:.0} off {off}",
                    p.s
                );
            }
            // On straights, far beyond the run-off is always through a wall, pushed back towards the road.
            let k = line.iter().position(|q| q.s == p.s).unwrap();
            let straight = (0..80).all(|d| {
                line[(k + line.len() + d - 40) % line.len()].curvature.abs() < 1.0 / 400.0
            });
            for sign in [-1.0, 1.0] {
                if !straight {
                    break;
                }
                let off = sign * (t.width_m / 2.0 + 1.6 * runoff + 1.0);
                let (x, y) = (p.pos[0] + left[0] * off, p.pos[1] + left[1] * off);
                let other = line.iter().any(|q| {
                    let ds = (q.s - p.s).abs();
                    ds.min(len - ds) > 80.0
                        && (q.pos[0] - x).hypot(q.pos[1] - y)
                            < 2.0 * (t.width_m / 2.0 + 1.6 * runoff) + 4.0
                });
                if other {
                    continue; // another stretch's run-off
                }
                let (depth, back) = ter
                    .wall_margin(x, y, z)
                    .unwrap_or_else(|| panic!("{name}: no wall at s {:.0}", p.s));
                assert!(depth > 0.0);
                assert!(
                    back[0] * left[0] * sign + back[1] * left[1] * sign < 0.0,
                    "{name}: s {:.0} side {sign} back {back:?}",
                    p.s
                );
            }
        }
    }
}

#[test]
fn an_open_track_has_no_barriers() {
    let mut t = test_loop();
    t.runoff_m = None;
    let ter = apex_spec::Terrain::new(&t);
    assert!(!ter.has_walls());
    assert!(ter.wall(0.0, 200.0, 0.5).is_none());
    // And it stays open through a save and load.
    let again = parse_track(&serde_json::to_string(&t).unwrap()).unwrap();
    assert_eq!(again.runoff_m, None);
}

#[test]
fn suzuka_crosses_itself_on_a_bridge() {
    let t = track_file("suzuka");
    let line = t.centreline(2.0);
    let ter = apex_spec::Terrain::new(&t);
    // Find where the two stretches cross.
    let (mut best, mut at) = (f64::MAX, (0, 0));
    for i in (0..line.len()).step_by(2) {
        for j in (i + 100..line.len()).step_by(2) {
            let d = (line[i].pos[0] - line[j].pos[0]).hypot(line[i].pos[1] - line[j].pos[1]);
            if d < best {
                best = d;
                at = (i, j);
            }
        }
    }
    let (lo, hi) = (line[at.0], line[at.1]);
    assert!(best < 3.0, "closest {best}");
    assert!(
        hi.z - lo.z >= apex_spec::BRIDGE_CLEARANCE,
        "{} over {}",
        hi.z,
        lo.z
    );
    let [x, y] = lo.pos;
    // A wheel on the bridge stands on the bridge; one below stands on the road beneath; the land is the lower.
    assert!((ter.height_at(x, y, hi.z + 0.5) - hi.z).abs() < 0.3);
    assert!((ter.height_at(x, y, lo.z + 0.5) - lo.z).abs() < 0.3);
    assert!((ter.height(x, y) - lo.z).abs() < 0.3);
    assert_eq!(ter.patch_at(x, y, hi.z + 0.5), apex_spec::Patch::Asphalt);
    // Neither road is walled off by the other.
    assert!(ter.wall(x, y, hi.z + 0.5).is_none());
    assert!(ter.wall(x, y, lo.z + 0.5).is_none());
}

#[test]
fn corners_have_gravel_on_the_outside() {
    let t = track_file("silverstone");
    let ter = apex_spec::Terrain::new(&t);
    let gravel = t
        .centreline(2.0)
        .iter()
        .filter(|p| p.curvature.abs() > 1.0 / apex_spec::KERB_RADIUS)
        .filter(|p| {
            // Outside of the corner: right when turning left.
            let sign = if p.curvature > 0.0 { -1.0 } else { 1.0 };
            let off = sign * (t.width_m / 2.0 + t.kerb_width_m + 4.0);
            let (x, y) = (p.pos[0] - p.dir[1] * off, p.pos[1] + p.dir[0] * off);
            ter.patch(x, y) == apex_spec::Patch::Gravel
        })
        .count();
    assert!(gravel > 100, "{gravel}");
}

#[test]
fn oversized_chord_length_is_rejected_before_sampling() {
    let points: Vec<[f64; 2]> = (0..20)
        .map(|i| {
            if i % 2 == 0 {
                [-20_000.0, -20_000.0]
            } else {
                [20_000.0, 20_000.0]
            }
        })
        .collect();
    let t = custom(&points);
    let problems = t.problems();
    assert!(
        problems.iter().any(|p| p.contains("longer than 50 km")),
        "{problems:?}"
    );
    assert!(t.centreline(1.0).is_empty());
}

#[test]
fn too_many_control_points_are_rejected() {
    let count = apex_spec::MAX_CONTROL_POINTS + 1;
    let radius = 500.0;
    let points: Vec<[f64; 2]> = (0..count)
        .map(|i| {
            let angle = std::f64::consts::TAU * i as f64 / count as f64;
            [radius * angle.cos(), radius * angle.sin()]
        })
        .collect();
    let t = custom(&points);
    let problems = t.problems();
    assert!(
        problems
            .iter()
            .any(|p| p.contains(&apex_spec::MAX_CONTROL_POINTS.to_string())),
        "{problems:?}"
    );
    assert!(t.centreline(1.0).is_empty());
}

#[test]
fn centreline_guards_against_non_finite_and_overflow() {
    let nan_track = custom(&[[0.0, 0.0], [f64::NAN, 0.0], [100.0, 100.0], [0.0, 100.0]]);
    assert!(nan_track.centreline(1.0).is_empty());

    let inf_track = custom(&[
        [0.0, 0.0],
        [f64::INFINITY, 0.0],
        [100.0, 100.0],
        [0.0, 100.0],
    ]);
    assert!(inf_track.centreline(1.0).is_empty());

    let overflow_track = custom(&[[-1e308, 0.0], [1e308, 0.0], [1e308, 100.0], [-1e308, 100.0]]);
    assert!(overflow_track.centreline(1.0).is_empty());
}
