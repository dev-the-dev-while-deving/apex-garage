//! Races against computer drivers, driven natively.

use apex_sim::{Controls, Mode};
use apex_web_sim::race::{Format, RaceConfig};
use apex_web_sim::{Session, MX5, TEST_LOOP};

fn session(mode: Mode) -> Session {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let track = apex_spec::parse_track(TEST_LOOP).unwrap();
    Session::new(spec, &track, mode).unwrap()
}

/// Run until `done` or `limit` seconds, with the player's controls from `drive`.
fn run(
    s: &mut Session,
    limit: f64,
    mut drive: impl FnMut(&Session) -> Controls,
    done: impl Fn(&Session) -> bool,
) {
    let dt = 1.0 / 60.0;
    let mut t = 0.0;
    while t < limit && !done(s) {
        let c = drive(s);
        s.set_controls(c);
        s.step(dt);
        t += dt;
    }
}

#[test]
fn a_sprint_runs_from_the_grid_to_the_flag() {
    let mut s = session(Mode::Fun);
    let learned = s
        .start_race(RaceConfig {
            format: Format::Sprint,
            laps: 2,
            opponents: 5,
            difficulty: 0.6,
            ..Default::default()
        })
        .unwrap();
    assert!(!learned.limit.is_empty());
    assert!(
        learned.fuel_per_lap > 0.05,
        "fuel a lap {}",
        learned.fuel_per_lap
    );
    // On the grid: held, at the back.
    let st = s.race_state();
    assert_eq!(st[0], 1.0);
    assert_eq!(st[2], 6.0, "starts last of six");
    assert_eq!(st[39], 5.0, "five other cars drawn");
    // The player stays parked; the field races.
    run(
        &mut s,
        200.0,
        |_| Controls {
            brake: 1.0,
            ..Default::default()
        },
        |s| {
            let r = s.race().unwrap();
            r.rivals.iter().all(|e| e.finish.is_some())
        },
    );
    let r = s.race().unwrap();
    assert!(
        r.rivals.iter().all(|e| e.finish.is_some()),
        "every computer driver finished: {}",
        s.race_json()
    );
    let json: serde_json::Value = serde_json::from_str(&s.race_json()).unwrap();
    let cars = json["cars"].as_array().unwrap();
    assert_eq!(cars.len(), 6);
    // Finishers first, in finish order, the parked player last.
    let times: Vec<f64> = cars.iter().filter_map(|c| c["finish"].as_f64()).collect();
    assert_eq!(times.len(), 5);
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
    assert_eq!(cars[5]["player"], true);
    // Two laps of about a minute each, from a standing start.
    assert!(times[0] > 90.0 && times[0] < 180.0, "winner {}", times[0]);
    // The parked player sits on the racing line at the back of the grid, where the field comes past twice: they
    // go round it rather than queueing behind it, so the field stays close.
    assert!(times[4] < times[0] * 1.2, "{times:?}");
}

#[test]
fn elimination_takes_out_the_last_car_each_lap() {
    let mut s = session(Mode::Fun);
    s.start_race(RaceConfig {
        format: Format::Elimination,
        opponents: 3,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(s.race().unwrap().laps, 3, "four cars: three laps");
    // The parked player is last when the leader starts lap 2.
    run(
        &mut s,
        150.0,
        |_| Controls {
            brake: 1.0,
            ..Default::default()
        },
        |s| s.race().unwrap().player_out.is_some(),
    );
    let st = s.race_state();
    assert_eq!(st[0], 3.0, "the player's race is over");
    assert_eq!(st[3], 3.0, "three cars left");
}

#[test]
fn drifting_scores_and_a_time_trial_has_no_field() {
    let mut s = session(Mode::Realistic);
    s.start_race(RaceConfig {
        format: Format::Drift,
        opponents: 5,
        laps: 1,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(s.race_state()[39], 0.0, "drift events are solo");
    // Up to 58 km/h in first, then a handbrake flick and full throttle: the rear steps out.
    let (mut t, mut best) = (0.0, 0.0f32);
    while t < 13.0 {
        let c = if t < 9.0 {
            Controls {
                throttle: 0.8,
                ..Default::default()
            }
        } else if t < 9.4 {
            Controls {
                throttle: 1.0,
                steer: 0.8,
                handbrake: 1.0,
                ..Default::default()
            }
        } else {
            Controls {
                throttle: 1.0,
                steer: -0.3,
                ..Default::default()
            }
        };
        s.set_controls(c);
        s.step(1.0 / 60.0);
        t += 1.0 / 60.0;
        best = best.max(s.race_state()[8]);
    }
    assert!(best > 50.0, "best chain {best}");
    let mut tt = session(Mode::Fun);
    tt.start_race(RaceConfig {
        format: Format::TimeTrial,
        opponents: 5,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(tt.race_state()[39], 0.0);
}

#[test]
fn endurance_cars_run_on_limited_fuel_and_stop_for_more() {
    let mut s = session(Mode::Fun);
    s.start_race(RaceConfig {
        format: Format::Endurance,
        opponents: 2,
        laps: 4,
        difficulty: 0.8,
        ..Default::default()
    })
    .unwrap();
    let st = s.race_state();
    assert!(st[11] > 0.0, "a tank of fuel");
    assert!(st[11] < st[12] * 4.0, "not enough for the whole race");
    run(
        &mut s,
        360.0,
        |_| Controls {
            brake: 1.0,
            ..Default::default()
        },
        |s| s.race().unwrap().rivals.iter().all(|e| e.finish.is_some()),
    );
    let r = s.race().unwrap();
    assert!(
        r.rivals.iter().all(|e| e.finish.is_some()),
        "everyone finished"
    );
    assert!(
        r.rivals.iter().all(|e| e.stops >= 1),
        "everyone stopped: {:?}",
        r.rivals.iter().map(|e| e.stops).collect::<Vec<_>>()
    );
}

#[test]
fn the_field_races_a_wet_track_slower_and_stays_on_it() {
    let winner = |wet: f64| {
        let mut s = session(Mode::Realistic);
        s.set_wetness(wet);
        s.start_race(RaceConfig {
            format: Format::Sprint,
            laps: 2,
            opponents: 1,
            difficulty: 1.0,
            ..Default::default()
        })
        .unwrap();
        run(
            &mut s,
            300.0,
            |_| Controls {
                brake: 1.0,
                ..Default::default()
            },
            |s| s.race().unwrap().rivals.iter().all(|e| e.finish.is_some()),
        );
        let r = s.race().unwrap();
        let times: Vec<f64> = r.rivals.iter().filter_map(|e| e.finish).collect();
        assert_eq!(times.len(), 1, "the driver finished (wetness {wet})");
        times.iter().cloned().fold(f64::INFINITY, f64::min)
    };
    let (dry, wet) = (winner(0.0), winner(1.0));
    // Fully wet costs the computer driver about a third: lap 2 runs about 30% slower than dry, and lap 1 can hold
    // one trip off the road and back. (The bound was 1.35 while drivers in the dry still queued behind the
    // parked player car, which made the dry time slower than it should have been.)
    assert!(
        wet > dry * 1.05 && wet < dry * 1.45,
        "wet {wet:.1} s, dry {dry:.1} s"
    );
}
