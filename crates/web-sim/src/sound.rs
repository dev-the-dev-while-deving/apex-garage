//! The engine-sound profile: when each cylinder's exhaust pulse fires, which pipe it goes down, and how the
//! exhaust shapes it. Worked out here from the vehicle spec (so it is tested natively) and handed to the
//! browser's audio worklet, which synthesises the sound from the engine speed and throttle.
//!
//! What makes engines sound different is mostly *when* the pulses arrive. An inline-4 fires evenly every 180°
//! of crank rotation; a V10 every 72°. A cross-plane V8 fires evenly overall, but each bank's pulses are
//! uneven, so with a pipe per bank you hear the off-beat burble. Unequal-length headers bunch pulses up (the
//! flat-four rumble). A rotary fires once per rotor per output-shaft turn, with a very sharp pulse.

use apex_spec::{Component, EngineLayout, HeaderKind, Vehicle};
use serde_json::{json, Value};

/// One exhaust pulse in the engine cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    /// Crank angle in the cycle, degrees.
    pub angle: f64,
    /// Which pipe it goes down: -1 left bank, 0 one collector, 1 right bank.
    pub bank: i8,
    /// Cylinder number, from 1.
    pub cylinder: u32,
    /// How much of `angle` is the lag an unequal-length header adds, degrees. The baked sound undoes it and
    /// models the longer runner itself.
    pub lag_deg: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundProfile {
    pub layout: EngineLayout,
    pub cylinders: u32,
    /// Degrees of crank rotation per engine cycle: 720 for four-strokes, 360 for a rotary's output shaft.
    pub cycle_deg: f64,
    pub pulses: Vec<Pulse>,
    pub idle_rpm: f64,
    pub redline_rpm: f64,
    /// Swept volume per cylinder in litres, estimated from peak torque. Bigger cylinders sound deeper.
    pub cylinder_litres: f64,
    /// How abruptly each pulse starts, 0 to 1.
    pub sharpness: f64,
    /// Cycle-to-cycle unevenness at idle, 0 to 1.
    pub roughness: f64,
    pub header: HeaderKind,
    pub loudness: f64,
    pub muffling: f64,
    pub resonance_hz: f64,
    pub crackle: f64,
    /// For an engine with noticeable boost lag: its boost share (how loud the turbo whistle and the blow-off
    /// valve are) and spool time constant, s. Both 0 otherwise.
    pub turbo: f64,
    pub spool_s: f64,
}

/// Crank-angle lag an unequal-length header adds to the longer runners, degrees.
const UNEQUAL_LAG_DEG: f64 = 22.0;

