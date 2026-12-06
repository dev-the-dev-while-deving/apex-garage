//! The daily challenge: picked the same for everyone, and runs judged by replaying their inputs.

use apex_sim::ai::{AiDriver, Course, Skill};
use apex_web_sim::daily::{
    challenge, day_of, judge, run_ghost, week_of_day, weekly, Challenge, Judging, GHOST_EVERY,
    LAPS, MAX_TICKS, WEEKLY_LAPS,
};
use apex_web_sim::online::pack;
use apex_web_sim::{load_track, MX5, TEST_LOOP};

#[test]
fn the_challenge_is_fixed_by_the_day_and_varies_between_days() {
    assert_eq!(challenge(20_000), challenge(20_000));
    let mut seen = std::collections::HashSet::new();
    for d in 20_000..20_060 {
        let c = challenge(d);
        let p = challenge(d - 1);
        assert!(
            (&c.track_id, &c.car_id) != (&p.track_id, &p.car_id),
            "day {d} repeats yesterday"
        );
        assert!(c.mode == "fun" || c.mode == "realistic");
        assert!(!c.car_name.is_empty() && !c.track_name.is_empty());
        assert!(
            c.session().is_ok(),
            "day {d}: {} on {}",
            c.car_id,
            c.track_id
        );
        seen.insert((c.track_id.clone(), c.car_id.clone()));
    }
    assert!(seen.len() > 10, "only {} pairs in 60 days", seen.len());
    assert_eq!(day_of(0.0), 0);
    assert_eq!(day_of(86_400_000.0 * 20_000.5), 20_000);
}

fn mx5_test_loop() -> Challenge {
    Challenge {
        kind: "daily",
        day: 0,
        week: 0,
        track_id: "test-loop".into(),
        track: TEST_LOOP,
        track_name: "Garage Test Loop".into(),
        car_id: "mx5".into(),
        car_name: "MX-5".into(),
        vehicle: MX5,
        mode: "fun",
        laps: LAPS,
    }
}

/// A computer driver's run, as packed inputs.
fn ai_run(c: &Challenge) -> Vec<u32> {
    let track = load_track(c.track).unwrap();
    let course = Course::new(&track, None).unwrap();
    let mut driver = AiDriver::new(Skill::for_field(0.5, 0, 1, 7), 7, 0);
    let mut s = c.session().unwrap();
    let mut inputs = Vec::new();
    while s.completed_laps().len() < c.laps && inputs.len() < MAX_TICKS {
        let (k, reset) = driver.drive(&course, &s.world().vehicles()[0], &[], 0.01);
        let input = pack(
            k.throttle,
            k.brake,
            k.steer,
            k.handbrake,
            k.shift_up,
            k.shift_down,
            reset,
        );
        s.step_packed(input);
        inputs.push(input);
    }
    inputs
}

#[test]
fn a_run_is_timed_by_replaying_its_inputs() {
    let c = mx5_test_loop();
    let inputs = ai_run(&c);
    // Deterministic: this driver gets round cleanly (about 129 s), and the replay times it to the tick.
    let run = judge(&c, &inputs).unwrap();
    assert_eq!(run.laps.len(), LAPS);
    assert!((run.time - inputs.len() as f64 * 0.01).abs() < 1e-9);
    assert!(
        run.time > run.laps.iter().sum::<f64>() - 1e-6,
        "the start counts too"
    );
    // Any change to the inputs changes the replay: cutting the run short never finishes.
    assert!(judge(&c, &inputs[..inputs.len() - 200]).is_err());
    // Ticks past the finish don't change the time.
    let mut more = inputs.clone();
    more.extend([0u32; 10]);
    assert_eq!(judge(&c, &more).unwrap(), run);
}

#[test]
fn junk_runs_are_refused() {
    let c = mx5_test_loop();
    assert_eq!(judge(&c, &[]).unwrap_err(), "the run did not finish");
    assert!(judge(&c, &vec![0u32; MAX_TICKS + 1])
        .unwrap_err()
        .contains("ten minutes"));
    // Full throttle, no steering: never a clean finish.
    assert!(judge(
        &c,
        &vec![pack(1.0, 0.0, 0.0, 0.0, false, false, false); 6_000]
    )
    .is_err());
}

#[test]
fn a_run_judged_in_slices_matches_one_judged_at_once() {
    let c = mx5_test_loop();
    let inputs = ai_run(&c);
    let whole = judge(&c, &inputs).unwrap();
    let mut j = Judging::new(&c, inputs.clone()).unwrap();
    let mut slices = 0;
    let sliced = loop {
        slices += 1;
        if let Some(r) = j.step(97) {
            break r.unwrap();
        }
    };
    assert_eq!(sliced, whole);
    assert!(slices > 100, "{slices} slices");
    // Once judged it keeps its answer.
    assert_eq!(j.step(97).unwrap().unwrap(), whole);
}

#[test]
fn a_runs_ghost_follows_it_from_the_start_to_the_finish() {
    let c = mx5_test_loop();
    let inputs = ai_run(&c);
    let run = judge(&c, &inputs).unwrap();
    let g = run_ghost(&c, &inputs).unwrap();
    assert_eq!(g.len() % 8, 0);
    let n = g.len() / 8;
    assert!(
        (n as i64 - (inputs.len() / GHOST_EVERY) as i64).abs() <= 2,
        "{n} samples"
    );
    assert_eq!(g[0], 0.0);
    assert!((f64::from(g[(n - 1) * 8]) - run.time).abs() < 1e-3);
    // The car moves along the run.
    let far = (0..n)
        .map(|i| {
            let p = &g[i * 8 + 1..i * 8 + 4];
            (0..3)
                .map(|k| (p[k] - g[1 + k]).powi(2))
                .sum::<f32>()
                .sqrt()
        })
        .fold(0.0, f32::max);
    assert!(far > 100.0, "the ghost only gets {far} m from the start");
}

#[test]
fn the_weekly_event_is_a_real_circuit_and_changes_each_week() {
    // Monday 2026-12-07 is day 20_794.
    assert_eq!(week_of_day(20_794), week_of_day(20_800));
    assert_eq!(week_of_day(20_794), week_of_day(20_793) + 1);
    assert_eq!(week_of_day(0), 0);
    let mut circuits = std::collections::HashSet::new();
    for w in 2_960..3_000 {
        let c = weekly(w);
        assert_eq!(c, weekly(w));
        assert_eq!(c.kind, "weekly");
        assert_eq!(c.laps, WEEKLY_LAPS);
        assert_eq!(week_of_day(c.day), w, "week {w} starts on day {}", c.day);
        assert_ne!(
            c.track_id,
            weekly(w - 1).track_id,
            "week {w} repeats last week's circuit"
        );
        assert!(!c.track_name.is_empty() && !c.car_name.is_empty());
        assert!(
            c.session().is_ok(),
            "week {w}: {} on {}",
            c.car_id,
            c.track_id
        );
        circuits.insert(c.track_id.clone());
    }
    assert!(
        circuits.len() >= 6,
        "only {} circuits in 40 weeks",
        circuits.len()
    );
}
