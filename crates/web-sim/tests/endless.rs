//! Endless mode, driven natively: a robot drives several kilometres of generated road through changing land.

use apex_sim::{Controls, Mode};
use apex_web_sim::{Session, MX5};

/// Pure pursuit on the road ahead, slowing for corners and crests.
fn robot(s: &Session) -> Controls {
    robot_in(s, 0.0)
}

/// The robot, keeping `right` metres right of the centreline.
fn robot_in(s: &Session, right: f64) -> Controls {
    let v = &s.world().vehicles()[0];
    let p = v.body.pos;
    let at = s.road_distance().unwrap();
    let speed = v.forward_speed();
    let ahead = s.road_point(at + 8.0 + 0.8 * speed).unwrap();
    let fwd = v.forward();
    let (dx, dy) = (
        ahead.pos[0] + ahead.dir[1] * right - p.x,
        ahead.pos[1] - ahead.dir[0] * right - p.y,
    );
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
        let mut c = robot_in(&s, 2.0);
        // Keep a gap to anything slower ahead in the lane.
        let (at, v) = (
            s.road_distance().unwrap(),
            s.world().vehicles()[0].forward_speed(),
        );
        if s.traffic()
            .unwrap()
            .cars
            .iter()
            .any(|t| t.dir > 0.0 && t.s > at && t.s - at < 15.0 + 1.5 * v && t.speed < v)
        {
            c.throttle = 0.0;
            c.brake = 0.5;
        }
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
    // The robot keeps to its own lane: it got on fine.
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

/// The road's steepest stretch in the first 1.5 km of a run: where a car put back level used to hop and tip.
fn steepest(s: &Session) -> apex_spec::endless::RoadPoint {
    let s0 = s.road_distance().unwrap();
    let grade = |a: f64| match (s.road_point(a), s.road_point(a + 2.0)) {
        (Some(p), Some(q)) => ((q.z - p.z) / 2.0).abs(),
        _ => 0.0,
    };
    let a = (0..1500)
        .map(|i| s0 + i as f64)
        .max_by(|a, b| grade(*a).total_cmp(&grade(*b)))
        .unwrap();
    s.road_point(a).unwrap()
}

#[test]
fn reset_leaves_the_car_still_and_square_to_the_road() {
    let spec = apex_spec::parse_vehicle(apex_web_sim::STOCK_CARS[6]).unwrap();
    for seed in [1u64, 2, 5, 8] {
        let mut s = Session::new_endless(spec.clone(), seed, Mode::Fun).unwrap();
        s.traffic_mut().unwrap().density = 0.0;
        // Crash off the road beside the steepest stretch, upside down, then reset there.
        let q = steepest(&s);
        let car = apex_sim::VehicleId(0);
        let (x, y) = (q.pos[0] - q.dir[1] * 25.0, q.pos[1] + q.dir[0] * 25.0);
        s.world_mut().place_vehicle(car, x, y, 1.0);
        s.world_mut().vehicle_mut(car).body.rot = apex_sim::DQuat::from_rotation_x(3.0);
        s.world_mut().vehicle_mut(car).body.ang_vel = apex_sim::DVec3::new(2.0, 1.0, 3.0);
        s.set_controls(Controls {
            throttle: 1.0,
            steer: 1.0,
            ..Default::default()
        });
        for _ in 0..200 {
            s.step(0.01);
        }
        s.reset_to_track();
        // Hands off: the car must sit completely still, all four tyres down, square to the road.
        s.set_controls(Controls::default());
        let start = s.world().vehicles()[0].body.pos;
        for i in 0..300 {
            s.step(0.01);
            let v = &s.world().vehicles()[0];
            let n = s.world().ground.sample(v.body.pos.x, v.body.pos.y).normal;
            let lean = (v.body.rot * apex_sim::DVec3::Z)
                .angle_between(n)
                .to_degrees();
            assert!(lean < 1.5, "seed {seed}: leaning {lean:.1} deg at step {i}");
            assert!(v.speed() < 0.02, "seed {seed}: moving {:.3} m/s", v.speed());
            assert!(
                v.body.ang_vel.length() < 0.02,
                "seed {seed}: rocking at step {i}"
            );
            assert!(
                v.wheels.iter().all(|w| w.contact),
                "seed {seed}: a wheel up"
            );
        }
        let moved = s.world().vehicles()[0].body.pos.distance(start);
        assert!(moved < 0.01, "seed {seed}: crept {moved:.3} m");
        // The brakes let go as soon as the player drives.
        s.set_controls(Controls {
            throttle: 1.0,
            ..Default::default()
        });
        for _ in 0..200 {
            s.step(0.01);
        }
        assert!(
            s.world().vehicles()[0].speed() > 5.0,
            "seed {seed}: held after throttle"
        );
    }
}

#[test]
fn a_car_in_the_river_is_never_thrown_out_and_a_reset_restarts_its_engine() {
    let spec = apex_spec::parse_vehicle(apex_web_sim::STOCK_CARS[6]).unwrap();
    let mut tried = 0;
    for seed in 1u64..=30 {
        let mut s = Session::new_endless(spec.clone(), seed, Mode::Fun).unwrap();
        s.traffic_mut().unwrap().density = 0.0;
        let s0 = s.road_distance().unwrap();
        let Some(q) = (0..400)
            .filter_map(|i| s.road_point(s0 + i as f64 * 2.0))
            .find(|q| q.bridge > 0.9)
        else {
            continue;
        };
        // Dropped in the river beside a bridge, on open riverbed (not into a bank): the current carries it in
        // under the deck.
        let (x, y) = (q.pos[0] - q.dir[1] * 12.0, q.pos[1] + q.dir[0] * 12.0);
        let g = &s.world().ground;
        let bed = g.sample(x, y).height;
        let open = [(-4.0, 0.0), (4.0, 0.0), (0.0, -4.0), (0.0, 4.0)]
            .iter()
            .all(|(dx, dy)| (g.sample(x + dx, y + dy).height - bed).abs() < 0.8);
        if g.water(x, y).is_none() || !open {
            continue;
        }
        tried += 1;
        let car = apex_sim::VehicleId(0);
        let h = q.dir[1].atan2(q.dir[0]);
        s.world_mut().place_vehicle_at(car, x, y, bed, h);
        for i in 0..500 {
            s.step(0.01);
            let z = s.world().vehicles()[0].body.pos.z;
            assert!(
                z < q.z + 3.0,
                "seed {seed}: thrown {:.0} m up at step {i}",
                z - q.z
            );
        }
        s.reset_to_track();
        let v = &s.world().vehicles()[0];
        assert!(
            !v.drowned && v.water_depth == 0.0,
            "seed {seed}: still drowned"
        );
    }
    assert!(tried >= 4, "only {tried} rivers found");
}

#[test]
fn rocks_on_the_road_stop_the_car_and_traffic_waits_for_cows() {
    use apex_web_sim::events::{COW, ROCK};
    use apex_web_sim::traffic::Kind;
    let spec = apex_spec::parse_vehicle(apex_web_sim::STOCK_CARS[6]).unwrap();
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

/// Fast travel from the map: the car lands on a road at the far city, upright and still, and drives off there.
#[test]
fn fast_travel_lands_on_a_road_at_the_far_city() {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let mut s = Session::new_world(spec, 7, Mode::Fun).unwrap();
    let (x, y) = {
        let e = apex_spec::endless::Endless::world(7);
        let (c, o) = e.continent().unwrap();
        let far = c
            .cities
            .iter()
            .max_by(|a, b| {
                let d = |p: [f64; 2]| (p[0] - o[0]).hypot(p[1] - o[1]);
                d(a.pos).total_cmp(&d(b.pos))
            })
            .unwrap();
        (far.pos[0] - o[0], far.pos[1] - o[1])
    };
    assert!(
        x.hypot(y) > 100_000.0,
        "the far city is only {} m off",
        x.hypot(y)
    );
    assert!(s.travel(x, y));
    let p = s.world().vehicles()[0].body.pos;
    assert!(
        (p.x - x).hypot(p.y - y) < 5_000.0,
        "landed {} m from the city",
        (p.x - x).hypot(p.y - y)
    );
    let at = s.road_distance().unwrap();
    let q = s.road_point(at).unwrap();
    assert!(
        (q.pos[0] - p.x).hypot(q.pos[1] - p.y) < 3.0,
        "not on the road"
    );
    for _ in 0..600 {
        let c = robot(&s);
        s.set_controls(c);
        s.step(1.0 / 120.0);
    }
    let v = &s.world().vehicles()[0];
    assert!(v.forward_speed() > 5.0, "the car did not drive off");
    assert!(v.up().z > 0.9, "the car is not upright");
}

/// Fast travel faces the car the long way along its road, never at a dead end just ahead (a city's roads end in
/// its middle, so the nearest road point is often close to one end).
#[test]
fn fast_travel_faces_away_from_the_road_end() {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let mut s = Session::new_world(spec, 7, Mode::Fun).unwrap();
    let mut places: Vec<(f64, f64)> = {
        let e = apex_spec::endless::Endless::world(7);
        let (c, o) = e.continent().unwrap();
        c.cities
            .iter()
            .map(|t| (t.pos[0] - o[0], t.pos[1] - o[1]))
            .collect()
    };
    // Where the browser game once put the car 80 m short of a dead end, facing it.
    places.push((90_700.0, 29_015.0));
    let mut checked = 0;
    for (x, y) in places {
        if !s.travel(x, y) {
            continue;
        }
        let at = s.road_distance().unwrap();
        let here = s.road_point(at).unwrap();
        let f = s.world().vehicles()[0].forward();
        let along = if f.x * here.dir[0] + f.y * here.dir[1] >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let room =
            [(at + along * 150.0), (at - along * 150.0)].map(|s2| s.road_point(s2).is_some());
        // Only a road under 300 m long may have less than 150 m ahead, and then it must have no more behind.
        assert!(
            room[0] || !room[1],
            "at ({x:.0}, {y:.0}) the car faces a road end with the road going on behind it"
        );
        checked += 1;
    }
    assert!(checked >= 8, "only {checked} places took the car");
}
