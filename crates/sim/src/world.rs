//! The simulation world: ground, environment and any number of vehicles, stepped at a fixed rate.
//!
//! The physics always advances in fixed substeps (1 ms by default), whatever the frame rate, so a run
//! is deterministic: the same inputs give the same result on every machine.

use crate::controls::Controls;
use crate::ground::{FlatGround, Ground};
use crate::mode::Mode;
use crate::params::ParamsError;
use crate::vehicle::Vehicle;

/// Air and gravity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    /// m/s².
    pub gravity: f64,
    /// kg/m³. 1.225 is sea level at 15 °C.
    pub air_density: f64,
    /// Water on the ground: 0 dry, 1 standing water after heavy rain. Off (0) in the validation runs.
    pub wetness: f64,
}

/// Grip a paved surface keeps when fully wet, share of dry (estimated: wet asphalt on road tyres is about 0.7
/// of dry, as [`crate::Surface::WET_ASPHALT`]; standing water takes a little more).
const WET_PAVED: f64 = 0.68;
/// Grip grass and other loose ground keeps when fully wet (estimated: wet grass is notoriously slick).
const WET_LOOSE: f64 = 0.7;

/// Wetness above which water starts to stand on the road (estimated: below it the tyres push a thin film aside).
const STANDING_FROM: f64 = 0.5;
/// Speed a slick starts to aquaplane at on standing water, km/h (estimated from Horne's formula, 6.36 x the
/// square root of tyre pressure in kPa: about 90 km/h at 200 kPa).
const AQUAPLANE_SLICK_KMH: f64 = 90.0;
/// How much each millimetre of tread raises that speed, km/h (estimated: a part-worn 6 mm road tyre holds on to
/// about 160 km/h in standing water).
const AQUAPLANE_PER_MM_KMH: f64 = 12.0;
/// Most grip standing water takes away however fast the car goes (estimated and kept below a full float, so a
/// car on slicks in a downpour stays drivable if it slows down).
const AQUAPLANE_MAX_LOSS: f64 = 0.5;

/// Deepest rain water stands on a road in a downpour, m (estimated: road drainage is designed to keep it to a few
/// millimetres; 4 mm is a heavy-rain puddle).
pub const FILM_MAX_M: f64 = 0.004;

impl Environment {
    /// Share of grip lost to aquaplaning at `speed` m/s on tyres with `tread_mm` of tread: nothing on a dry or
    /// damp road, rising with the square of speed over the onset speed once water stands.
    pub fn aquaplane_loss(&self, speed: f64, tread_mm: f64) -> f64 {
        self.aquaplane_loss_at(speed, tread_mm, 1.0)
    }

    /// [`Environment::aquaplane_loss`] where `pool` times the road's average water stands (see
    /// [`crate::Ground::pool`]): a tyre through a puddle floats sooner, one on the crown between puddles later.
    pub fn aquaplane_loss_at(&self, speed: f64, tread_mm: f64, pool: f64) -> f64 {
        let wet = (self.wetness * pool.max(0.0)).clamp(0.0, 1.0);
        let standing = ((wet - STANDING_FROM) / (1.0 - STANDING_FROM)).clamp(0.0, 1.0);
        if standing <= 0.0 {
            return 0.0;
        }
        let onset = (AQUAPLANE_SLICK_KMH + AQUAPLANE_PER_MM_KMH * tread_mm.max(0.0)) / 3.6;
        let x2 = (speed / onset).powi(2);
        standing * AQUAPLANE_MAX_LOSS * x2 / (1.0 + x2)
    }

    /// Depth of rain water standing on the road where `pool` times its average stands, m: none until water stands,
    /// up to [`FILM_MAX_M`] in a flood.
    pub fn film(&self, pool: f64) -> f64 {
        let wet = (self.wetness * pool.max(0.0)).clamp(0.0, 1.0);
        ((wet - STANDING_FROM) / (1.0 - STANDING_FROM)).clamp(0.0, 1.0) * FILM_MAX_M
    }

    /// Grip on a surface of dry grip `dry` at this wetness, as a factor of its dry grip.
    pub fn wet_grip(&self, dry: f64) -> f64 {
        let w = self.wetness.clamp(0.0, 1.0);
        if w <= 0.0 {
            return 1.0;
        }
        // Paved surfaces (asphalt, kerbs) grip well dry and lose more; loose ground is already low.
        let full = if dry >= 0.9 { WET_PAVED } else { WET_LOOSE };
        1.0 - (1.0 - full) * w
    }
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            gravity: 9.81,
            air_density: 1.225,
            wetness: 0.0,
        }
    }
}

/// Everything in a [`World`] that changes as it runs, to wind it back (see [`World::snapshot`]).
#[derive(Clone, Debug)]
pub struct WorldSnapshot {
    vehicles: Vec<Vehicle>,
    time: f64,
    accumulator: f64,
}

