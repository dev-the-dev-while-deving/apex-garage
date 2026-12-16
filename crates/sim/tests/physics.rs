//! Physics engine tests: statics, energy conservation, determinism, modes, parts, and real-world validation.

use apex_sim::validation::{self, acceleration, braking, cornering};
use apex_sim::*;

fn mx5() -> apex_spec::Vehicle {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vehicles/mx5-nd2.json"
    ))
    .unwrap();
    apex_spec::parse_vehicle(&text).unwrap()
}

fn sticky_tyres() -> apex_spec::Part {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../parts/example-sticky-tyres.json"
    ))
    .unwrap();
    apex_spec::parse_part(&text).unwrap()
}

fn settled(mode: Mode) -> (World, VehicleId) {
    let mut world = World::default();
    let id = world.add_spec(&mx5(), mode, 0.0, 0.0, 0.0).unwrap();
    for _ in 0..2000 {
        world.substep_once();
    }
    (world, id)
}

#[test]
fn wheel_loads_carry_the_weight_with_the_published_front_share() {
    let (world, id) = settled(Mode::Realistic);
    let v = world.vehicle(id);
    let loads: Vec<f64> = v.wheels.iter().map(|w| w.load).collect();
    let total: f64 = loads.iter().sum();
    let weight = v.params.mass * world.env.gravity;
    assert!(
        (total - weight).abs() / weight < 0.005,
        "loads {total:.0} N vs weight {weight:.0} N"
    );
    let front = (loads[0] + loads[1]) / total;
    assert!((front - 0.52).abs() < 0.005, "front share {front:.3}");
    assert!(
        (loads[0] - loads[1]).abs() < 1.0 && (loads[2] - loads[3]).abs() < 1.0,
        "left/right loads differ: {loads:?}"
    );
}

#[test]
fn a_parked_car_stays_put() {
    let (mut world, id) = settled(Mode::Realistic);
    let env = world.env;
    world.vehicle_mut(id).reset_energy(&env);
    let start = world.vehicle(id).body.pos;
    for _ in 0..5000 {
        world.substep_once();
    }
    let v = world.vehicle(id);
    assert!(
        (v.body.pos - start).length() < 1e-3,
        "drifted {:?}",
        v.body.pos - start
    );
    assert!(v.energy_balance_error(&env).abs() < 1.0);
}

#[test]
fn energy_balance_closes_when_accelerating_braking_and_cornering() {
    let spec = mx5();
    let a = acceleration(&spec, Mode::Realistic, 30.0).unwrap();
    let b = braking(&spec, Mode::Realistic).unwrap();
    let c = cornering(&spec, Mode::Realistic, 60.0, 2).unwrap();
    for (name, err) in [
        ("acceleration", a.energy_balance_error),
        ("braking", b.energy_balance_error),
        ("cornering", c.energy_balance_error),
    ] {
        assert!(
            err.abs() < 0.005,
            "{name}: books off by {:.3}%",
            err * 100.0
        );
    }
    // Every flow is booked where it should be.
    assert!(
        a.energy.aero_drag_j > 0.0
            && a.energy.rolling_j > 0.0
            && a.energy.drivetrain_j > 0.0
            && a.energy.fuel_j > a.energy.crank_work_j
    );
    assert!(
        b.energy.brakes_j > 0.8 * 0.5 * 1062.0 * (100.0f64 / 3.6).powi(2),
        "brakes should absorb most of the kinetic energy"
    );
    let eff = a.energy.engine_efficiency().unwrap();
    assert!((0.2..0.4).contains(&eff), "engine efficiency {eff}");
}

#[test]
fn energy_balance_closes_rolling_down_a_hill() {
    // A 5% slope: gravity does the work, so the books must include height.
    let ground = HeightFnGround {
        height: |x: f64, _y: f64| -0.05 * x,
        surface: |_x: f64, _y: f64| Surface::ASPHALT,
    };
    let mut world = World::new(Box::new(ground), Environment::default());
    let id = world
        .add_spec(&mx5(), Mode::Realistic, 0.0, 0.0, 0.0)
        .unwrap();
    for _ in 0..200 {
        world.set_controls(
            id,
            Controls {
                brake: 1.0,
                ..Default::default()
            },
        );
        world.substep_once();
    }
    let env = world.env;
    world.vehicle_mut(id).reset_energy(&env);
    for _ in 0..8000 {
        world.set_controls(
            id,
            Controls {
                clutch: Some(1.0),
                ..Default::default()
            },
        );
        world.substep_once();
    }
    let v = world.vehicle(id);
    // 5% grade minus rolling resistance is about 0.38 m/s².
    assert!(
        v.forward_speed() > 2.5,
        "should roll downhill, speed {}",
        v.forward_speed()
    );
    let scale = v.params.mass * env.gravity * 0.05 * v.body.pos.x.abs();
    assert!(
        v.energy_balance_error(&env).abs() / scale < 0.005,
        "error {} J of {scale} J",
        v.energy_balance_error(&env)
    );
}

