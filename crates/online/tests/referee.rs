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
        laps.extend(r.inputs(1, (k * 10) as u32, chunk, u32::MAX).unwrap());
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
