//! Liveries: stripes, two-tone paint and a racing number, painted by the scene shader from each body pixel's
//! position on the car, so they stay crisp at any distance and need no textures.
//!
//! A scene carries up to [`MAX_LIVERIES`] of them; a car's [`crate::CarLook::livery`] picks one by index.

use crate::car::CarDims;
use serde::{Deserialize, Serialize};

pub const MAX_LIVERIES: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    /// Paint only (and the number, if any).
    #[default]
    Plain,
    /// Two stripes nose to tail over the bonnet, roof and boot.
    TwinStripes,
    /// One wide stripe down the middle.
    CentreStripe,
    /// A band along each flank.
    SideStripe,
    /// The lower body in the second colour.
    TwoTone,
    /// A band right round the car's middle.
    Hoop,
}

impl Pattern {
    fn id(self) -> f32 {
        match self {
            Pattern::Plain => 0.0,
            Pattern::TwinStripes => 1.0,
            Pattern::CentreStripe => 2.0,
            Pattern::SideStripe => 3.0,
            Pattern::TwoTone => 4.0,
            Pattern::Hoop => 5.0,
        }
    }
}

/// A car's livery: the paint is [`crate::CarLook::paint`]; this adds a pattern in `stripe` colour and an optional
/// racing number on a `roundel` coloured disc on each door.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Livery {
    pub pattern: Pattern,
    pub stripe: [f32; 3],
    /// Stripe width, m.
    pub width: f32,
    pub number: Option<u8>,
    pub roundel: [f32; 3],
}

impl Default for Livery {
    fn default() -> Self {
        Self {
            pattern: Pattern::Plain,
            stripe: [0.95, 0.95, 0.95],
            width: 0.16,
            number: None,
            roundel: [0.95, 0.95, 0.95],
        }
    }
}

/// A livery as the shader reads it: five vec4s (see `scene.wgsl`).
pub type LiveryGpu = [[f32; 4]; 5];

impl Livery {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// The shader's form, placed on a car of dimensions `d` (body frame: x forward, y left, z up from the
    /// centre of gravity).
    pub fn gpu(&self, d: &CarDims) -> LiveryGpu {
        let front = d.cg_to_front + (d.length - d.wheelbase) * 0.53;
        let rear = front - d.length;
        let ground = -d.cg_height;
        // The roundel sits on the door: behind the front wheel, a little under the waist.
        let door_x = d.cg_to_front - d.wheelbase * 0.52;
        let belt = ground + d.height * 0.5;
        let number = self.number.map_or(-1.0, |n| f32::from(n.min(99)));
        let s = self.stripe;
        let r = self.roundel;
        [
            [self.pattern.id(), number, self.width.clamp(0.04, 0.6), 1.0],
            [s[0], s[1], s[2], 0.0],
            [r[0], r[1], r[2], 0.0],
            [front, rear, d.width / 2.0, belt],
            [
                door_x,
                ground + d.height * 0.45,
                d.height.min(1.3) * 0.2,
                0.0,
            ],
        ]
    }

    /// A livery for computer driver `i`: a pattern and number of their own, with stripes that stand out
    /// from `paint`.
    pub fn for_rival(i: usize, paint: [f32; 3]) -> Self {
        let light = 0.299 * paint[0] + 0.587 * paint[1] + 0.114 * paint[2] > 0.55;
        let contrast = if light {
            [0.08, 0.08, 0.1]
        } else {
            [0.95, 0.95, 0.95]
        };
        let patterns = [
            Pattern::TwinStripes,
            Pattern::SideStripe,
            Pattern::CentreStripe,
            Pattern::Hoop,
            Pattern::TwoTone,
            Pattern::Plain,
        ];
        Self {
            pattern: patterns[i % patterns.len()],
            stripe: contrast,
            width: 0.14,
            number: Some(((i * 7 + 3) % 98 + 2) as u8),
            roundel: [0.95, 0.95, 0.95],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_defaults() {
        let l = Livery::from_json(r#"{"pattern":"twin_stripes","number":7}"#).unwrap();
        assert_eq!(l.pattern, Pattern::TwinStripes);
        assert_eq!(l.number, Some(7));
        assert_eq!(l.width, Livery::default().width);
        let back = Livery::from_json(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(back, l);
    }

    #[test]
    fn rivals_get_numbers_and_contrasting_stripes() {
        let dark = Livery::for_rival(0, [0.1, 0.1, 0.4]);
        let light = Livery::for_rival(1, [0.9, 0.9, 0.2]);
        assert!(dark.stripe[0] > 0.5 && light.stripe[0] < 0.5);
        assert_ne!(dark.number, light.number);
        assert!((0..40).all(|i| (2..=99).contains(&Livery::for_rival(i, [0.5; 3]).number.unwrap())));
    }
}