impl SoundProfile {
    pub fn from_spec(v: &Vehicle) -> Option<Self> {
        let Some(Component::Engine {
            torque_curve,
            idle_rpm,
            redline_rpm,
            cylinders,
            layout,
            firing_order,
            firing_angles_deg,
            left_bank,
            boost_share,
            spool_s,
            ..
        }) = v.component("engine")
        else {
            return None;
        };
        let layout = layout.as_ref().map_or(EngineLayout::Inline, |q| q.v);
        let n = cylinders
            .as_ref()
            .map(|q| q.v)
            .or(firing_order.as_ref().map(|f| f.v.len() as u32))
            .unwrap_or(4)
            .clamp(1, 16);
        let order: Vec<u32> = firing_order
            .as_ref()
            .map(|f| f.v.clone())
            .filter(|f| f.len() == n as usize)
            .unwrap_or_else(|| (1..=n).collect());
        let cycle_deg = if layout == EngineLayout::Rotary {
            360.0
        } else {
            720.0
        };
        let angles: Vec<f64> = firing_angles_deg
            .as_ref()
            .map(|a| a.v.clone())
            .filter(|a| a.len() == n as usize)
            .unwrap_or_else(|| (0..n).map(|k| k as f64 * cycle_deg / n as f64).collect());
        let (header, loudness, muffling, resonance_hz, crackle) = match v.component("exhaust") {
            Some(Component::Exhaust { header, sound, .. }) => (
                header.v,
                sound.loudness,
                sound.muffling,
                sound.resonance_hz,
                sound.crackle,
            ),
            _ => (HeaderKind::EqualLength, 1.0, 0.6, 100.0, 0.05),
        };
        let two_banks = matches!(layout, EngineLayout::V | EngineLayout::Flat);
        let on_left = |c: u32| match left_bank {
            Some(l) => l.v.contains(&c),
            None => c % 2 == 1,
        };
        let pulses = order
            .iter()
            .zip(&angles)
            .enumerate()
            .map(|(k, (&c, &a))| {
                let bank = if two_banks {
                    if on_left(c) {
                        -1
                    } else {
                        1
                    }
                } else {
                    0
                };
                let lag = match header {
                    HeaderKind::UnequalLength if two_banks && bank == 1 => UNEQUAL_LAG_DEG,
                    HeaderKind::UnequalLength if !two_banks && k % 2 == 1 => UNEQUAL_LAG_DEG,
                    _ => 0.0,
                };
                Pulse {
                    angle: (a + lag) % cycle_deg,
                    // Only a separate pipe per bank keeps the banks apart; otherwise everything meets in one collector.
                    bank: if header == HeaderKind::DualSeparate {
                        bank
                    } else {
                        0
                    },
                    cylinder: c,
                    lag_deg: lag,
                }
            })
            .collect();
        let peak_torque = torque_curve.points.iter().map(|p| p[1]).fold(0.0, f64::max);
        // Naturally aspirated petrol engines make about 100 Nm per litre.
        let cylinder_litres = (peak_torque / 100.0 / n as f64).clamp(0.05, 2.0);
        let (sharpness, roughness) = match layout {
            EngineLayout::Rotary => (0.95, 0.3),
            EngineLayout::Flat => (0.5, 0.08),
            EngineLayout::V => (0.55, 0.06),
            EngineLayout::Inline => (0.5, if n <= 3 { 0.1 } else { 0.05 }),
        };
        Some(Self {
            layout,
            cylinders: n,
            cycle_deg,
            pulses,
            idle_rpm: idle_rpm.v,
            redline_rpm: redline_rpm.v,
            cylinder_litres,
            sharpness,
            roughness,
            header,
            loudness,
            muffling,
            resonance_hz,
            crackle,
            turbo: boost_share.as_ref().map_or(0.0, |q| q.v),
            spool_s: spool_s.as_ref().map_or(0.0, |q| q.v),
        })
    }

    /// Exhaust pulses per second at an engine speed.
    pub fn firing_hz(&self, rpm: f64) -> f64 {
        self.pulses.len() as f64 * rpm / 60.0 * 360.0 / self.cycle_deg
    }

    /// The largest and smallest gap between consecutive pulses down one pipe, degrees. Equal for an even beat.
    pub fn pipe_gaps(&self, bank: i8) -> (f64, f64) {
        let mut a: Vec<f64> = self
            .pulses
            .iter()
            .filter(|p| p.bank == bank)
            .map(|p| p.angle)
            .collect();
        a.sort_by(f64::total_cmp);
        if a.len() < 2 {
            return (self.cycle_deg, self.cycle_deg);
        }
        let gaps: Vec<f64> = a
            .windows(2)
            .map(|w| w[1] - w[0])
            .chain([a[0] + self.cycle_deg - a[a.len() - 1]])
            .collect();
        (
            gaps.iter().cloned().fold(0.0, f64::max),
            gaps.iter().cloned().fold(f64::INFINITY, f64::min),
        )
    }

    pub fn to_json(&self) -> Value {
        let enum_name = |v: Value| v.as_str().unwrap_or("").to_string();
        json!({
            "layout": enum_name(serde_json::to_value(self.layout).unwrap_or_default()),
            "cylinders": self.cylinders,
            "cycle_deg": self.cycle_deg,
            "pulses": self.pulses.iter().map(|p| json!({"angle": p.angle, "bank": p.bank, "cylinder": p.cylinder})).collect::<Vec<_>>(),
            "idle_rpm": self.idle_rpm,
            "redline_rpm": self.redline_rpm,
            "cylinder_litres": self.cylinder_litres,
            "sharpness": self.sharpness,
            "roughness": self.roughness,
            "header": enum_name(serde_json::to_value(self.header).unwrap_or_default()),
            "loudness": self.loudness,
            "muffling": self.muffling,
            "resonance_hz": self.resonance_hz,
            "crackle": self.crackle,
            "turbo": self.turbo,
            "spool_s": self.spool_s,
        })
    }
}