/// Handle to a vehicle in a [`World`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VehicleId(pub usize);

pub struct World {
    pub env: Environment,
    pub ground: Box<dyn Ground>,
    vehicles: Vec<Vehicle>,
    /// Simulated time, s.
    pub time: f64,
    /// Fixed physics step, s.
    pub substep: f64,
    /// Most substeps one call to [`World::step`] will run, so a stalled frame can't freeze the game.
    pub max_substeps: usize,
    accumulator: f64,
}

impl Default for World {
    fn default() -> Self {
        Self::new(Box::new(FlatGround::default()), Environment::default())
    }
}

impl World {
    pub fn new(ground: Box<dyn Ground>, env: Environment) -> Self {
        Self {
            env,
            ground,
            vehicles: Vec::new(),
            time: 0.0,
            substep: 0.001,
            max_substeps: 250,
            accumulator: 0.0,
        }
    }

    /// Add a vehicle at rest on the ground at `(x, y)`, facing `heading` radians from the x axis.
    pub fn add_vehicle(&mut self, mut vehicle: Vehicle, x: f64, y: f64, heading: f64) -> VehicleId {
        vehicle.place(self.ground.as_ref(), &self.env, x, y, heading);
        self.vehicles.push(vehicle);
        VehicleId(self.vehicles.len() - 1)
    }

    /// Build a vehicle from a spec and add it.
    pub fn add_spec(
        &mut self,
        spec: &apex_spec::Vehicle,
        mode: Mode,
        x: f64,
        y: f64,
        heading: f64,
    ) -> Result<VehicleId, ParamsError> {
        Ok(self.add_vehicle(Vehicle::from_spec(spec, mode)?, x, y, heading))
    }

    /// Move a vehicle to `(x, y)` at rest on the ground, facing `heading`, as when it was added.
    pub fn place_vehicle(&mut self, id: VehicleId, x: f64, y: f64, heading: f64) {
        self.vehicles[id.0].place(self.ground.as_ref(), &self.env, x, y, heading);
    }

    /// [`World::place_vehicle`] on the road at about height `z` (where the track crosses itself, the right one).
    pub fn place_vehicle_at(&mut self, id: VehicleId, x: f64, y: f64, z: f64, heading: f64) {
        self.vehicles[id.0].place_at(self.ground.as_ref(), &self.env, x, y, z, heading);
    }

    /// Let a just-placed vehicle settle onto its springs where it stands, then leave it at rest (see
    /// [`Vehicle::settle`]). Its energy books start again from the settled car.
    pub fn settle_vehicle(&mut self, id: VehicleId) {
        self.vehicles[id.0].settle(self.ground.as_ref(), &self.env, 1.5);
    }

    pub fn vehicle(&self, id: VehicleId) -> &Vehicle {
        &self.vehicles[id.0]
    }

    pub fn vehicle_mut(&mut self, id: VehicleId) -> &mut Vehicle {
        &mut self.vehicles[id.0]
    }

    pub fn vehicles(&self) -> &[Vehicle] {
        &self.vehicles
    }

    pub fn set_controls(&mut self, id: VehicleId, controls: Controls) {
        self.vehicles[id.0].set_controls(controls);
    }

    /// The world's moving state: restoring it later winds the world back to this moment exactly.
    pub fn snapshot(&self) -> WorldSnapshot {
        WorldSnapshot {
            vehicles: self.vehicles.clone(),
            time: self.time,
            accumulator: self.accumulator,
        }
    }

    pub fn restore(&mut self, s: &WorldSnapshot) {
        self.vehicles.clone_from(&s.vehicles);
        self.time = s.time;
        self.accumulator = s.accumulator;
    }

    /// Run exactly one fixed substep.
    pub fn substep_once(&mut self) {
        let dt = self.substep;
        for v in &mut self.vehicles {
            v.substep(dt, self.ground.as_ref(), &self.env);
            // Barriers.
            if let Some(k) = crate::contact::wall(v, v.params.footprint, self.ground.as_ref()) {
                v.apply_kick(&k, &self.env);
                let rot = v.body.rot;
                v.condition.hit(&k, rot);
            }
        }
        self.time += dt;
    }

    /// Advance by a frame's worth of real time. Leftover time carries to the next call.
    /// Returns how many substeps ran.
    pub fn step(&mut self, frame_dt: f64) -> usize {
        self.accumulator += frame_dt.max(0.0);
        let mut n = 0;
        while self.accumulator >= self.substep && n < self.max_substeps {
            self.substep_once();
            self.accumulator -= self.substep;
            n += 1;
        }
        if n == self.max_substeps {
            self.accumulator = 0.0;
        }
        n
    }

    /// How far between the last substep and the next one, 0 to 1. Renderers use it to interpolate.
    pub fn alpha(&self) -> f64 {
        self.accumulator / self.substep
    }
}