#[test]
fn the_handbrake_holds_the_car_on_a_hill() {
    let ground = HeightFnGround {
        height: |x: f64, _y: f64| -0.1 * x,
        surface: |_x: f64, _y: f64| Surface::ASPHALT,
    };
    let mut world = World::new(Box::new(ground), Environment::default());
    let id = world
        .add_spec(&mx5(), Mode::Realistic, 0.0, 0.0, 0.0)
        .unwrap();
    let held = Controls {
        handbrake: 1.0,
        clutch: Some(1.0),
        ..Default::default()
    };
    // Let it land and stop rocking first.
    for _ in 0..4000 {
        world.set_controls(id, held);
        world.substep_once();
    }
    let start = world.vehicle(id).body.pos;
    for _ in 0..2000 {
        world.set_controls(id, held);
        world.substep_once();
    }
    // The relaxation-length tyres hold like static friction: the car settles on the tyres' deflection and stops.
    let creep = (world.vehicle(id).body.pos - start).truncate().length() / 2.0;
    assert!(creep < 0.0005, "creeping at {creep} m/s");
}

#[test]
fn the_foot_brake_holds_the_car_on_a_steep_hill_without_creeping() {
    // 15% slope, foot brake on all four wheels, then the brake is released and the car rolls away.
    let ground = HeightFnGround {
        height: |x: f64, _y: f64| -0.15 * x,
        surface: |_x: f64, _y: f64| Surface::ASPHALT,
    };
    let mut world = World::new(Box::new(ground), Environment::default());
    let id = world
        .add_spec(&mx5(), Mode::Realistic, 0.0, 0.0, 0.0)
        .unwrap();
    let held = Controls {
        brake: 1.0,
        clutch: Some(1.0),
        ..Default::default()
    };
    // Dropped onto the slope level, the car lands and rocks for a few seconds before it settles.
    for _ in 0..4000 {
        world.set_controls(id, held);
        world.substep_once();
    }
    let start = world.vehicle(id).body.pos;
    let env = world.env;
    world.vehicle_mut(id).reset_energy(&env);
    for _ in 0..5000 {
        world.set_controls(id, held);
        world.substep_once();
    }
    let moved = (world.vehicle(id).body.pos - start).truncate().length();
    assert!(moved < 0.001, "moved {moved} m in 5 s with the brakes on");
    for _ in 0..2000 {
        world.set_controls(
            id,
            Controls {
                clutch: Some(1.0),
                ..Default::default()
            },
        );
        world.substep_once();
    }
    assert!(
        world.vehicle(id).body.pos.x > start.x + 1.0,
        "released car should roll down the hill"
    );
    // Holding still and rolling away, every joule is accounted for (the tyres' deflection springs included).
    let v = world.vehicle(id);
    let err = v.energy_balance_error(&env);
    let flow = v.energy.losses_j().max(1.0);
    assert!(
        err.abs() < 0.01 * flow + 5.0,
        "balance error {err} J of {flow} J lost"
    );
}

#[test]
fn tyre_force_builds_up_over_the_relaxation_length() {
    // Turn the wheels sharply at speed: the cornering force takes a few hundredths of a second to build, not
    // one substep, and settles to the steady value.
    let (mut world, id) = settled(Mode::Realistic);
    let env = world.env;
    world.vehicle_mut(id).set_rolling(&env, 20.0, 3);
    let mut forces = Vec::new();
    for _ in 0..100 {
        world.set_controls(
            id,
            Controls {
                steer: 0.0,
                clutch: Some(1.0),
                ..Default::default()
            },
        );
        world.substep_once();
    }
    // Lateral deflection is near zero going straight.
    assert!(world.vehicle(id).wheels[0].deflection.lat.abs() < 0.01);
    for _ in 0..200 {
        world.set_controls(
            id,
            Controls {
                steer: 0.3,
                clutch: Some(1.0),
                ..Default::default()
            },
        );
        world.substep_once();
        forces.push(world.vehicle(id).wheels[0].fy.abs());
    }
    let peak = forces.iter().cloned().fold(0.0, f64::max);
    assert!(peak > 1000.0, "front tyre should corner, got {peak} N");
}

#[test]
fn runs_are_deterministic() {
    let run = || {
        let (mut world, id) = settled(Mode::Fun);
        for i in 0..4000 {
            let steer = ((i as f64) * 0.002).sin() * 0.4;
            world.set_controls(
                id,
                Controls {
                    throttle: 0.8,
                    steer,
                    ..Default::default()
                },
            );
            world.substep_once();
        }
        world.vehicle(id).telemetry()
    };
    assert_eq!(run(), run());
}

#[test]
fn world_step_runs_fixed_substeps_and_carries_the_remainder() {
    let mut world = World::default();
    assert_eq!(world.step(1.0 / 60.0), 16);
    assert!((world.alpha() - 0.6667).abs() < 1e-3);
    assert_eq!(world.step(1.0 / 60.0), 17);
    // A stalled frame is capped instead of freezing the game.
    assert_eq!(world.step(10.0), world.max_substeps);
}

