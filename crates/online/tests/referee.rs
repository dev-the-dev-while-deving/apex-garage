//! The referee replays a player's packed inputs and must reach exactly what the player's own session reached.

use apex_online::Referee;
use apex_web_sim::online::{pack, unpack};
use apex_web_sim::TEST_LOOP;

#[path = "common/robot.rs"]
mod robot;
use robot::drive;

#[test]
fn inputs_pack_and_unpack() {
    let c = unpack(pack(0.5, 1.0, -1.0, 1.0, true, false, false));
    assert!((c.throttle - 128.0 / 255.0).abs() < 1e-9);
    assert_eq!(c.brake, 1.0);
    assert_eq!(c.steer, -1.0);
    assert_eq!(c.handbrake, 1.0);
    assert!(c.shift_up && !c.shift_down && c.clutch.is_none());
    assert_eq!(
        unpack(pack(0.0, 0.0, 0.0, 0.0, false, false, false)).steer,
        0.0
    );
    // Any number is safe.
    let c = unpack(u32::MAX);
    assert!((-1.0..=1.0).contains(&c.steer));
}

#[test]
fn the_referee_replays_a_race_exactly() {
    let (inputs, own_laps) = drive(2);
    assert_eq!(own_laps.len(), 2);
    let mut r = Referee::new("", "fun", 2).unwrap();
    r.join(1, "robot", "").unwrap();
    r.join(2, "idle", "").unwrap();
    r.start().unwrap();
    let mut laps = Vec::new();
    // Sent in batches of 10 ticks, as the browser does.
    for (k, chunk) in inputs.chunks(10).enumerate() {
        laps.extend(r.inputs(1, (k * 10) as u32, chunk, u32::MAX).unwrap().laps);
    }
    assert_eq!(laps.len(), 2);
    for (l, own) in laps.iter().zip(&own_laps) {
        assert_eq!(
            l.time,
            own.abs(),
            "the server's lap time matches the player's exactly"
        );
    }
    assert!(laps[1].finished);
    assert!(!r.all_finished(), "player 2 is still on the line");
    let mut r2 = Referee::new("", "fun", 2).unwrap();
    r2.join(1, "robot", "").unwrap();
    r2.join(2, "idle", "").unwrap();
    r2.start().unwrap();
    r2.inputs(1, 0, &inputs[..1000], u32::MAX).unwrap();
    r2.inputs(2, 0, &[0; 1000], u32::MAX).unwrap();
    assert_eq!(
        r2.standings()[0]["id"],
        1,
        "ten seconds in, the driving car leads the parked one"
    );
    let st = r.standings();
    assert_eq!(st[0]["id"], 1);
    assert!(st[0]["finish"].as_f64().unwrap() > 0.0);
    assert_eq!(st[1]["finish"], serde_json::Value::Null);
    // 13 numbers per started car.
    assert_eq!(r.snapshot().len(), 26);
}

#[test]
fn out_of_order_or_too_fast_inputs_are_refused() {
    let mut r = Referee::new("", "realistic", 3).unwrap();
    r.join(1, "a", "").unwrap();
    assert!(r.inputs(1, 0, &[0], 100).is_err(), "not started");
    r.start().unwrap();
    assert!(r.inputs(1, 0, &[0; 10], 100).is_ok());
    assert!(r
        .inputs(1, 5, &[0; 10], 100)
        .unwrap_err()
        .contains("expected tick 10"));
    assert!(r
        .inputs(1, 10, &[0; 200], 100)
        .unwrap_err()
        .contains("race clock"));
    assert!(r.inputs(9, 0, &[0], 100).is_err(), "unknown player");
}

#[test]
fn broken_cars_and_tracks_are_refused() {
    let mut r = Referee::new("", "fun", 3).unwrap();
    assert!(r.join(1, "x", "{not json").is_err());
    assert!(Referee::new(r#"{"format":"apex-track/0.1","id":"x","name":"x","width_m":11,"control_points":[[0,0],[1,0],[1,1],[0,1]]}"#, "fun", 3).is_err());
    for i in 0..8 {
        r.join(i, "p", "").unwrap();
    }
    assert!(r.join(99, "p", "").unwrap_err().contains("full"));
}

#[test]
fn oversized_tracks_are_refused_by_referee() {
    let alternating: Vec<[f64; 2]> = (0..20)
        .map(|i| {
            if i % 2 == 0 {
                [-20_000.0, -20_000.0]
            } else {
                [20_000.0, 20_000.0]
            }
        })
        .collect();
    let long_json = serde_json::json!({
        "format": apex_spec::TRACK_FORMAT,
        "id": "oversized",
        "name": "Oversized",
        "width_m": 12.0,
        "control_points": alternating,
    })
    .to_string();
    let err = Referee::new(&long_json, "fun", 3)
        .err()
        .expect("oversized chord track should be refused");
    assert!(err.contains("longer than 50 km"), "{err}");
    assert!(apex_web_sim::load_track(&long_json).is_err());

    let too_many: Vec<[f64; 2]> = (0..=apex_spec::MAX_CONTROL_POINTS)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / (apex_spec::MAX_CONTROL_POINTS + 1) as f64;
            [500.0 * a.cos(), 500.0 * a.sin()]
        })
        .collect();
    let many_json = serde_json::json!({
        "format": apex_spec::TRACK_FORMAT,
        "id": "many-points",
        "name": "Many Points",
        "width_m": 12.0,
        "control_points": too_many,
    })
    .to_string();
    let err = Referee::new(&many_json, "fun", 3)
        .err()
        .expect("track with too many control points should be refused");
    assert!(
        err.contains(&apex_spec::MAX_CONTROL_POINTS.to_string()),
        "{err}"
    );
    assert!(apex_web_sim::load_track(&many_json).is_err());
}

