//! The browser session, driven natively: a robot drives real laps, and laps are counted and timed.

use apex_sim::{Controls, Mode};
use apex_web_sim::{Session, MX5, STATE_LEN, TEST_LOOP};

/// Pure pursuit on the centreline with a speed limit from the curvature ahead (as in the render example).
fn robot(s: &Session, index: &mut usize) -> Controls {
    let line = s.centreline();
    let v = &s.world().vehicles()[0];
    let p = v.body.pos;
    let n = line.len();
    let dist = |i: usize| {
        let q = line[i % n].pos;
        (q[0] - p.x).hypot(q[1] - p.y)
    };
    let mut best = *index;
    for k in 0..60 {
        if dist(*index + k) < dist(best) {
            best = *index + k;
        }
    }
    *index = best % n;
    let speed = v.forward_speed();
    let target = line[(*index + ((6.0 + 0.45 * speed) / 2.0) as usize) % n].pos;
    let fwd = v.forward();
    let (dx, dy) = (target[0] - p.x, target[1] - p.y);
    let alpha = (dy.atan2(dx) - fwd.y.atan2(fwd.x) + std::f64::consts::PI)
        .rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    let delta = (2.0 * v.params.wheelbase * alpha.sin() / dx.hypot(dy).max(1.0)).atan();
    let look = (20.0 + speed * speed / 12.0) / 2.0;
    let k = (0..look as usize)
        .map(|i| line[(*index + i) % n].curvature.abs())
        .fold(0.0, f64::max);
    let err = (0.85 * 9.81 / k.max(1e-4)).sqrt().min(45.0) - speed;
    Controls {
        throttle: (err * 0.4).clamp(0.0, 1.0),
        brake: (-err * 0.15).clamp(0.0, 1.0),
        steer: (delta / v.params.max_steer).clamp(-1.0, 1.0),
        ..Default::default()
    }
}

fn session(mode: Mode) -> Session {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let track = apex_spec::parse_track(TEST_LOOP).unwrap();
    Session::new(spec, &track, mode).unwrap()
}

#[test]
fn robot_laps_are_counted_and_timed() {
    let mut s = session(Mode::Fun);
    let mut index = 0;
    let dt = 1.0 / 60.0;
    let mut t = 0.0;
    while s.completed_laps().len() < 2 && t < 300.0 {
        let c = robot(&s, &mut index);
        s.set_controls(c);
        s.step(dt);
        t += dt;
    }
    let laps = s.completed_laps();
    assert_eq!(laps.len(), 2, "two laps in {t:.0} s");
    for &l in laps {
        assert!(l > 20.0 && l < 150.0, "lap time {l}");
    }
    assert_eq!(s.best_lap(), Some(laps[0].min(laps[1])));
    let state = s.state();
    assert_eq!(state.len(), STATE_LEN);
    assert_eq!(state[30], 3.0, "now on lap 3");
    assert!(state[36] > 0.0, "fuel was burned");
    assert!(state[37] > 60.0, "top speed {}", state[37]);
}

#[test]
fn reset_puts_the_car_on_track_and_voids_the_lap() {
    let mut s = session(Mode::Realistic);
    let mut index = 0;
    // Drive over the line, then reset.
    for _ in 0..(60 * 6) {
        let c = robot(&s, &mut index);
        s.set_controls(c);
        s.step(1.0 / 60.0);
    }
    assert_eq!(s.lap(), 1);
    s.reset_to_track();
    let st = s.state();
    assert_eq!(st[38], 0.0, "lap no longer counts");
    assert!(st[27].abs() < 1.0, "at rest after reset");
}

/// A player-made track (an oval with a chicane), as the editor would save it.
const CUSTOM: &str = r#"{"format":"apex-track/0.1","id":"custom-oval","name":"Oval","width_m":12,
"control_points":[[0,0],[150,0],[220,40],[220,120],[150,160],[90,150],[60,170],[0,160],[-70,120],[-70,40]],
"scenery":{"trees":120,"seed":3}}"#;

