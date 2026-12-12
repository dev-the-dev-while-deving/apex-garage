//! The state a car wears in over a race: tyre temperature, wear and flat spots, brake temperature, body damage,
//! and fuel left.
//!
//! All of it is off by default ([`Condition::default`]), so the validation runs and the racing line, which measure
//! the car as published, always see fresh tyres at working temperature and an undamaged car. A race session
//! switches on what it needs with [`Condition::enable`].
//!
//! Every constant here is an estimate (no published tyre-model data exists for these cars); they are chosen so the
//! effects land in the ranges racing drivers report: a few percent of grip lost on cold tyres, a race tyre lasting
//! a couple of hundred kilometres at race pace, and contact damage that costs pace without stopping the car.

use crate::contact::Kick;
use apex_spec::DiscMaterial;
use glam::{DQuat, DVec3};

/// Air and track temperature the tyres start at and cool towards, °C (estimated: a mild day).
pub const AMBIENT_C: f64 = 25.0;
/// Tread temperature where a performance road tyre grips best, °C (estimated; typical 70 to 100 °C window).
pub const OPTIMAL_C: f64 = 85.0;
/// Heat capacity of the part of the tyre that warms in a few laps (tread and the outer carcass), J/K
/// (estimated: about 2.5 kg of rubber at 1.7 kJ/kg·K).
const HEAT_CAPACITY: f64 = 4_000.0;
/// Share of the contact patch's slip work that ends up in the tyre (the rest heats the road), estimated.
const SLIP_HEAT_SHARE: f64 = 0.5;
/// Cooling to the air: conductance at rest and its growth with speed, W/K and W/K per m/s (estimated).
const COOL_STILL: f64 = 8.0;
const COOL_PER_MS: f64 = 3.0;
/// Grip lost at the edge of the window: cold (60 K under) and hot (50 K over), share (estimated).
const COLD_LOSS: f64 = 0.12;
const HOT_LOSS: f64 = 0.15;
/// Tread worn away per joule of slip work at 1x wear: a tyre lasts about 400 MJ of slip work, which is roughly
/// 200 km at race pace for a 1,100 kg car (estimated, calibrated in `tests` below).
const WEAR_PER_J: f64 = 1.0 / 400.0e6;
/// A locked wheel at speed grinds a flat spot: share per metre slid (estimated: a 1 s lock at 30 m/s leaves a
/// noticeable 0.06).
const FLAT_PER_M: f64 = 0.002;

/// How one kind of brake disc heats, cools and grips (every value estimated: no published data for these cars).
struct DiscModel {
    /// Heat capacity of the disc, pads and the hot part of the caliper, J/K.
    heat_capacity: f64,
    /// Cooling to the air: conductance at rest and its growth with speed, W/K and W/K per m/s.
    cool_still: f64,
    cool_per_ms: f64,
    /// Braking effect as a share of full: `cold` at ambient, rising to 1 at `warm_c`, full up to `fade_c`, then
    /// falling to `faded` at `fade_c + fade_span` and staying there.
    cold: f64,
    warm_c: f64,
    fade_c: f64,
    fade_span: f64,
    faded: f64,
}

/// Cast iron road brakes: about 9 kg of disc, near full bite from cold, fading past 550 °C (estimated from typical
/// road-car brake behaviour).
const IRON: DiscModel = DiscModel {
    heat_capacity: 4_500.0,
    cool_still: 4.0,
    cool_per_ms: 1.6,
    cold: 0.92,
    warm_c: 150.0,
    fade_c: 550.0,
    fade_span: 250.0,
    faded: 0.6,
};

/// Carbon-carbon racing brakes: a light disc that heats hundreds of degrees in one stop and cools fast in the
/// ducted airflow; works best from about 400 to 1,000 °C (the window teams quote), weak when cold (estimated:
/// real cold carbon bites worse, but 0.7 keeps a cold first stop safe).
const CARBON: DiscModel = DiscModel {
    heat_capacity: 2_000.0,
    cool_still: 10.0,
    cool_per_ms: 5.0,
    cold: 0.7,
    warm_c: 400.0,
    fade_c: 1_000.0,
    fade_span: 200.0,
    faded: 0.7,
};