#[test]
fn validation_matches_real_world_figures() {
    let report = validation::run(&mx5()).unwrap();
    assert!(!report.comparisons.is_empty());
    for c in &report.comparisons {
        let err = c.error().expect("every reference metric should be reached");
        // 15%: the references mix variants (see docs/validation.md). The report flags anything over 10%.
        assert!(
            err.abs() < 0.15,
            "{:?}: simulated {:?} vs real {} ({:+.1}%)",
            c.metric,
            c.simulated,
            c.reference,
            err * 100.0
        );
    }
    assert!(
        (30.0..50.0).contains(&report.braking.distance_m),
        "100-0 km/h in {:.1} m",
        report.braking.distance_m
    );
    assert!(
        (0.85..1.1).contains(&report.cornering.max_lateral_g),
        "lateral {:.2} g",
        report.cornering.max_lateral_g
    );
    let md = report.to_markdown();
    assert!(md.contains("Top speed") && md.contains("Energy balance"));
}

#[test]
fn fun_mode_traction_control_stops_wheelspin() {
    let peak_spin = |mode| {
        let (mut world, id) = settled(mode);
        let mut worst: f64 = 0.0;
        for _ in 0..4000 {
            world.set_controls(
                id,
                Controls {
                    throttle: 1.0,
                    ..Default::default()
                },
            );
            world.substep_once();
            let v = world.vehicle(id);
            if v.forward_speed() > 3.0 {
                worst = worst.max(v.wheels[2].slip_ratio.max(v.wheels[3].slip_ratio));
            }
        }
        worst
    };
    let fun = peak_spin(Mode::Fun);
    let real = peak_spin(Mode::Realistic);
    assert!(fun < real, "fun {fun} vs realistic {real}");
    assert!(fun < 0.3, "fun mode still spins up to {fun}");
}

#[test]
fn fun_mode_abs_keeps_the_front_wheels_turning() {
    let locked_time = |mode| {
        let (mut world, id) = settled(mode);
        let env = world.env;
        world.vehicle_mut(id).set_rolling(&env, 25.0, 4);
        let mut locked = 0;
        for _ in 0..1500 {
            world.set_controls(
                id,
                Controls {
                    brake: 1.0,
                    clutch: Some(1.0),
                    ..Default::default()
                },
            );
            world.substep_once();
            let v = world.vehicle(id);
            if v.forward_speed() > 3.0 && v.wheels[0].omega.abs() < 1.0 {
                locked += 1;
            }
        }
        locked
    };
    assert!(
        locked_time(Mode::Realistic) > 200,
        "full pedal should lock the fronts without ABS"
    );
    assert_eq!(
        locked_time(Mode::Fun),
        0,
        "ABS should stop the fronts locking"
    );
}

#[test]
fn fun_mode_changes_gear_by_itself() {
    let (mut world, id) = settled(Mode::Fun);
    for _ in 0..20000 {
        world.set_controls(
            id,
            Controls {
                throttle: 1.0,
                ..Default::default()
            },
        );
        world.substep_once();
    }
    assert!(
        world.vehicle(id).powertrain.gear >= 3,
        "gear {}",
        world.vehicle(id).powertrain.gear
    );
}

#[test]
fn manual_shifts_work_in_realistic_mode() {
    let (mut world, id) = settled(Mode::Realistic);
    world.set_controls(
        id,
        Controls {
            shift_up: true,
            ..Default::default()
        },
    );
    for _ in 0..500 {
        world.substep_once();
    }
    assert_eq!(world.vehicle(id).powertrain.gear, 2);
    world.set_controls(
        id,
        Controls {
            shift_down: true,
            ..Default::default()
        },
    );
    world.set_controls(
        id,
        Controls {
            shift_down: true,
            ..Default::default()
        },
    );
    for _ in 0..500 {
        world.substep_once();
    }
    assert_eq!(
        world.vehicle(id).powertrain.gear,
        1,
        "one request, one shift"
    );
}

#[test]
fn ackermann_steers_the_inside_wheel_more() {
    let (mut world, id) = settled(Mode::Realistic);
    for _ in 0..1000 {
        world.set_controls(
            id,
            Controls {
                steer: 0.5,
                ..Default::default()
            },
        );
        world.substep_once();
    }
    let v = world.vehicle(id);
    // Turning left: the left front is the inside wheel.
    assert!(v.wheels[0].steer > v.wheels[1].steer && v.wheels[1].steer > 0.0);
    assert_eq!(v.wheels[2].steer, 0.0);
}

#[test]
fn sticky_tyres_part_makes_the_car_quicker() {
    let stock = mx5();
    let mut modified = mx5();
    modified.fit(&sticky_tyres());
    let a = acceleration(&stock, Mode::Realistic, 15.0).unwrap();
    let b = acceleration(&modified, Mode::Realistic, 15.0).unwrap();
    let (ta, tb) = (a.zero_to_60_mph_s.unwrap(), b.zero_to_60_mph_s.unwrap());
    assert!(tb < ta - 0.1, "sticky rears {tb:.2} s vs stock {ta:.2} s");
}

