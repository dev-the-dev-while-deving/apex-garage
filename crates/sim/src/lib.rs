//! Apex Garage physics engine.
//!
//! Layers, from the bottom up (see `docs/physics.md`):
//!
//! - [`world`]: the simulation world. Fixed timestep, deterministic, any number of vehicles.
//! - [`ground`]: what vehicles drive on. A trait, so tracks, heightfields and surfaces plug in.
//! - [`rigid`]: 6-degree-of-freedom rigid body integration.
//! - [`vehicle`]: a vehicle built from a spec: suspension, [`tyre`]s, [`powertrain`], brakes, aero, steering.
//! - [`energy`]: where every joule goes, with a balance check.
//! - [`mode`]: Realistic, Fun and Sandbox, and the driver assists Fun mode uses.
//! - [`validation`]: standard test runs compared against real-world figures.
//!
//! Coordinates are right-handed with z up. A vehicle's body frame has x forward, y left, z up,
//! with the origin at the centre of gravity. Units are SI throughout.

pub mod ai;
pub mod condition;
pub mod contact;
pub mod controls;
pub mod cycle;
pub mod energy;
pub mod ground;
pub mod mode;
pub mod params;
pub mod powertrain;
pub mod racing_line;
pub mod rigid;
pub mod telemetry;
pub mod tyre;
pub mod validation;
pub mod vehicle;
pub mod world;

pub use condition::{Condition, ConditionModel, Damage, TyreCondition};
pub use contact::{Footprint, Kick};
pub use controls::Controls;
pub use energy::EnergyLedger;
pub use ground::{
    EndlessGround, FlatGround, Ground, GroundHit, HeightFnGround, Surface, TrackGround,
};
pub use mode::{Mode, ModeSettings};
pub use params::{ParamsError, VehicleParams};
pub use telemetry::Telemetry;
pub use vehicle::Vehicle;
pub use world::{Environment, VehicleId, World, WorldSnapshot};

pub use glam::{DQuat, DVec3};