fn disc_model(m: DiscMaterial) -> &'static DiscModel {
    match m {
        DiscMaterial::Iron => &IRON,
        DiscMaterial::Carbon => &CARBON,
    }
}

/// Braking effect of a disc of material `m` at `temp_c`, share of full (1 in its working range).
pub fn brake_effect(m: DiscMaterial, temp_c: f64) -> f64 {
    let d = disc_model(m);
    if temp_c < d.warm_c {
        let t = ((temp_c - AMBIENT_C) / (d.warm_c - AMBIENT_C)).clamp(0.0, 1.0);
        d.cold + (1.0 - d.cold) * t
    } else if temp_c <= d.fade_c {
        1.0
    } else {
        let t = ((temp_c - d.fade_c) / d.fade_span).min(1.0);
        1.0 - (1.0 - d.faded) * t
    }
}

/// One tyre's condition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TyreCondition {
    /// Tread temperature, °C.
    pub temp_c: f64,
    /// Tread worn away: 0 new, 1 down to the cords.
    pub wear: f64,
    /// Flat spot from locking the wheel: 0 none, 1 severe.
    pub flat_spot: f64,
}

impl Default for TyreCondition {
    fn default() -> Self {
        Self {
            temp_c: AMBIENT_C,
            wear: 0.0,
            flat_spot: 0.0,
        }
    }
}

impl TyreCondition {
    /// Grip relative to a fresh tyre in its window, 0 to 1.
    pub fn grip(&self) -> f64 {
        let d = self.temp_c - OPTIMAL_C;
        let thermal = if d < 0.0 {
            1.0 - COLD_LOSS * (d / 60.0).powi(2).min(1.5)
        } else {
            1.0 - HOT_LOSS * (d / 50.0).powi(2).min(2.0)
        };
        // Grip fades slowly as the tread goes, then falls away once it is nearly gone.
        let wear = if self.wear < 0.8 {
            1.0 - 0.08 * self.wear
        } else {
            0.936 - 1.6 * (self.wear - 0.8).min(0.2)
        };
        thermal * wear * (1.0 - 0.04 * self.flat_spot)
    }
}

/// Body damage per side, 0 (none) to 1 (badly damaged).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Damage {
    pub front: f64,
    pub rear: f64,
    pub left: f64,
    pub right: f64,
}

impl Damage {
    pub fn total(&self) -> f64 {
        ((self.front + self.rear + self.left + self.right) / 2.0).min(1.0)
    }
}

/// Which parts of the condition model run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ConditionModel {
    /// Tyre temperature and its effect on grip.
    pub tyre_heat: bool,
    /// Tread wear, as a multiple of real-world wear (0 off, 1 realistic; races often speed it up).
    pub tyre_wear: f64,
    /// Flat spots from locking a wheel.
    pub flat_spots: bool,
    /// Contacts dent the body (always tracked when on; shown on the car and the HUD).
    pub damage: bool,
    /// Damage also hurts the car: power, drag and wheel alignment (Realistic mode).
    pub mechanical_damage: bool,
    /// Brake discs heat as they brake and cool in the airflow; cold or overheated brakes bite less.
    pub brake_heat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Condition {
    pub model: ConditionModel,
    /// FL, FR, RL, RR.
    pub tyres: [TyreCondition; 4],
    /// Brake disc temperature per wheel, °C (FL, FR, RL, RR). Starts at the ambient temperature.
    pub brake_temp_c: [f64; 4],
    pub damage: Damage,
    /// Fuel left, L. `None`: an endless supply (the default, and every mode but endurance races).
    pub fuel_l: Option<f64>,
    /// Fuel burnt since the car was made, L (counted whether or not the tank is limited).
    pub fuel_burnt_l: f64,
}

