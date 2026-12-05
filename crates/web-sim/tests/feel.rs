//! What the driver feels: the wheel's self-aligning pull and the accelerations sent for force feedback and camera.

use apex_sim::{Controls, Mode};
use apex_web_sim::{Session, MX5, TEST_LOOP};

fn session() -> Session {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let track = apex_spec::parse_track(TEST_LOOP).unwrap();
    Session::new(spec, &track, Mode::Fun).unwrap()
}

fn drive(s: &mut Session, secs: f64, c: Controls) {
    let dt = 1.0 / 120.0;
    let mut t = 0.0;
    while t < secs {
        s.set_controls(c);
        s.step(dt);
        t += dt;
    }
}

#[test]
fn a_left_turn_pulls_the_wheel_back_right_and_pushes_the_driver_right() {
    let mut s = session();
    drive(
        &mut s,
        4.0,
        Controls {
            throttle: 0.5,
            ..Default::default()
        },
    );
    let straight = s.state();
    assert!(
        straight[50].abs() < 0.15,
        "little pull on the straight: {}",
        straight[50]
    );
    assert!(straight[53] > 0.05, "accelerating: {} g", straight[53]);
    drive(
        &mut s,
        1.5,
        Controls {
            throttle: 0.2,
            steer: 0.25,
            ..Default::default()
        },
    );
    let turning = s.state();
    assert!(
        turning[50] < -0.1,
        "the wheel pulls back towards centre: {}",
        turning[50]
    );
    assert!(
        turning[52] > 0.1,
        "accelerating left in a left turn: {} g",
        turning[52]
    );
}

#[test]
fn the_pull_goes_light_as_the_front_tyres_slide() {
    let mut s = session();
    drive(
        &mut s,
        5.0,
        Controls {
            throttle: 1.0,
            ..Default::default()
        },
    );
    // A modest turn, then far more lock than the tyres can use.
    drive(
        &mut s,
        0.6,
        Controls {
            steer: 0.12,
            ..Default::default()
        },
    );
    let modest = s.state()[50].abs();
    drive(
        &mut s,
        0.4,
        Controls {
            steer: 1.0,
            ..Default::default()
        },
    );
    let sliding = s.state()[50].abs();
    assert!(modest > 0.1, "modest turn pulls: {modest}");
    assert!(
        sliding < modest * 1.3,
        "past the limit the pull doesn't keep growing: {modest} then {sliding}"
    );
}