#[test]
fn a_custom_track_is_driven_and_timed() {
    let track = apex_web_sim::load_track(CUSTOM).unwrap();
    let mut s = Session::new(apex_spec::parse_vehicle(MX5).unwrap(), &track, Mode::Fun).unwrap();
    let mut index = 0;
    let mut t = 0.0;
    while s.completed_laps().is_empty() && t < 200.0 {
        let c = robot(&s, &mut index);
        s.set_controls(c);
        s.step(1.0 / 60.0);
        t += 1.0 / 60.0;
    }
    assert_eq!(s.completed_laps().len(), 1, "a lap in {t:.0} s");
    assert!(s.completed_laps()[0] > 0.0, "the lap counted");
    // The racing line is worked out for this track, not the test loop.
    let limits = apex_sim::racing_line::CarLimits::from_spec(s.spec()).unwrap();
    let line = apex_sim::racing_line::racing_line(&track, &limits);
    assert!(!line.is_empty());
    let len = track.length();
    let covered: f64 = line
        .windows(2)
        .map(|w| (w[1].pos[0] - w[0].pos[0]).hypot(w[1].pos[1] - w[0].pos[1]))
        .sum();
    assert!(
        (covered - len).abs() < 0.15 * len,
        "line {covered:.0} m vs track {len:.0} m"
    );
}

#[test]
fn broken_tracks_are_refused_with_reasons() {
    assert!(
        apex_web_sim::load_track("").is_ok(),
        "empty means the test loop"
    );
    let e = apex_web_sim::load_track(r#"{"format":"apex-track/0.1","id":"x","name":"x","width_m":2,"control_points":[[0,0],[1,0],[1,1]]}"#).unwrap_err();
    assert!(e.contains("width_m") && e.contains("control points"), "{e}");
    let r = apex_web_sim::check_track(CUSTOM);
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["length_m"].as_f64().unwrap() > 500.0);
}

#[test]
fn robot_laps_the_hill_loop_on_the_road_and_the_books_close() {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    // Open (no barriers): this robot runs wide over the hills, and the test is about riding on the terrain.
    let mut track = apex_spec::parse_track(apex_web_sim::HILL_LOOP).unwrap();
    track.runoff_m = None;
    let ter = apex_spec::Terrain::new(&track);
    let mut s = Session::new(spec, &track, Mode::Fun).unwrap();
    let mut index = 0;
    let dt = 1.0 / 60.0;
    let (mut t, mut top, mut low) = (0.0, f64::MIN, f64::MAX);
    while s.completed_laps().is_empty() && t < 200.0 {
        let c = robot(&s, &mut index);
        s.set_controls(c);
        s.step(dt);
        t += dt;
        let v = &s.world().vehicles()[0];
        let p = v.body.pos;
        // The body rides on the road: CG a few tenths above the ground under it.
        let above = p.z - ter.height(p.x, p.y);
        assert!(
            (0.1..0.9).contains(&above),
            "at {t:.1} s CG {above:.2} m above ground"
        );
        top = top.max(p.z);
        low = low.min(p.z);
    }
    assert_eq!(s.completed_laps().len(), 1, "no lap in {t:.0} s");
    assert!(top - low > 18.0, "climbed {:.1} m", top - low);
    let v = &s.world().vehicles()[0];
    let env = s.world().env;
    let err = v.energy_balance_error(&env);
    let flow = v.energy.crank_work_j + v.energy.losses_j();
    assert!(
        err.abs() < 0.005 * flow,
        "balance error {err} J of {flow} J"
    );
}

#[test]
fn every_stock_track_passes_its_checks_and_has_a_racing_line() {
    for text in [
        apex_web_sim::TEST_LOOP,
        apex_web_sim::HILL_LOOP,
        apex_web_sim::PROVING_GROUND,
    ] {
        let r = apex_web_sim::check_track(text);
        assert_eq!(r["ok"], true, "{r}");
        let track = apex_spec::parse_track(text).unwrap();
        let car = apex_spec::parse_vehicle(apex_web_sim::MX5).unwrap();
        let limits = apex_sim::racing_line::CarLimits::from_spec(&car).unwrap();
        let line = apex_sim::racing_line::racing_line(&track, &limits);
        let lap = apex_sim::racing_line::lap_time(&line);
        assert!(lap > 20.0 && lap < 300.0, "{}: {lap}", track.id);
    }
}

#[test]
fn the_proving_ground_straight_is_long_enough_for_a_quarter_mile_and_braking() {
    let t = apex_spec::parse_track(apex_web_sim::PROVING_GROUND).unwrap();
    assert!(t.length() > 3000.0, "{}", t.length());
    // From just after the start line, 850 m run straight east (to well under a metre): a quarter mile from a
    // standstill, then room to brake from top speed.
    let c = t.centreline(2.0);
    for p in c.iter().filter(|p| p.s > 60.0).take_while(|p| p.s < 850.0) {
        assert!(p.pos[1].abs() < 0.8 && p.dir[0] > 0.999, "{:?}", p.pos);
    }
}