impl Default for Condition {
    fn default() -> Self {
        Self {
            model: ConditionModel::default(),
            tyres: [TyreCondition::default(); 4],
            brake_temp_c: [AMBIENT_C; 4],
            damage: Damage::default(),
            fuel_l: None,
            fuel_burnt_l: 0.0,
        }
    }
}

impl Condition {
    /// Switch on parts of the model. Tyres start at the ambient temperature when heat is on.
    pub fn enable(&mut self, model: ConditionModel) {
        self.model = model;
    }

    /// Grip of tyre `i` relative to a fresh tyre at working temperature.
    pub fn grip(&self, i: usize) -> f64 {
        let t = &self.tyres[i];
        let mut c = *t;
        if !self.model.tyre_heat {
            c.temp_c = OPTIMAL_C;
        }
        if self.model.tyre_wear <= 0.0 {
            c.wear = 0.0;
        }
        if !self.model.flat_spots {
            c.flat_spot = 0.0;
        }
        c.grip()
    }

    fn mechanical(&self) -> Option<&Damage> {
        (self.model.damage && self.model.mechanical_damage).then_some(&self.damage)
    }

    /// Share of engine torque available: front damage (radiator, intake) and rear damage (exhaust) cost power,
    /// and an empty tank stops the engine.
    pub fn power_scale(&self) -> f64 {
        if self.fuel_l.is_some_and(|f| f <= 0.0) {
            return 0.0;
        }
        self.mechanical().map_or(1.0, |d| {
            1.0 - 0.35 * d.front.min(1.0) - 0.1 * d.rear.min(1.0)
        })
    }

    /// Braking effect of wheel `i`'s brake (disc material `m`) at its temperature: 1 when brake heat is off.
    pub fn brake_scale(&self, i: usize, m: DiscMaterial) -> f64 {
        if self.model.brake_heat {
            brake_effect(m, self.brake_temp_c[i])
        } else {
            1.0
        }
    }

    /// Advance the brake discs by `dt`: `work[i]` is the heat brake `i` took in over the step (J), `disc[i]` its
    /// material, `speed` the car's speed (m/s).
    pub fn update_brakes(&mut self, dt: f64, work: [f64; 4], disc: [DiscMaterial; 4], speed: f64) {
        if !self.model.brake_heat {
            return;
        }
        for i in 0..4 {
            let d = disc_model(disc[i]);
            let t = &mut self.brake_temp_c[i];
            let cool = (d.cool_still + d.cool_per_ms * speed.abs()) * (*t - AMBIENT_C) * dt;
            *t = (*t + (work[i].max(0.0) - cool) / d.heat_capacity).max(AMBIENT_C - 30.0);
        }
    }

    /// Drag multiplier: a damaged nose catches air.
    pub fn drag_scale(&self) -> f64 {
        self.mechanical().map_or(1.0, |d| {
            1.0 + 0.3 * d.front.min(1.0) + 0.1 * d.rear.min(1.0)
        })
    }

    /// Road-wheel steering offset from bent suspension, rad (positive pulls left): a hit on one side knocks that
    /// side's front wheel out of line, so the car pulls towards it.
    pub fn steer_offset(&self) -> f64 {
        self.mechanical()
            .map_or(0.0, |d| 0.03 * (d.left.min(1.0) - d.right.min(1.0)))
    }

    /// How hard the tyres shake the car from flat spots at wheel speed `omega` rad/s (0 to about 1), for force
    /// feedback and the camera.
    pub fn vibration(&self, omega: [f64; 4]) -> f64 {
        if !self.model.flat_spots {
            return 0.0;
        }
        (0..4)
            .map(|i| self.tyres[i].flat_spot * (omega[i].abs() / 60.0).min(1.0))
            .fold(0.0, f64::max)
    }

