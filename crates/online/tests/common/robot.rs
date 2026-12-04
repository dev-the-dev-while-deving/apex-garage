//! A simple robot driver (pure pursuit on the centreline) that produces packed inputs the way a browser does.
//! Shared by the referee tests and the `robot_inputs` example.

#![allow(dead_code)]

use apex_sim::Mode;
use apex_web_sim::online::pack;
use apex_web_sim::{Session, MX5, TEST_LOOP};

/// A simple robot driver (pure pursuit on the centreline), producing packed inputs like a browser would.
pub fn robot(s: &Session, index: &mut usize) -> u32 {
    let line = s.centreline();
    let v = &s.world().vehicles()[0];
    let p = v.body.pos;
    let n = line.len();
    let dist = |i: usize| (line[i % n].pos[0] - p.x).hypot(line[i % n].pos[1] - p.y);
    let mut best = *index;
    for k in 0..60 {
        if dist(*index + k) < dist(best) {
            best = *index + k;
        }
    }
    *index = best % n;
    let speed = v.forward_speed();
    let target = line[(*index + ((6.0 + 0.45 * speed) / 2.0) as usize) % n].pos;
    let fwd = v.forward();
    let (dx, dy) = (target[0] - p.x, target[1] - p.y);
    let alpha = (dy.atan2(dx) - fwd.y.atan2(fwd.x) + std::f64::consts::PI)
        .rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    let delta = (2.0 * v.params.wheelbase * alpha.sin() / dx.hypot(dy).max(1.0)).atan();
    let look = (20.0 + speed * speed / 12.0) / 2.0;
    let k = (0..look as usize)
        .map(|i| line[(*index + i) % n].curvature.abs())
        .fold(0.0, f64::max);
    let err = (0.85 * 9.81 / k.max(1e-4)).sqrt().min(45.0) - speed;
    pack(
        (err * 0.4).clamp(0.0, 1.0),
        (-err * 0.15).clamp(0.0, 1.0),
        (delta / v.params.max_steer).clamp(-1.0, 1.0),
        0.0,
        false,
        false,
        false,
    )
}

/// Drive `laps` laps as a player would, returning every tick's packed input and the player's own lap times.
pub fn drive(laps: usize) -> (Vec<u32>, Vec<f64>) {
    let track = apex_spec::parse_track(TEST_LOOP).unwrap();
    let mut s = Session::new(apex_spec::parse_vehicle(MX5).unwrap(), &track, Mode::Fun).unwrap();
    s.grid_slot(0);
    let (mut index, mut inputs) = (0, Vec::new());
    while s.completed_laps().len() < laps && inputs.len() < 30_000 {
        let i = robot(&s, &mut index);
        s.step_packed(i);
        inputs.push(i);
    }
    (inputs, s.completed_laps().to_vec())
}
