//! Driver inputs.

use serde::{Deserialize, Serialize};

/// What the driver is doing this frame. Pedals and steering are continuous; shifts are one-shot requests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Controls {
    /// Accelerator, 0 to 1.
    pub throttle: f64,
    /// Brake pedal, 0 to 1.
    pub brake: f64,
    /// Steering, -1 (full right) to 1 (full left).
    pub steer: f64,
    /// Handbrake, 0 to 1. Acts on the rear wheels.
    pub handbrake: f64,
    /// Clutch pedal, 0 (released) to 1 (pressed). `None` lets the automatic clutch work it.
    pub clutch: Option<f64>,
    /// Request one gear up. Ignored while a shift is in progress.
    pub shift_up: bool,
    /// Request one gear down. Ignored while a shift is in progress.
    pub shift_down: bool,
}

impl Controls {
    /// Clamp every input to its valid range.
    pub fn sanitized(mut self) -> Self {
        let c = |x: f64, lo: f64| if x.is_finite() { x.clamp(lo, 1.0) } else { 0.0 };
        self.throttle = c(self.throttle, 0.0);
        self.brake = c(self.brake, 0.0);
        self.steer = c(self.steer, -1.0);
        self.handbrake = c(self.handbrake, 0.0);
        self.clutch = self.clutch.map(|x| c(x, 0.0));
        self
    }
}
