//! Tyre model: Pacejka magic formula with load sensitivity and combined slip.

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
}

/// Below this speed (m/s) slip is measured against this speed instead, so slip stays finite at standstill.
pub const LOW_SPEED: f64 = 1.5;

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
                ..
            } => Self {
                radius: rim_in.v * 0.0254 / 2.0 + width_mm.v * aspect_pct.v / 100.0 / 1000.0,
                peak_mu: peak_mu.v,
                peak_mu_long: peak_mu_long.as_ref().map_or(peak_mu.v, |m| m.v),
                nominal_load: nominal_load_n.v,
                load_sensitivity: load_sensitivity.v,
                rolling_resistance: rolling_resistance.v,
                long: shape.long_bce,
                lat: shape.lat_bce,
            },
            _ => panic!("TyreModel::from_component needs a tyre component"),
        }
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
        let mut best = (0.0, 0.0);
        for i in 1..400 {
            let k = i as f64 * 0.001;
            let f = magic(self.long, k);
            if f > best.1 {
                best = (k, f);
            }
        }
        best.0
    }
}
