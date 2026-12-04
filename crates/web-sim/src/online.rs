//! What online racing needs from a session: fixed simulation ticks and driver inputs packed into one number.
//!
//! The server referees a race by replaying each player's inputs through the same physics. That only works if the
//! player's browser and the server step exactly the same way, so online sessions step in fixed ticks of [`TICK`]
//! seconds and every input is rounded to the packed form below before it is used, on both sides.

use apex_sim::Controls;

/// Length of one online simulation tick, s (100 ticks a second).
pub const TICK: f64 = 0.01;

/// Pack driver inputs into one number: throttle and brake as 0-255, steer as 0-254 (127 is straight ahead), then
/// handbrake, shift up, shift down and reset (put the car back on track) as single bits. The clutch is always left to the automatic clutch online.
pub fn pack(
    throttle: f64,
    brake: f64,
    steer: f64,
    handbrake: f64,
    up: bool,
    down: bool,
    reset: bool,
) -> u32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    let steer = ((steer.clamp(-1.0, 1.0) * 127.0).round() + 127.0) as u32;
    byte(throttle)
        | byte(brake) << 8
        | steer << 16
        | u32::from(handbrake > 0.5) << 24
        | u32::from(up) << 25
        | u32::from(down) << 26
        | u32::from(reset) << 27
}

/// The controls a packed input stands for. Out-of-range fields are clamped, so any number is safe to apply.
pub fn unpack(p: u32) -> Controls {
    let steer = ((p >> 16) & 0xff).min(254) as f64 - 127.0;
    Controls {
        throttle: (p & 0xff) as f64 / 255.0,
        brake: ((p >> 8) & 0xff) as f64 / 255.0,
        steer: steer / 127.0,
        handbrake: if p >> 24 & 1 == 1 { 1.0 } else { 0.0 },
        clutch: None,
        shift_up: p >> 25 & 1 == 1,
        shift_down: p >> 26 & 1 == 1,
    }
}

impl crate::Session {
    /// Step one online tick with a packed input.
    pub fn step_packed(&mut self, input: u32) {
        if input >> 27 & 1 == 1 {
            self.reset_to_track();
        }
        self.set_controls(unpack(input));
        self.step(TICK);
    }
}