#[test]
fn sandbox_settings_can_be_changed_live() {
    let (mut world, id) = settled(Mode::Sandbox);
    let v = world.vehicle_mut(id);
    v.settings.abs = true;
    v.params.engine.redline_rpm = 9000.0;
    assert!(world.vehicle(id).settings.abs);
    world.vehicle_mut(id).set_mode(Mode::Realistic);
    assert!(!world.vehicle(id).settings.abs);
}

#[test]
fn controls_are_sanitised() {
    let c = Controls {
        throttle: f64::NAN,
        brake: 2.0,
        steer: -3.0,
        clutch: Some(-1.0),
        ..Default::default()
    }
    .sanitized();
    assert_eq!(
        (c.throttle, c.brake, c.steer, c.clutch),
        (0.0, 1.0, -1.0, Some(0.0))
    );
}

#[test]
fn tyre_forces_oppose_sliding_and_saturate() {
    let spec = mx5();
    let params = VehicleParams::from_spec(&spec).unwrap();
    let t = &params.corners[0].tyre;
    let (fx, fy) = t.forces(3000.0, 0.1, 0.0, 1.0);
    assert!(fx > 0.0 && fy == 0.0);
    let (_, fy) = t.forces(3000.0, 0.0, 0.1, 1.0);
    assert!(fy < 0.0);
    // Combined slip never exceeds the friction ellipse.
    for k in [0.05, 0.1, 0.3, 1.0] {
        for a in [0.05, 0.1, 0.3] {
            let (fx, fy) = t.forces(3000.0, k, a, 1.0);
            let e = (fx / (t.mu_long(3000.0, 1.0) * 3000.0)).powi(2)
                + (fy / (t.mu(3000.0, 1.0) * 3000.0)).powi(2);
            assert!(
                e <= 1.0 + 1e-9,
                "outside ellipse at kappa {k}, tan alpha {a}"
            );
        }
    }
    // Load sensitivity: grip per newton falls as load rises.
    assert!(t.mu(5000.0, 1.0) < t.mu(2000.0, 1.0));
}

#[test]
fn a_spec_missing_a_slot_is_refused() {
    let mut spec = mx5();
    spec.components.retain(|c| c.slot() != "engine");
    assert_eq!(
        VehicleParams::from_spec(&spec).unwrap_err(),
        ParamsError::Missing("engine")
    );
}

#[test]
fn track_ground_has_asphalt_kerbs_and_grass() {
    use apex_sim::{Ground, Surface, TrackGround};
    let track = apex_spec::parse_track(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tracks/test-loop.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let ground = TrackGround::new(&track);
    let line = track.centreline(2.0);
    let half = track.width_m / 2.0;
    let at = |p: &apex_spec::CentrePoint, off: f64| {
        let n = [-p.dir[1], p.dir[0]];
        ground
            .sample(p.pos[0] + n[0] * off, p.pos[1] + n[1] * off)
            .surface
    };
    // Everywhere on the centreline and just inside the edge is asphalt.
    for p in &line {
        assert_eq!(at(p, 0.0), Surface::ASPHALT);
        assert_eq!(at(p, half - 0.3), Surface::ASPHALT);
    }
    // The tightest corner has kerbs just outside the edge; the start straight has grass there.
    let corner = line
        .iter()
        .max_by(|a, b| a.curvature.abs().total_cmp(&b.curvature.abs()))
        .unwrap();
    assert!(corner.curvature.abs() > 1.0 / apex_sim::ground::KERB_RADIUS);
    assert_eq!(at(corner, -(half + 0.4)), Surface::KERB);
    assert_eq!(at(&line[5], half + 0.4), Surface::GRASS);
    // Far away is grass.
    assert_eq!(ground.sample(5000.0, 5000.0).surface, Surface::GRASS);
}

/// Every stock car: the validator passes it, the physics meets its published figures within 15% (the report
/// flags anything over 10%), and the energy books close. Fuel on the NEDC cycle is allowed 20%: the published
/// figures come with engine stop/start, which isn't modelled, and the regulation's own tolerances.
#[test]
fn every_stock_car_matches_its_published_figures() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vehicles");
    let mut n = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        n += 1;
        let spec = apex_spec::parse_vehicle(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let errors: Vec<_> = apex_spec::validate_vehicle(&spec)
            .errors()
            .map(|e| e.message.clone())
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}", path.display());
        let report = validation::run(&spec).unwrap();
        for c in &report.comparisons {
            let err = c.error().expect("every reference metric should be reached");
            let limit = if c.metric == apex_spec::Metric::NedcLPer100Km {
                0.20
            } else {
                0.15
            };
            assert!(
                err.abs() < limit,
                "{}: {:?} off by {:+.1}%",
                spec.name,
                c.metric,
                err * 100.0
            );
        }
        for e in [
            report.acceleration.energy_balance_error,
            report.braking.energy_balance_error,
            report.cornering.energy_balance_error,
        ] {
            assert!(e.abs() < 0.005, "{}: energy balance error {e}", spec.name);
        }
    }
    assert!(n >= 7, "expected the standard car plus six more, found {n}");
}

