//! Where every joule goes.
//!
//! The ledger records energy put in (fuel, and the engine's crank work) and every loss. The vehicle's
//! mechanical energy (motion, height, spinning parts, compressed springs) must change by exactly
//! crank work minus losses; [`crate::Vehicle::energy_balance_error`] checks that it does.

use serde::{Deserialize, Serialize};

/// Petrol density, kg per litre.
pub const PETROL_DENSITY: f64 = 0.745;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EnergyLedger {
    /// Chemical energy of the fuel burned.
    pub fuel_j: f64,
    /// Fuel burned, kg.
    pub fuel_kg: f64,
    /// Net work done by the crankshaft (positive driving, negative when engine braking).
    pub crank_work_j: f64,
    /// Work absorbed by the engine while engine braking (included in `crank_work_j` as a negative).
    pub engine_braking_j: f64,
    pub clutch_j: f64,
    /// Gearbox, final drive and differential losses.
    pub drivetrain_j: f64,
    /// Tyres sliding and deforming in slip.
    pub tyre_slip_j: f64,
    pub rolling_j: f64,
    pub aero_drag_j: f64,
    /// Work done against aero lift and downforce as the body rises and settles. Signed, and close to zero
    /// over a run: it is energy stored in and given back by the springs.
    #[serde(default)]
    pub aero_lift_j: f64,
    pub brakes_j: f64,
    pub dampers_j: f64,
    pub distance_m: f64,
    /// Work done on the car by bumping into other cars (signed: a push from behind adds energy).
    #[serde(default)]
    pub contact_j: f64,
    /// The body itself touching the ground (a roll-over, a hard landing): scraping and impacts.
    #[serde(default)]
    pub body_ground_j: f64,
    /// Water: drag wading through rivers and lakes, and work done by the current and buoyancy (signed).
    #[serde(default)]
    pub water_j: f64,
    /// Work the hybrid motor put into the crank from its store (included in `crank_work_j`).
    #[serde(default)]
    pub electric_j: f64,
    /// Work the hybrid generator took from the crank into its store under braking (included in `crank_work_j`
    /// as a negative): energy the brakes did not have to turn into heat.
    #[serde(default)]
    pub harvest_j: f64,
}

impl EnergyLedger {
    /// Sum of all losses outside the engine.
    pub fn losses_j(&self) -> f64 {
        self.clutch_j
            + self.drivetrain_j
            + self.tyre_slip_j
            + self.rolling_j
            + self.aero_drag_j
            + self.aero_lift_j
            + self.brakes_j
            + self.dampers_j
            + self.body_ground_j
            + self.water_j
    }

    /// Add another ledger's totals to this one (a run's books across resets).
    pub fn add(&mut self, o: &EnergyLedger) {
        self.fuel_j += o.fuel_j;
        self.fuel_kg += o.fuel_kg;
        self.crank_work_j += o.crank_work_j;
        self.engine_braking_j += o.engine_braking_j;
        self.clutch_j += o.clutch_j;
        self.drivetrain_j += o.drivetrain_j;
        self.tyre_slip_j += o.tyre_slip_j;
        self.rolling_j += o.rolling_j;
        self.aero_drag_j += o.aero_drag_j;
        self.aero_lift_j += o.aero_lift_j;
        self.brakes_j += o.brakes_j;
        self.dampers_j += o.dampers_j;
        self.distance_m += o.distance_m;
        self.contact_j += o.contact_j;
        self.body_ground_j += o.body_ground_j;
        self.water_j += o.water_j;
        self.electric_j += o.electric_j;
        self.harvest_j += o.harvest_j;
    }

    pub fn fuel_litres(&self) -> f64 {
        self.fuel_kg / PETROL_DENSITY
    }

    /// Fuel energy per 100 km, in kWh. `None` before the vehicle has moved 10 m.
    pub fn kwh_per_100km(&self) -> Option<f64> {
        (self.distance_m > 10.0).then(|| self.fuel_j / 3.6e6 / (self.distance_m / 100_000.0))
    }

    /// Litres per 100 km. `None` before the vehicle has moved 10 m.
    pub fn litres_per_100km(&self) -> Option<f64> {
        (self.distance_m > 10.0).then(|| self.fuel_litres() / (self.distance_m / 100_000.0))
    }

    /// Share of fuel energy that became crank work.
    pub fn engine_efficiency(&self) -> Option<f64> {
        (self.fuel_j > 0.0).then(|| (self.crank_work_j + self.engine_braking_j) / self.fuel_j)
    }
}