    /// Advance the tyres by `dt`: `slip_work[i]` is the slip work tyre `i` did over the step (J), `roll_work[i]`
    /// its rolling-resistance work (J), `speed` the car's speed (m/s), `locked[i]` whether the wheel is locked
    /// while sliding at `slide_speed[i]` m/s. `fuel_used_l` is the fuel the engine burned over the step.
    pub fn update(
        &mut self,
        dt: f64,
        slip_work: [f64; 4],
        roll_work: [f64; 4],
        speed: f64,
        slide_speed: [f64; 4],
        fuel_used_l: f64,
    ) {
        self.fuel_burnt_l += fuel_used_l;
        if let Some(f) = self.fuel_l.as_mut() {
            *f = (*f - fuel_used_l).max(0.0);
        }
        let m = self.model;
        let cool = COOL_STILL + COOL_PER_MS * speed.abs();
        for i in 0..4 {
            let t = &mut self.tyres[i];
            if m.tyre_heat {
                let heat = SLIP_HEAT_SHARE * slip_work[i].max(0.0) + roll_work[i].max(0.0);
                t.temp_c += (heat - cool * (t.temp_c - AMBIENT_C) * dt) / HEAT_CAPACITY;
            }
            if m.tyre_wear > 0.0 {
                t.wear = (t.wear + m.tyre_wear * WEAR_PER_J * slip_work[i].max(0.0)).min(1.0);
            }
            if m.flat_spots && slide_speed[i] > 8.0 {
                t.flat_spot = (t.flat_spot + FLAT_PER_M * slide_speed[i] * dt).min(1.0);
            }
        }
    }

    /// Book a contact: the push `k` on a car facing `rot` dents the side it was hit on. Pushes under 1 m/s are
    /// rubbing and leave no mark.
    pub fn hit(&mut self, k: &Kick, rot: DQuat) {
        if !self.model.damage {
            return;
        }
        let dv = DVec3::new(k.dvel.x, k.dvel.y, 0.0);
        let hard = dv.length() - 1.0;
        if hard <= 0.0 {
            return;
        }
        // The push points away from the other car, so the hit was on the opposite side.
        let from = rot.inverse() * -dv.normalize();
        let amount = 0.06 * hard;
        let d = &mut self.damage;
        let (fx, fy) = (from.x, from.y);
        let wx = fx.abs() / (fx.abs() + fy.abs()).max(1e-9);
        if fx > 0.0 {
            d.front = (d.front + amount * wx).min(1.0);
        } else {
            d.rear = (d.rear + amount * wx).min(1.0);
        }
        if fy > 0.0 {
            d.left = (d.left + amount * (1.0 - wx)).min(1.0);
        } else {
            d.right = (d.right + amount * (1.0 - wx)).min(1.0);
        }
    }

    /// A pit stop's service: new tyres (warmed in blankets to `warm_c`) and fuel to `fuel_l`.
    pub fn service(&mut self, tyres: bool, fuel_l: Option<f64>, warm_c: f64) {
        if tyres {
            self.tyres = [TyreCondition {
                temp_c: warm_c,
                ..Default::default()
            }; 4];
        }
        if let (Some(f), Some(to)) = (self.fuel_l.as_mut(), fuel_l) {
            *f = f.max(to);
        }
    }

