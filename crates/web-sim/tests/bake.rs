//! The baked engine sound: loops that join up, hold whole engine cycles, follow the firing frequency, and get louder
//! with throttle. Small grids keep the tests quick; the game bakes `bake::RPM_POINTS` speeds.
use apex_web_sim::bake::{self, Bank, Cell, CYCLES, LOADS, RATE};
use apex_web_sim::sound::SoundProfile;

fn car(parts: &[&str]) -> apex_spec::Vehicle {
    let mut v = apex_spec::parse_vehicle(apex_web_sim::MX5).unwrap();
    for name in parts {
        let path = format!("{}/../../parts/{name}.json", env!("CARGO_MANIFEST_DIR"));
        v.fit(&apex_spec::parse_part(&std::fs::read_to_string(path).unwrap()).unwrap());
    }
    v
}

fn baked(parts: &[&str], points: usize) -> (SoundProfile, Bank) {
    let p = SoundProfile::from_spec(&car(parts)).unwrap();
    let b = bake::bake_grid(&p, points);
    (p, b)
}

fn rms(c: &Cell) -> f64 {
    (c.left.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / c.left.len() as f64).sqrt()
}

/// Normalised autocorrelation of a loop at a lag, treating it as periodic.
fn autocorr(x: &[f32], lag: usize) -> f64 {
    let n = x.len();
    let mean = x.iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let (mut num, mut den) = (0.0, 0.0);
    for i in 0..n {
        let a = x[i] as f64 - mean;
        num += a * (x[(i + lag) % n] as f64 - mean);
        den += a * a;
    }
    num / den
}

#[test]
fn every_loop_is_finite_and_holds_whole_engine_cycles() {
    let (p, b) = baked(&[], 3);
    assert_eq!(b.cells.len(), 3 * LOADS.len());
    for (i, &rpm) in b.rpms.iter().enumerate() {
        let want = CYCLES as f64 * p.cycle_deg / (rpm * 6.0) * RATE;
        for c in &b.cells[i * LOADS.len()..(i + 1) * LOADS.len()] {
            assert!(
                (c.left.len() as f64 - want).abs() < 1e-6,
                "{rpm} rpm: {} vs {want}",
                c.left.len()
            );
            assert!(c
                .left
                .iter()
                .chain(&c.right)
                .all(|x| x.is_finite() && x.abs() <= 0.9001));
            assert!(rms(c) > 1e-3, "{rpm} rpm is silent");
        }
    }
}

#[test]
fn loops_join_up_without_a_click() {
    let (_, b) = baked(&[], 3);
    for c in &b.cells {
        let steps: Vec<f32> = c.left.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let mut sorted = steps.clone();
        sorted.sort_by(f32::total_cmp);
        let typical = sorted[sorted.len() * 99 / 100];
        let seam = (c.left[0] - c.left[c.left.len() - 1]).abs();
        assert!(
            seam <= 1.5 * typical,
            "seam step {seam} vs 99th percentile step {typical}"
        );
    }
}

#[test]
fn an_inline_four_repeats_at_its_firing_interval() {
    let (_, b) = baked(&[], 3);
    // The middle speed at full load. Four cylinders fire every half turn: four pulses per 720° cycle.
    let c = &b.cells[LOADS.len() + LOADS.len() - 1];
    let per_cycle = c.left.len() / CYCLES as usize;
    // Look below about 600 Hz, where the pulses are; above it is mostly turbulence and valvetrain noise.
    let a = (-std::f64::consts::TAU * 600.0 / RATE).exp() as f32;
    let mut y = 0.0;
    let mut low = Vec::with_capacity(c.left.len());
    for pass in 0..2 {
        for &x in &c.left {
            y = x + a * (y - x);
            if pass == 1 {
                low.push(y);
            }
        }
    }
    let firing = autocorr(&low, per_cycle / 4);
    let off_beat = autocorr(&low, per_cycle / 8);
    assert!(
        firing > 0.5,
        "correlation one firing interval apart: {firing}"
    );
    assert!(
        firing > off_beat + 0.3,
        "{firing} vs half an interval {off_beat}"
    );
}

#[test]
fn full_throttle_is_louder_than_part_throttle_at_high_revs() {
    let (_, b) = baked(&[], 3);
    let top = &b.cells[2 * LOADS.len()..];
    assert!(
        rms(&top[2]) > 1.3 * rms(&top[1]),
        "{} vs {}",
        rms(&top[2]),
        rms(&top[1])
    );
}

#[test]
fn a_twin_exhaust_puts_each_bank_on_its_own_side() {
    let (_, merged) = baked(&["engine-v8-5000-crossplane"], 2);
    let (_, dual) = baked(&["engine-v8-5000-crossplane", "exhaust-true-dual"], 2);
    let c = &merged.cells[LOADS.len() - 1];
    assert!(
        c.left.iter().zip(&c.right).all(|(l, r)| l == r),
        "one collector should be centred"
    );
    let c = &dual.cells[LOADS.len() - 1];
    let diff = c
        .left
        .iter()
        .zip(&c.right)
        .map(|(l, r)| ((l - r) as f64).powi(2))
        .sum::<f64>();
    assert!(diff > 1e-3, "left and right banks should differ");
}

#[test]
fn idle_on_a_closed_throttle_has_no_high_squeal() {
    // The valve end of an exhaust runner once rang near 7 kHz at idle with the throttle closed. A sound whose
    // energy sits low has small sample-to-sample steps compared with its size.
    let (_, b) = baked(&[], 3);
    let c = &b.cells[0];
    let energy: f64 = c.left.iter().map(|&x| (x as f64).powi(2)).sum();
    let steps: f64 = c
        .left
        .windows(2)
        .map(|w| ((w[1] - w[0]) as f64).powi(2))
        .sum();
    assert!(
        steps / energy < 0.02,
        "step to signal energy {}",
        steps / energy
    );
}
