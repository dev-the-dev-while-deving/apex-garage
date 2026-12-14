//! Game modes and the driver assists they switch on.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Raw physics, the same that is checked against real-world data. No assists except the automatic clutch.
    Realistic,
    /// Assists on and a little extra grip: anti-lock brakes, traction and stability control, automatic gears.
    Fun,
    /// Realistic physics, with every parameter and assist editable live through `Vehicle::params` and `Vehicle::settings`.
    Sandbox,
}

/// What a mode switches on. Sandbox starts from Realistic and lets the player change anything.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeSettings {
    /// Multiplies tyre grip.
    pub grip_scale: f64,
    pub abs: bool,
    pub traction_control: bool,
    pub stability_control: bool,
    pub auto_shift: bool,
    /// Reduce steering lock at speed, so keyboard steering stays controllable.
    pub speed_sensitive_steering: bool,
}

impl Mode {
    pub fn settings(self) -> ModeSettings {
        match self {
            Mode::Realistic | Mode::Sandbox => ModeSettings {
                grip_scale: 1.0,
                abs: false,
                traction_control: false,
                stability_control: false,
                auto_shift: false,
                speed_sensitive_steering: false,
            },
            Mode::Fun => ModeSettings {
                grip_scale: 1.15,
                abs: true,
                traction_control: true,
                stability_control: true,
                auto_shift: true,
                speed_sensitive_steering: true,
            },
        }
    }
}
