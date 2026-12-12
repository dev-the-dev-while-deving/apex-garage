//! Tyre model: Pacejka magic formula with load sensitivity and combined slip, and relaxation lengths.
//!
//! Slip is not computed from the instantaneous velocities. Each tyre carries a deflection state (how far the
//! contact patch has been dragged sideways and along), which builds up as the tyre rolls and relaxes over the
//! relaxation length. At speed this is a short lag (a few milliseconds) and gives the familiar steady-state
//! slip; near standstill the deflection acts like a spring, so a stopped car with its brakes on holds still on a
//! slope instead of creeping. See `docs/physics.md`.

use apex_spec::Component;

#[derive(Clone, Debug, PartialEq)]
pub struct TyreModel {
    pub radius: f64,
    /// Lateral (cornering) peak friction.
    pub peak_mu: f64,
    /// Longitudinal (braking and traction) peak friction.
    pub peak_mu_long: f64,
    pub nominal_load: f64,
    pub load_sensitivity: f64,
    pub rolling_resistance: f64,
    /// Magic-formula `[B, C, E]`, longitudinal and lateral.
    pub long: [f64; 3],
    pub lat: [f64; 3],
    /// Longitudinal and lateral relaxation lengths, m.
    pub relax_long: f64,
    pub relax_lat: f64,
    /// Camber stiffness over cornering stiffness: one radian of lean acts like this much slip angle.
    pub camber_ratio: f64,
    /// Slip ratio and tangent of slip angle at which the force peaks, cached from the shape.
    pub peak_kappa: f64,
    pub peak_tan_alpha: f64,
    /// Tread depth, mm (0 for a slick): sets the speed it aquaplanes at on standing water.
    pub tread_mm: f64,
}

/// Below this speed (m/s) the tyre adds damping that fades out linearly, so a stopped tyre's deflection spring
/// doesn't ring. Above it the tyre is purely its relaxation-length model.
pub const LOW_SPEED: f64 = 1.5;

/// Tread depth for specs that don't give one, mm (estimated: a part-worn road tyre; new ones have about 8).
pub const DEFAULT_TREAD_MM: f64 = 6.0;

/// Default relaxation lengths for specs that don't give them, m.
pub const DEFAULT_RELAX_LONG: f64 = 0.15;
pub const DEFAULT_RELAX_LAT: f64 = 0.4;

/// The tyre's deflection state, carried from one substep to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deflection {
    /// Along the wheel heading, m. Positive when the tread is being driven forward (traction).
    pub long: f64,
    /// Sideways, m. Positive when the contact patch is being dragged to the wheel's left.
    pub lat: f64,
}

/// How one substep's slip depends on the deflection state: `slip = base + gain * slip_speed_new`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlipStep {
    pub base: f64,
    /// Change in slip per m/s of slip speed at the end of the step.
    pub gain: f64,
    decay: f64,
    relax: f64,
    state: f64,
    damping: f64,
}

impl SlipStep {
    /// The slip for a slip speed (m/s) at the end of the step.
    pub fn slip(&self, slip_speed: f64) -> f64 {
        self.base + self.gain * slip_speed
    }

    /// The new deflection after the step, limited so a sliding tyre doesn't wind up a deflection it could
    /// never hold: at most the peak-force slip, or the actual sliding slip at speed.
    pub fn new_state(&self, slip_speed: f64, rolling_speed: f64, peak: f64) -> f64 {
        let s = (self.state + self.decay * slip_speed)
            / (1.0 + self.decay * rolling_speed / self.relax);
        let limit = self.relax * peak.max(slip_speed.abs() / rolling_speed.max(LOW_SPEED));
        s.clamp(-limit, limit)
    }

    /// Low-speed damping contribution only (for reporting).
    pub fn damping(&self) -> f64 {
        self.damping
    }
}

/// Set up one substep of the relaxation-length model for one direction. `state` is the deflection now,
/// `relax` the relaxation length, `rolling_speed` the speed the tread passes the ground (|v| along the wheel).
/// Implicit in the decay, so it stays stable at any speed.
pub fn slip_step(state: f64, relax: f64, rolling_speed: f64, dt: f64) -> SlipStep {
    let v = rolling_speed.abs();
    let decay = dt;
    let denom = relax + dt * v;
    // Low-speed damping acts on the rate the deflection changes, so it vanishes in steady rolling and only
    // calms the deflection spring near standstill. With a = relax / denom, the new deflection is
    // a * (state + dt * slip_speed) and its rate is (new - state) / dt.
    let damping = (1.0 - v / LOW_SPEED).max(0.0) / LOW_SPEED;
    let a = relax / denom;
    SlipStep {
        base: state / denom - damping * state * v / denom,
        gain: dt / denom + damping * a,
        decay,
        relax,
        state,
        damping,
    }
}

