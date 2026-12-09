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
    // The road alone: this robot doesn't look out for traffic.
    s.traffic_mut().unwrap().density = 0.0;
    s.events_mut().unwrap().on = false;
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

#[test]
fn traffic_drives_its_lanes_and_gives_way() {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let mut s = Session::new_endless(spec, 2024, Mode::Realistic).unwrap();
    let mut most = 0;
    for _ in 0..(90 * 100) {
        let c = robot(&s);
        s.set_controls(c);
        s.step(0.01);
        let t = s.traffic().unwrap();
        most = most.max(t.cars.len());
        let st = s.traffic_state();
        for v in st.chunks(apex_web_sim::traffic::STRIDE) {
            assert!(v.iter().all(|x| x.is_finite()));
        }
        // No two vehicles in a lane on top of each other.
        for (i, a) in t.cars.iter().enumerate() {
            for b in t.cars.iter().skip(i + 1) {
                if a.dir == b.dir {
                    assert!((a.s - b.s).abs() > 4.0, "traffic piled up at {:.0}", a.s);
                }
            }
        }
    }
    assert!(most >= 4, "only {most} vehicles");
    // The robot drives the centreline, between the lanes: it got on fine.
    assert!(s.road_distance().unwrap() > 1500.0);
}

#[test]
fn driving_into_traffic_bumps_both() {
    use apex_web_sim::traffic::Kind;
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let mut s = Session::new_endless(spec, 7, Mode::Fun).unwrap();
    let at = s.road_distance().unwrap();
    let t = s.traffic_mut().unwrap();
    t.cars.clear();
    // A van coming the other way, in the lane ahead of the car (the road's left half).
    t.place(at + 60.0, -1.0, Kind::Van, 0.0);
    // Put the car in that lane and drive at it.
    let p = s.road_point(at).unwrap();
    let left = [-p.dir[1], p.dir[0]];
    s.world_mut().place_vehicle(
        apex_sim::VehicleId(0),
        p.pos[0] + left[0] * 2.3,
        p.pos[1] + left[1] * 2.3,
        p.dir[1].atan2(p.dir[0]),
    );
    s.set_controls(Controls {
        throttle: 1.0,
        ..Default::default()
    });
    let mut hit = false;
    for _ in 0..800 {
        s.step(0.01);
        if s.traffic().unwrap().bumped(0) {
            hit = true;
            break;
        }
    }
    assert!(hit, "never reached the van");
    let v = &s.world().vehicles()[0];
    assert!(v.body.pos.is_finite() && v.forward_speed() < 15.0);
}

#[test]
fn rocks_on_the_road_stop_the_car_and_traffic_waits_for_cows() {
    use apex_web_sim::events::{COW, ROCK};
    use apex_web_sim::traffic::Kind;
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let mut s = Session::new_endless(spec, 7, Mode::Fun).unwrap();
    let at = s.road_distance().unwrap();
    s.traffic_mut().unwrap().cars.clear();
    s.traffic_mut().unwrap().density = 0.0001;
    let e = s.events_mut().unwrap();
    e.things.clear();
    // A rock in the car's lane (the road's right), a cow in the oncoming lane ahead of a lorry.
    e.place(ROCK, at + 50.0, -2.3);
    e.place(COW, at + 160.0, 2.3);
    s.traffic_mut()
        .unwrap()
        .place(at + 230.0, -1.0, Kind::Truck, 14.0);
    let p = s.road_point(at).unwrap();
    let left = [-p.dir[1], p.dir[0]];
    s.world_mut().place_vehicle(
        apex_sim::VehicleId(0),
        p.pos[0] - left[0] * 2.3,
        p.pos[1] - left[1] * 2.3,
        p.dir[1].atan2(p.dir[0]),
    );
    s.set_controls(Controls {
        throttle: 1.0,
        ..Default::default()
    });
    let mut fastest = 0.0f64;
    for _ in 0..600 {
        s.step(0.01);
        fastest = fastest.max(s.world().vehicles()[0].forward_speed());
    }
    let v = &s.world().vehicles()[0];
    assert!(v.body.pos.is_finite());
    let now = s.road_distance().unwrap();
    assert!(
        now < at + 50.0,
        "drove through the rock: at {:.1} m",
        now - at
    );
    assert!(fastest > 8.0, "never got going ({fastest:.1} m/s)");
    // The lorry stops short of the cow and waits.
    for _ in 0..1500 {
        s.step(0.01);
    }
    let lorry = s
        .traffic()
        .unwrap()
        .cars
        .iter()
        .find(|c| c.kind == Kind::Truck)
        .copied()
        .unwrap();
    assert!(
        lorry.s > at + 160.0 + 5.0,
        "lorry at {:.1} m past the cow",
        at + 160.0 - lorry.s
    );
    assert!(
        lorry.speed < 0.5,
        "lorry still moving at {:.1} m/s",
        lorry.speed
    );
}