#[test]
fn track_keys_follow_the_layout() {
    let a = apex_online::track_key("").unwrap();
    assert_eq!(a, apex_online::track_key(TEST_LOOP).unwrap());
    let mut t: serde_json::Value = serde_json::from_str(TEST_LOOP).unwrap();
    t["name"] = "Renamed".into();
    assert_eq!(
        a,
        apex_online::track_key(&t.to_string()).unwrap(),
        "the name doesn't matter"
    );
    t["width_m"] = 12.0.into();
    assert_ne!(a, apex_online::track_key(&t.to_string()).unwrap());
}

/// Two cars side by side on the grid; the one on the right swerves into the other. The referee steps them together
/// and pushes them apart; each player's own copy, which is ahead of the server, winds back and applies the same push,
/// and every copy ends exactly where the server's does.
#[test]
fn collisions_are_resolved_by_the_server_and_replayed_exactly_by_the_players() {
    use apex_web_sim::SimCore;
    let mut r = Referee::new("", "fun", 1).unwrap();
    r.join(1, "left", "").unwrap();
    r.join(2, "right", "").unwrap();
    r.start().unwrap();
    assert_eq!(r.grid(), vec![1, 2]);
    let mut players: Vec<(u32, SimCore, usize, Vec<u32>, u32)> = [1u32, 2]
        .iter()
        .enumerate()
        .map(|(slot, &id)| {
            let mut c = SimCore::new("fun", "", "").unwrap();
            c.grid_slot(slot);
            (id, c, 0usize, Vec::new(), 0u32)
        })
        .collect();
    let mut kicks = 0;
    for tick in 0..1500u32 {
        for (id, core, index, unsent, _) in players.iter_mut() {
            let mut input = robot::robot(core.session(), index);
            let c = apex_web_sim::online::unpack(input);
            if *id == 1 && tick < 300 {
                // The car in front holds back, so the other draws alongside...
                input = apex_web_sim::online::pack(
                    c.throttle * 0.4,
                    c.brake,
                    c.steer,
                    0.0,
                    false,
                    false,
                    false,
                );
            }
            if *id == 2 && (150..300).contains(&tick) {
                // ...and swerves left into it.
                input =
                    apex_web_sim::online::pack(c.throttle, c.brake, 0.5, 0.0, false, false, false);
            }
            core.step_input(input);
            unsent.push(input);
        }
        // Every 10 ticks each player sends what it has; the server answers with any pushes.
        if tick % 10 == 9 {
            for p in 0..players.len() {
                let (id, from) = (players[p].0, players[p].4);
                let batch = std::mem::take(&mut players[p].3);
                players[p].4 += batch.len() as u32;
                let out = r.inputs(id, from, &batch, tick + 50).unwrap();
                for k in out.kicks {
                    kicks += 1;
                    let target = players.iter_mut().find(|q| q.0 == k.id).unwrap();
                    assert!(target.1.kick(k.tick, &k.kick), "tick {} wound back", k.tick);
                }
            }
        }
    }
    assert!(kicks > 0, "the cars touched");
    let snap = r.snapshot();
    for (i, (id, core, ..)) in players.iter().enumerate() {
        let s = core.state();
        assert_eq!(snap[i * 13] as u32, *id);
        assert_eq!(
            &snap[i * 13 + 2..i * 13 + 9],
            &s[0..7],
            "player {id} matches the server"
        );
    }
    // Both still drove on: neither was launched off into the distance.
    for (_, core, ..) in &players {
        let p = core.session().world().vehicles()[0].body.pos;
        assert!(p.z < 2.0 && p.x.abs() < 1000.0 && p.y.abs() < 1000.0);
    }
    let v = &players[1].1.session().world().vehicles()[0];
    assert!(v.energy.contact_j != 0.0);
    let err = v.energy_balance_error(&players[1].1.session().world().env);
    assert!(
        err.abs() < 0.005 * (v.energy.crank_work_j + v.energy.losses_j()),
        "books close: {err}"
    );
}
