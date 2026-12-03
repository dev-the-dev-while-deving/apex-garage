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