fn magic(bce: [f64; 3], x: f64) -> f64 {
    let [b, c, e] = bce;
    let bx = b * x;
    (c * (bx - e * (bx - bx.atan())).atan()).sin()
}

impl TyreModel {
    pub fn from_component(c: &Component) -> Self {
        match c {
            Component::Tyre {
                width_mm,
                aspect_pct,
                rim_in,
                peak_mu,
                peak_mu_long,
                rolling_resistance,
                nominal_load_n,
                load_sensitivity,
                shape,
                relaxation_length_long_m,
                relaxation_length_lat_m,
                camber_stiffness_ratio,
                tread_depth_mm,
                ..
            } => Self::new_shaped(Self {
                tread_mm: tread_depth_mm.as_ref().map_or(DEFAULT_TREAD_MM, |q| q.v),
                radius: rim_in.v * 0.0254 / 2.0 + width_mm.v * aspect_pct.v / 100.0 / 1000.0,
                peak_mu: peak_mu.v,
                peak_mu_long: peak_mu_long.as_ref().map_or(peak_mu.v, |m| m.v),
                nominal_load: nominal_load_n.v,
                load_sensitivity: load_sensitivity.v,
                rolling_resistance: rolling_resistance.v,
                long: shape.long_bce,
                lat: shape.lat_bce,
                relax_long: relaxation_length_long_m
                    .as_ref()
                    .map_or(DEFAULT_RELAX_LONG, |q| q.v),
                relax_lat: relaxation_length_lat_m
                    .as_ref()
                    .map_or(DEFAULT_RELAX_LAT, |q| q.v),
                camber_ratio: camber_stiffness_ratio.as_ref().map_or(0.1, |q| q.v),
                peak_kappa: 0.0,
                peak_tan_alpha: 0.0,
            }),
            _ => panic!("TyreModel::from_component needs a tyre component"),
        }
    }

    /// Fill in the cached peak slips. Call again after editing the shape factors.
    pub fn new_shaped(mut t: Self) -> Self {
        t.peak_kappa = peak_of(t.long);
        t.peak_tan_alpha = peak_of(t.lat);
        t
    }

    /// Load sensitivity factor: grip per newton falls as load rises.
    fn load_factor(&self, load: f64) -> f64 {
        let drop = self.load_sensitivity * (load - self.nominal_load) / self.nominal_load;
        (1.0 - drop).clamp(0.4, 1.5)
    }

    /// Lateral friction coefficient at a load.
    pub fn mu(&self, load: f64, grip: f64) -> f64 {
        self.peak_mu * grip * self.load_factor(load)
    }

    /// Longitudinal friction coefficient at a load.
    pub fn mu_long(&self, load: f64, grip: f64) -> f64 {
        self.peak_mu_long * grip * self.load_factor(load)
    }

    /// Longitudinal and lateral force for a load, slip ratio and tangent of slip angle.
    /// Combined slip uses the normalised slip vector on a friction ellipse, so braking and cornering share one
    /// budget. Lateral force opposes lateral sliding (positive `tan_alpha` gives negative `fy`).
    pub fn forces(&self, load: f64, kappa: f64, tan_alpha: f64, grip: f64) -> (f64, f64) {
        if load <= 0.0 {
            return (0.0, 0.0);
        }
        let sigma = (kappa * kappa + tan_alpha * tan_alpha).sqrt();
        if sigma < 1e-12 {
            return (0.0, 0.0);
        }
        let fx = self.mu_long(load, grip) * load * magic(self.long, sigma) * kappa / sigma;
        let fy = -self.mu(load, grip) * load * magic(self.lat, sigma) * tan_alpha / sigma;
        (fx, fy)
    }

    /// Most longitudinal force available while `fy` is being used for cornering (friction ellipse).
    pub fn fx_limit(&self, load: f64, fy: f64, grip: f64) -> f64 {
        let dy = self.mu(load, grip) * load;
        let dx = self.mu_long(load, grip) * load;
        if dy <= 0.0 {
            return 0.0;
        }
        dx * (1.0 - (fy / dy).powi(2)).max(0.0).sqrt()
    }

    /// Initial slope of longitudinal force against slip ratio, used for stable wheel-spin integration.
    pub fn long_stiffness(&self, load: f64, grip: f64) -> f64 {
        self.long[0] * self.long[1] * self.mu_long(load, grip) * load.max(0.0)
    }

    /// Slip ratio at which longitudinal force peaks (for assists and the test driver).
    pub fn peak_slip(&self) -> f64 {
        self.peak_kappa
    }
}

/// Slip at which a magic-formula curve peaks.
fn peak_of(bce: [f64; 3]) -> f64 {
    let mut best = (0.0, 0.0);
    for i in 1..1000 {
        let k = i as f64 * 0.001;
        let f = magic(bce, k);
        if f > best.1 {
            best = (k, f);
        }
    }
    best.0
}
