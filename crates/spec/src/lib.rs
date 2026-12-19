//! Vehicle spec format (`apex-vehicle/0.2`) and part format (`apex-part/0.2`).
//!
//! A vehicle is an assembly of components, each with physical data. Every physical value is a
//! [`Q`]: the value plus its provenance, which says whether it is published (with a source id),
//! measured (with a source id) or estimated (with a reason). A part is one component on its own,
//! the unit players upload. Tracks have their own format (`apex-track/0.1`). See `docs/spec-format.md`.

pub mod city;
pub mod continent;
pub mod endless;
pub mod gore;
pub mod island;
mod model;
pub mod network;
pub mod puddles;
pub mod region;
mod terrain;
mod track;
pub mod tunnel;
mod upgrade;
mod validate;

pub use endless::{Biome, Endless, RoadKind};
pub use model::*;
pub use terrain::{Patch, Terrain, Verge, KERB_RADIUS, SPREAD};
pub use track::*;
pub use upgrade::{parse_upgrade, validate_upgrade, Change, Look, Upgrade, UPGRADE_FORMAT};
pub use validate::{
    ranges_markdown, validate_part, validate_vehicle, Issue, Range, Report, Severity, MAX_GEARS,
    MAX_TORQUE_CURVE_POINTS,
};

/// Version tag every vehicle file must carry.
pub const FORMAT: &str = "apex-vehicle/0.2";
/// Version tag every part file must carry.
pub const PART_FORMAT: &str = "apex-part/0.2";

/// Errors from reading a spec file.
#[derive(Debug)]
pub enum LoadError {
    /// The text is not valid JSON or does not match the format's shape.
    Parse(serde_json::Error),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Parse(e) => write!(f, "could not read file: {e}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Parse a vehicle file. Shape errors are reported here; value checks are done by [`validate_vehicle`].
pub fn parse_vehicle(json: &str) -> Result<Vehicle, LoadError> {
    serde_json::from_str(json).map_err(LoadError::Parse)
}

/// Parse a track file.
pub fn parse_track(json: &str) -> Result<Track, LoadError> {
    serde_json::from_str(json).map_err(LoadError::Parse)
}

/// Parse a part file. Shape errors are reported here; value checks are done by [`validate_part`].
pub fn parse_part(json: &str) -> Result<Part, LoadError> {
    serde_json::from_str(json).map_err(LoadError::Parse)
}

/// JSON Schema for part files, for tools that write parts (shipped in the part kit). It describes the shape only;
/// the validator also checks ranges and consistency.
#[cfg(feature = "schema")]
pub fn part_schema() -> serde_json::Value {
    let mut s = serde_json::to_value(schemars::schema_for!(Part)).unwrap_or_default();
    if let Some(o) = s.as_object_mut() {
        o.insert(
            "title".into(),
            "Apex Garage part file (apex-part/0.2)".into(),
        );
    }
    s
}