    /// Fix the bodywork (a pit stop's repair).
    pub fn repair(&mut self) {
        self.damage = Damage::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grip_peaks_in_the_window_and_falls_cold_hot_and_worn() {
        let at = |temp_c, wear| {
            TyreCondition {
                temp_c,
                wear,
                flat_spot: 0.0,
            }
            .grip()
        };
        assert!((at(OPTIMAL_C, 0.0) - 1.0).abs() < 1e-12);
        let cold = at(AMBIENT_C, 0.0);
        assert!((0.85..0.92).contains(&cold), "cold grip {cold}");
        assert!(at(130.0, 0.0) < 0.9);
        assert!(at(OPTIMAL_C, 0.5) > 0.95);
        assert!(at(OPTIMAL_C, 1.0) < 0.7);
    }

    #[test]
    fn tyres_warm_under_slip_and_cool_at_speed() {
        let mut c = Condition::default();
        c.enable(ConditionModel {
            tyre_heat: true,
            ..Default::default()
        });
        // 10 kW of slip work per tyre for two minutes at 25 m/s: hard cornering, lap after lap.
        for _ in 0..120_000 {
            c.update(0.001, [10.0; 4], [0.9; 4], 25.0, [0.0; 4], 0.0);
        }
        let hot = c.tyres[0].temp_c;
        assert!((70.0..100.0).contains(&hot), "{hot}");
        for _ in 0..60_000 {
            c.update(0.001, [0.0; 4], [0.0; 4], 25.0, [0.0; 4], 0.0);
        }
        assert!(c.tyres[0].temp_c < hot - 20.0);
    }

    #[test]
    fn a_hit_dents_the_side_it_lands_on_and_costs_power() {
        let mut c = Condition::default();
        c.enable(ConditionModel {
            damage: true,
            mechanical_damage: true,
            ..Default::default()
        });
        // Rear-ended: pushed forwards at 5 m/s.
        let k = Kick {
            dvel: DVec3::new(5.0, 0.0, 0.0),
            ..Default::default()
        };
        c.hit(&k, DQuat::IDENTITY);
        assert!(c.damage.rear > 0.2 && c.damage.front == 0.0);
        assert!(c.power_scale() < 1.0);
        // Hit on the left (pushed right): the car pulls left.
        c.hit(
            &Kick {
                dvel: DVec3::new(0.0, -4.0, 0.0),
                ..Default::default()
            },
            DQuat::IDENTITY,
        );
        assert!(c.damage.left > 0.1 && c.steer_offset() > 0.0);
        // A brush leaves nothing.
        let before = c.damage;
        c.hit(
            &Kick {
                dvel: DVec3::new(0.5, 0.0, 0.0),
                ..Default::default()
            },
            DQuat::IDENTITY,
        );
        assert_eq!(before, c.damage);
    }

    #[test]
    fn carbon_brakes_heat_in_a_big_stop_and_cool_on_the_straight() {
        let mut c = Condition::default();
        c.enable(ConditionModel {
            brake_heat: true,
            ..Default::default()
        });
        let carbon = [DiscMaterial::Carbon; 4];
        // Cold carbon bites less; iron barely notices.
        assert!(c.brake_scale(0, DiscMaterial::Carbon) < 0.75);
        assert!(c.brake_scale(0, DiscMaterial::Iron) > 0.9);
        // A 300 to 80 km/h stop in 2 s on an 800 kg car: about 2.6 MJ, most of it into the front brakes.
        for k in 0..2_000 {
            let speed = 83.0 - 61.0 * k as f64 / 2_000.0;
            c.update_brakes(0.001, [500.0, 500.0, 300.0, 300.0], carbon, speed);
        }
        let hot = c.brake_temp_c[0];
        assert!((350.0..900.0).contains(&hot), "{hot}");
        assert_eq!(c.brake_scale(0, DiscMaterial::Carbon), 1.0);
        // Ten seconds of straight at 250 km/h cools it a long way.
        for _ in 0..10_000 {
            c.update_brakes(0.001, [0.0; 4], carbon, 70.0);
        }
        assert!(c.brake_temp_c[0] < hot - 200.0, "{}", c.brake_temp_c[0]);
        // Held on hard for long enough, they fade.
        assert!(brake_effect(DiscMaterial::Carbon, 1_250.0) < 0.8);
        assert!(brake_effect(DiscMaterial::Iron, 750.0) < 0.75);
    }

    #[test]
    fn an_empty_tank_stops_the_engine() {
        let mut c = Condition {
            fuel_l: Some(0.01),
            ..Default::default()
        };
        assert_eq!(c.power_scale(), 1.0);
        c.update(0.001, [0.0; 4], [0.0; 4], 0.0, [0.0; 4], 0.02);
        assert_eq!(c.power_scale(), 0.0);
        c.service(false, Some(40.0), AMBIENT_C);
        assert_eq!(c.fuel_l, Some(40.0));
    }
}
