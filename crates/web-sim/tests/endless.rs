//! Endless mode, driven natively: a robot drives several kilometres of generated road through changing land.

use apex_sim::{Controls, Mode};
use apex_web_sim::{Session, MX5};

/// Pure pursuit on the road ahead, slowing for corners and crests.
fn robot(s: &Session) -> Controls {
    let v = &s.world().vehicles()[0];
    let p = v.body.pos;
    let at = s.road_distance().unwrap();
    let speed = v.forward_speed();
    let ahead = s.road_point(at + 8.0 + 0.8 * speed).unwrap();
    let fwd = v.forward();
    let (dx, dy) = (ahead.pos[0] - p.x, ahead.pos[1] - p.y);
    let alpha = (dy.atan2(dx) - fwd.y.atan2(fwd.x) + std::f64::consts::PI)
        .rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    let delta = (2.0 * v.params.wheelbase * alpha.sin() / dx.hypot(dy).max(1.0)).atan();
    let steer = (delta / v.params.max_steer).clamp(-1.0, 1.0);
    // Corner speed from the tightest curvature in the next 120 m, at 0.6 g.
    let k = (0..60)
        .filter_map(|i| s.road_point(at + i as f64 * 2.0))
        .map(|q| q.curvature.abs())
        .fold(1e-4, f64::max);
    let limit = (0.6 * 9.81 / k).sqrt().min(32.0);
    // Realistic mode: change up near the redline, down when the revs drop.
    let rpm = v.telemetry().engine_rpm;
    Controls {
        shift_up: rpm > 6800.0,
        shift_down: rpm < 2500.0 && v.telemetry().gear > 2,
        throttle: if speed < limit { 1.0 } else { 0.0 },
        brake: if speed > limit + 3.0 { 0.6 } else { 0.0 },
        steer,
        ..Default::default()
    }
}

#[test]
fn robot_drives_kilometres_of_endless_road() {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    // Realistic: Fun mode reduces steering lock at speed for keyboards, which this robot doesn't expect.
    let mut s = Session::new_endless(spec, 2024, Mode::Realistic).unwrap();
    let start = s.road_distance().unwrap();
    let mut off = 0;
    let mut steps = 0;
    while s.road_distance().unwrap() < start + 3000.0 && steps < 3 * 60 * 100 {
        let c = robot(&s);
        s.set_controls(c);
        s.step(0.01);
        steps += 1;
        let v = &s.world().vehicles()[0];
        let p = v.body.pos;
        let q = s.road_point(s.road_distance().unwrap()).unwrap();
        if (q.pos[0] - p.x).hypot(q.pos[1] - p.y) > 4.5 {
            off += 1;
        }
    }
    let gone = s.road_distance().unwrap() - start;
    assert!(gone >= 3000.0, "only {gone:.0} m in {steps} steps");
    assert!(
        off < steps / 50,
        "off the asphalt for {off} of {steps} steps"
    );
    let st = s.state();
    assert!(st[48] > 3000.0 && st[49] >= st[48] - 1.0);
    let w = s.world();
    let err = w.vehicles()[0].energy_balance_error(&w.env).abs();
    let moved = w.vehicles()[0].energy.fuel_litres() * 34.2e6;
    assert!(err < 1e-3 * moved.max(1.0), "energy books off by {err} J");
}

#[test]
fn reset_puts_the_car_back_on_the_road() {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let mut s = Session::new_endless(spec, 7, Mode::Fun).unwrap();
    s.set_controls(Controls {
        throttle: 1.0,
        steer: 1.0,
        ..Default::default()
    });
    for _ in 0..600 {
        s.step(0.01);
    }
    s.reset_to_track();
    s.step(0.01);
    let p = s.world().vehicles()[0].body.pos;
    let q = s.road_point(s.road_distance().unwrap()).unwrap();
    assert!((q.pos[0] - p.x).hypot(q.pos[1] - p.y) < 1.0);
}

#[test]
fn flat_out_off_the_road_the_car_crashes_but_never_breaks() {
    // Full throttle, no steering: the car leaves the road, crosses open land, takes off over crests and
    // rolls. Its body must land on the ground (not fall through it) and the numbers must stay real.
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    for seed in [1u64, 7] {
        let mut s = Session::new_endless(spec.clone(), seed, Mode::Fun).unwrap();
        s.set_controls(Controls {
            throttle: 1.0,
            ..Default::default()
        });
        for i in 0..(120 * 100) {
            s.step(0.01);
            let v = &s.world().vehicles()[0];
            let p = v.body.pos;
            assert!(
                p.is_finite() && v.body.vel.is_finite(),
                "seed {seed}: broke at step {i}"
            );
            let ground = s.world().ground.sample(p.x, p.y).height;
            assert!(
                p.z > ground - 1.0,
                "seed {seed}: fell through the ground at step {i} ({:.1} m below)",
                ground - p.z
            );
            assert!(v.speed() < 120.0, "seed {seed}: flung off at step {i}");
        }
    }
}