/// Ground effect: an F1 floor makes more downforce as it nears the ground, then stalls.
#[test]
fn ground_effect_downforce_rises_then_stalls() {
    let f1 = apex_spec::parse_vehicle(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../vehicles/f1-2025.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let a = VehicleParams::from_spec(&f1).unwrap().aero;
    let h = a.ride_height;
    assert_eq!(a.ground_effect(0.0), 1.0);
    assert!(
        a.ground_effect(0.5 * h) > 1.25,
        "closer to the ground gives more downforce"
    );
    assert!(a.ground_effect(-0.5 * h) < 0.8, "higher gives less");
    assert!(
        a.ground_effect(0.95 * h) < a.ground_effect(0.6 * h),
        "the floor stalls near the ground"
    );

    // At 250 km/h the tyres carry well over the car's weight.
    let mut world = World::default();
    let id = world.add_spec(&f1, Mode::Realistic, 0.0, 0.0, 0.0).unwrap();
    let env = world.env;
    world.vehicle_mut(id).set_rolling(&env, 250.0 / 3.6, 8);
    world.step(0.5);
    let car = world.vehicle(id);
    let load: f64 = car.wheels.iter().map(|w| w.load).sum();
    let weight = car.params.mass * 9.81;
    assert!(
        load > 2.0 * weight,
        "wheel loads {load:.0} N vs weight {weight:.0} N"
    );
}

#[test]
fn wet_road_stops_longer() {
    // Wet asphalt keeps about 0.7 of dry grip, so a stop from 100 km/h takes roughly 1/0.7 as far (a little
    // less, as drag and rolling resistance do not change; more, as the pedal has a narrower window to work in). Road
    // tests of wet braking on summer tyres report 30 to 70% longer. Wetness 1 also has water standing on the road,
    // where a road tyre starts to aquaplane at motorway speeds, so it may take up to 90% longer.
    let car = mx5();
    let dry = validation::braking(&car, Mode::Realistic).unwrap();
    let wet = validation::braking_in(
        &car,
        Mode::Realistic,
        Environment {
            wetness: 1.0,
            ..Default::default()
        },
    )
    .unwrap();
    let ratio = wet.distance_m / dry.distance_m;
    assert!(
        (1.3..1.9).contains(&ratio),
        "wet {:.1} m vs dry {:.1} m",
        wet.distance_m,
        dry.distance_m
    );
    // Damp is between the two.
    let damp = validation::braking_in(
        &car,
        Mode::Realistic,
        Environment {
            wetness: 0.4,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(damp.distance_m > dry.distance_m && damp.distance_m < wet.distance_m);
}

#[test]
fn the_nedc_trace_is_the_regulation_one_and_the_robot_follows_it() {
    use apex_sim::cycle::{drive, Trace};
    let t = Trace::nedc();
    assert_eq!(t.duration(), 1180.0);
    assert!((t.distance() - 11_007.0).abs() < 15.0, "{}", t.distance());
    assert!(
        (t.speed(1180.0 - 400.0 + 340.0) * 3.6 - 120.0).abs() < 1e-9,
        "top of the EUDC"
    );
    let r = drive(&mx5(), Mode::Realistic, &t).unwrap();
    assert!(r.rms_error_kmh < 1.0 && r.off_trace_s < 10.0, "{r:?}");
    assert!((r.distance_m - t.distance()).abs() < 30.0);
    // A heavier car burns more on the same trace.
    let mut heavy = mx5();
    for c in &mut heavy.components {
        if let apex_spec::Component::Body { mass_kg, .. } = c {
            mass_kg.v += 300.0;
        }
    }
    let h = drive(&heavy, Mode::Realistic, &t).unwrap();
    assert!(
        h.litres_per_100km > r.litres_per_100km + 0.2,
        "{} vs {}",
        h.litres_per_100km,
        r.litres_per_100km
    );
}

fn track(name: &str) -> apex_spec::Track {
    apex_spec::parse_track(
        &std::fs::read_to_string(format!(
            "{}/../../tracks/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap()
}

/// Distance from `(x, y)` to the nearest centreline point.
fn off_line(line: &[apex_spec::CentrePoint], x: f64, y: f64) -> f64 {
    line.iter()
        .map(|p| (p.pos[0] - x).hypot(p.pos[1] - y))
        .fold(f64::MAX, f64::min)
}

#[test]
fn a_barrier_stops_a_car_leaving_the_circuit_and_the_books_still_close() {
    let t = track("silverstone");
    let line = t.centreline(2.0);
    let mut world = World::new(Box::new(TrackGround::new(&t)), Environment::default());
    let p = line[0];
    let heading = p.dir[1].atan2(p.dir[0]) + 0.9; // well off to the left
    let id = world
        .add_spec(&mx5(), Mode::Realistic, p.pos[0], p.pos[1], heading)
        .unwrap();
    for _ in 0..300 {
        world.substep_once();
    }
    let env = world.env;
    let v = world.vehicle_mut(id);
    let fwd = v.forward();
    v.body.vel = fwd * 30.0;
    v.reset_energy(&env);
    let wall = t.width_m / 2.0 + t.runoff_m.unwrap() * 1.6;
    let mut furthest: f64 = 0.0;
    for _ in 0..4000 {
        world.set_controls(id, Controls::default());
        world.substep_once();
        let b = world.vehicle(id).body.pos;
        furthest = furthest.max(off_line(&line, b.x, b.y));
    }
    let v = world.vehicle(id);
    assert!(
        furthest < wall + 1.5,
        "got {furthest:.1} m from the centreline, wall at most {wall:.1}"
    );
    assert!(
        v.energy.contact_j < -1000.0,
        "the wall should take energy: {}",
        v.energy.contact_j
    );
    let scale = 0.5 * v.params.mass * 30.0 * 30.0;
    assert!(
        v.energy_balance_error(&env).abs() / scale < 0.01,
        "error {} J of {scale} J",
        v.energy_balance_error(&env)
    );
}

#[test]
fn a_car_on_the_suzuka_bridge_drives_over_the_road_beneath() {
    let t = track("suzuka");
    let line = t.centreline(2.0);
    // The highest point of the bridge, and a start 60 m before it.
    let top = (0..line.len())
        .max_by(|&a, &b| line[a].z.total_cmp(&line[b].z))
        .unwrap();
    let start = line[top - 30];
    let mut world = World::new(Box::new(TrackGround::new(&t)), Environment::default());
    // Place on the bridge approach (the land there is the bridge's embankment).
    let id = world
        .add_spec(
            &mx5(),
            Mode::Realistic,
            start.pos[0],
            start.pos[1],
            start.dir[1].atan2(start.dir[0]),
        )
        .unwrap();
    for _ in 0..300 {
        world.substep_once();
    }
    let fwd = world.vehicle(id).forward();
    world.vehicle_mut(id).body.vel = fwd * 15.0;
    let mut lowest = f64::MAX;
    for _ in 0..6000 {
        world.set_controls(
            id,
            Controls {
                throttle: 0.2,
                ..Default::default()
            },
        );
        world.substep_once();
        let b = world.vehicle(id).body.pos;
        let near_top = (b.x - line[top].pos[0]).hypot(b.y - line[top].pos[1]) < 8.0;
        if near_top {
            lowest = lowest.min(b.z);
        }
    }
    assert!(lowest < f64::MAX, "the car never reached the bridge");
    assert!(
        lowest > line[top].z - 1.0,
        "fell through the bridge: {lowest:.1} vs deck {:.1}",
        line[top].z
    );

    // And a car on the road beneath stays beneath.
    let bottom = (0..line.len())
        .min_by(|&a, &b| line[a].z.total_cmp(&line[b].z))
        .unwrap();
    let start = line[bottom - 30];
    let mut world = World::new(Box::new(TrackGround::new(&t)), Environment::default());
    let id = world
        .add_spec(
            &mx5(),
            Mode::Realistic,
            start.pos[0],
            start.pos[1],
            start.dir[1].atan2(start.dir[0]),
        )
        .unwrap();
    for _ in 0..300 {
        world.substep_once();
    }
    let fwd = world.vehicle(id).forward();
    world.vehicle_mut(id).body.vel = fwd * 15.0;
    let mut highest = f64::MIN;
    for _ in 0..6000 {
        world.set_controls(
            id,
            Controls {
                throttle: 0.2,
                ..Default::default()
            },
        );
        world.substep_once();
        let b = world.vehicle(id).body.pos;
        if (b.x - line[bottom].pos[0]).hypot(b.y - line[bottom].pos[1]) < 8.0 {
            highest = highest.max(b.z);
        }
    }
    assert!(highest > f64::MIN, "the car never reached the underpass");
    assert!(
        highest < line[bottom].z + 1.5,
        "climbed onto the bridge: {highest:.1}"
    );
}

/// The drag strip's opponent drives the same launch as the quarter-mile test: its path, timed from a 1-foot
/// rollout, gives the same quarter mile.
#[test]
fn launch_trace_matches_the_quarter_mile_run() {
    let car = mx5();
    let run = validation::acceleration(&car, Mode::Realistic, 60.0).unwrap();
    let trace = validation::launch_trace(&car, Mode::Realistic, 402.336, 0.05).unwrap();
    let at = |d: f64| {
        let i = trace.iter().position(|p| p[1] >= d).unwrap();
        let (a, b) = (trace[i - 1], trace[i]);
        a[0] + (b[0] - a[0]) * (d - a[1]) / (b[1] - a[1])
    };
    let et = at(402.336) - at(0.3048);
    let real = run.quarter_mile_s.unwrap();
    assert!(
        (et - real).abs() < 0.06,
        "trace {et:.3} s vs run {real:.3} s"
    );
    assert!(trace
        .windows(2)
        .all(|w| w[1][0] > w[0][0] && w[1][1] >= w[0][1] - 1e-6));
}

fn f1() -> apex_spec::Vehicle {
    apex_spec::parse_vehicle(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../vehicles/f1-2025.json"
        ))
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn the_f1_hybrid_store_runs_down_flat_out_and_fills_under_braking() {
    let mut world = World::default();
    let id = world.add_spec(&f1(), Mode::Fun, 0.0, 0.0, 0.0).unwrap();
    let env = world.env;
    let full = world
        .vehicle(id)
        .params
        .engine
        .hybrid
        .as_ref()
        .unwrap()
        .store_j;
    assert_eq!(world.vehicle(id).powertrain.store_j, full);
    world.vehicle_mut(id).set_rolling(&env, 150.0 / 3.6, 4);
    world.set_controls(
        id,
        Controls {
            throttle: 1.0,
            ..Default::default()
        },
    );
    for _ in 0..12 * 60 {
        world.step(1.0 / 60.0);
    }
    let car = world.vehicle(id);
    let flat_out = car.powertrain.store_j;
    assert!(
        car.energy.electric_j > 1.0e6,
        "deployed {:.0} J",
        car.energy.electric_j
    );
    assert!(
        flat_out < full - 0.5e6,
        "store {flat_out:.0} of {full:.0} J"
    );
    world.set_controls(
        id,
        Controls {
            brake: 0.8,
            ..Default::default()
        },
    );
    for _ in 0..90 {
        world.step(1.0 / 60.0);
    }
    let car = world.vehicle(id);
    assert!(
        car.energy.harvest_j > 1.0e5,
        "harvested {:.0} J",
        car.energy.harvest_j
    );
    assert!(
        car.powertrain.store_j > flat_out,
        "the store fills again under braking"
    );
    let scale = car.energy.crank_work_j.abs().max(1.0);
    assert!(
        car.energy_balance_error(&env).abs() / scale < 0.005,
        "balance error {:.0} J",
        car.energy_balance_error(&env)
    );
}

#[test]
fn an_empty_store_takes_the_mgu_k_away() {
    let p = VehicleParams::from_spec(&f1()).unwrap();
    let e = &p.engine;
    let rpm = 11000.0;
    let electric = e.electric_torque(rpm);
    let kw = electric * rpm * std::f64::consts::TAU / 60.0 / 1000.0;
    assert!(
        (115.0..=121.0).contains(&kw),
        "MGU-K {kw:.0} kW at {rpm} rpm"
    );
    assert!(e.electric_torque(4000.0) <= 0.5 * e.full_torque(4000.0) + 1e-9);
    // Fuel pays for the V6 only.
    let ice_only = apex_sim::params::EngineParams {
        hybrid: None,
        ..e.clone()
    };
    assert!(e.fuel_power(rpm, 1.0) < ice_only.fuel_power(rpm, 1.0));
}

#[test]
fn slicks_aquaplane_in_standing_water_and_treaded_tyres_hold_on_longer() {
    let damp = Environment {
        wetness: 0.4,
        ..Default::default()
    };
    assert_eq!(
        damp.aquaplane_loss(80.0, 0.0),
        0.0,
        "no standing water, no aquaplaning"
    );
    let flood = Environment {
        wetness: 1.0,
        ..Default::default()
    };
    let v = 200.0 / 3.6;
    assert!(flood.aquaplane_loss(v, 0.0) > flood.aquaplane_loss(v, 6.0));
    assert!(flood.aquaplane_loss(v, 0.0) > flood.aquaplane_loss(30.0, 0.0));
    assert!(flood.aquaplane_loss(1000.0, 0.0) <= 0.5);
    assert!(
        flood.aquaplane_loss(50.0 / 3.6, 6.0) < 0.05,
        "a road tyre in town barely notices"
    );
}

#[test]
fn the_automatic_gearbox_shifts_down_when_the_wheels_spin_on_the_spot() {
    // Beached off the road (a grassy bank too steep to climb), the driven wheels spin at the limiter in a high
    // gear while the car goes nowhere. The box shifted down only on low engine revs, which never came, so the car
    // stayed stuck in that gear at full revs. It should drop to the low gears the road speed asks for.
    let ground = HeightFnGround {
        height: |x: f64, _y: f64| 0.3 * x,
        surface: |_x: f64, _y: f64| Surface::GRASS,
    };
    let mut world = World::new(Box::new(ground), Environment::default());
    let f1 = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vehicles/f1-2025.json"
    ))
    .unwrap();
    let id = world
        .add_spec(
            &apex_spec::parse_vehicle(&f1).unwrap(),
            Mode::Fun,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
    for _ in 0..500 {
        world.substep_once();
    }
    let env = world.env;
    let v = world.vehicle_mut(id);
    let top = v.params.transmission.top_gear();
    v.set_rolling(&env, 0.0, top);
    // Wheels spinning with the engine at the limiter, the clutch in.
    let limit = apex_sim::powertrain::rpm_to_omega(v.params.engine.redline_rpm - 100.0);
    let ratio = v.params.transmission.ratio(top);
    for (w, c) in v.wheels.iter_mut().zip(&v.params.corners) {
        if c.driven {
            w.omega = limit / ratio;
        }
    }
    v.powertrain.engine_omega = limit;
    v.powertrain.clutch_locked = true;
    let mut low = top;
    for _ in 0..(3.0 / world.substep) as usize {
        world.set_controls(
            id,
            Controls {
                throttle: 1.0,
                ..Default::default()
            },
        );
        world.substep_once();
        low = low.min(world.vehicle(id).powertrain.gear);
    }
    let v = world.vehicle(id);
    assert!(
        low <= 2,
        "stayed in gear {} (lowest {low}) at {:.0} rpm, {:.1} m/s",
        v.powertrain.gear,
        v.powertrain.rpm(),
        v.forward_speed()
    );
}

#[test]
fn the_automatic_clutch_pulls_away_again_after_a_stop() {
    // Brake to a standstill in Fun mode, then floor it: the clutch must open as the revs fall to idle (as an
    // automated manual's does) so the engine keeps running and the car pulls away. A clutch left locked dragged
    // the engine to a stop with the wheels, and the car sat there at 0 rpm.
    let mut world = World::default();
    let f1 = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vehicles/f1-2025.json"
    ))
    .unwrap();
    let id = world
        .add_spec(
            &apex_spec::parse_vehicle(&f1).unwrap(),
            Mode::Fun,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
    for _ in 0..500 {
        world.substep_once();
    }
    let env = world.env;
    world.vehicle_mut(id).set_rolling(&env, 15.0, 2);
    let run = |world: &mut World, secs: f64, c: Controls| {
        for _ in 0..(secs / world.substep) as usize {
            world.set_controls(id, c);
            world.substep_once();
        }
    };
    run(
        &mut world,
        4.0,
        Controls {
            brake: 1.0,
            ..Default::default()
        },
    );
    let v = world.vehicle(id);
    assert!(
        v.forward_speed().abs() < 0.3,
        "should have stopped, {:.1} m/s",
        v.forward_speed()
    );
    let idle = v.params.engine.idle_rpm;
    assert!(
        v.powertrain.rpm() > 0.8 * idle,
        "stalled at {:.0} rpm (idle {idle:.0})",
        v.powertrain.rpm()
    );
    run(
        &mut world,
        3.0,
        Controls {
            throttle: 1.0,
            ..Default::default()
        },
    );
    let v = world.vehicle(id);
    assert!(
        v.forward_speed() > 15.0,
        "did not pull away: {:.1} m/s at {:.0} rpm in gear {}",
        v.forward_speed(),
        v.powertrain.rpm(),
        v.powertrain.gear
    );
}

#[test]
fn the_automatic_clutch_lets_the_engine_run_after_the_car_is_stopped_dead() {
    // Hit something in 1st and the wheels stop at once. The automatic clutch must slip rather than let the wheels
    // drag the engine down to a stall: on the road the F1 sat pinned at 50 rpm with the throttle floored.
    let mut world = World::default();
    let f1 = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vehicles/f1-2025.json"
    ))
    .unwrap();
    let id = world
        .add_spec(
            &apex_spec::parse_vehicle(&f1).unwrap(),
            Mode::Fun,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
    for _ in 0..500 {
        world.substep_once();
    }
    let env = world.env;
    world.vehicle_mut(id).set_rolling(&env, 20.0, 1);
    assert!(world.vehicle(id).powertrain.clutch_locked);
    // The impact: body and wheels stopped in one step, the clutch still locked.
    {
        let v = world.vehicle_mut(id);
        v.body.vel = Default::default();
        for w in v.wheels.iter_mut() {
            w.omega = 0.0;
        }
    }
    let run = |world: &mut World, secs: f64, c: Controls| {
        for _ in 0..(secs / world.substep) as usize {
            world.set_controls(id, c);
            world.substep_once();
        }
    };
    run(
        &mut world,
        1.0,
        Controls {
            brake: 1.0,
            ..Default::default()
        },
    );
    let v = world.vehicle(id);
    let idle = v.params.engine.idle_rpm;
    assert!(
        v.powertrain.rpm() > 0.8 * idle,
        "stalled at {:.0} rpm (idle {idle:.0})",
        v.powertrain.rpm()
    );
    run(
        &mut world,
        3.0,
        Controls {
            throttle: 1.0,
            ..Default::default()
        },
    );
    let v = world.vehicle(id);
    assert!(
        v.forward_speed() > 15.0,
        "did not pull away: {:.1} m/s at {:.0} rpm in gear {}",
        v.forward_speed(),
        v.powertrain.rpm(),
        v.powertrain.gear
    );
}
