//! The film look for cinematic shots: a colour grade, lens flare, depth of field and motion blur, all done in
//! the pixel pass at low resolution and before the palette, so the result still snaps to the look's colours.
//! Off (the default) costs nothing: the shader skips every part whose strength is zero.

/// What the pixel pass adds for a cinematic shot. Strengths run from 0 (off) to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Film {
    /// Grade: shadows are lifted towards `lift` and highlights multiplied by `gain` (per channel).
    pub lift: [f32; 3],
    pub gain: [f32; 3],
    /// Lens flare from the sun when it is on screen and not hidden.
    pub flare: f32,
    /// Depth of field: distance in focus (m) and how strongly the rest blurs.
    pub focus: f32,
    pub dof: f32,
    /// Motion blur from the camera's own movement since the last frame (things the camera follows stay sharp
    /// when they sit at the focus distance).
    pub blur: f32,
}

impl Default for Film {
    fn default() -> Self {
        Self::OFF
    }
}

impl Film {
    pub const OFF: Film = Film {
        lift: [0.0; 3],
        gain: [1.0; 3],
        flare: 0.0,
        focus: 10.0,
        dof: 0.0,
        blur: 0.0,
    };

    /// Ease every value towards `to` by `k` (0 keeps, 1 jumps).
    pub fn ease(&mut self, to: &Film, k: f32) {
        let mix = |a: f32, b: f32| a + (b - a) * k;
        for i in 0..3 {
            self.lift[i] = mix(self.lift[i], to.lift[i]);
            self.gain[i] = mix(self.gain[i], to.gain[i]);
        }
        self.flare = mix(self.flare, to.flare);
        self.focus = mix(self.focus, to.focus);
        self.dof = mix(self.dof, to.dof);
        self.blur = mix(self.blur, to.blur);
    }

    pub fn is_off(&self) -> bool {
        self.flare <= 0.0
            && self.dof <= 0.0
            && self.blur <= 0.0
            && self.lift == [0.0; 3]
            && self.gain == [1.0; 3]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_reaches_the_target_and_off_is_off() {
        assert!(Film::default().is_off());
        let to = Film {
            lift: [0.05, 0.02, 0.0],
            gain: [1.1, 1.0, 0.9],
            flare: 1.0,
            focus: 20.0,
            dof: 0.5,
            blur: 0.4,
        };
        let mut f = Film::OFF;
        f.ease(&to, 0.5);
        assert!((f.flare - 0.5).abs() < 1e-6 && (f.focus - 15.0).abs() < 1e-5);
        f.ease(&to, 1.0);
        assert_eq!(f, to);
    }
}
