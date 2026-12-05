//! Upgrades: changes made for particular cars, that you can see on the car.
//!
//! A part file replaces a whole component; an upgrade instead changes some of a car's own values (a wing adds
//! rear downforce and drag to the car's aerodynamics, a carbon bonnet takes kilograms off its nose) and can also
//! replace a component (an exhaust). Each upgrade names the cars it fits, belongs to one group (a car carries one
//! wing at a time), and says which body pieces it adds so the renderer can draw it.

use serde::{Deserialize, Serialize};

use crate::model::{provenance_note, Component, Part, Provenance, Source, Vehicle};

/// Version tag every upgrade file must carry.
pub const UPGRADE_FORMAT: &str = "apex-upgrade/0.1";

/// An upgrade file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Upgrade {
    pub format: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Where the garage lists it: aero, body, wheels, suspension or exhaust.
    pub category: String,
    /// A car takes one upgrade per group: fitting a second replaces the first.
    pub group: String,
    /// Ids of the vehicles it fits. Empty means any car.
    #[serde(default)]
    pub fits: Vec<String>,
    /// Changes to the car's own values, in order.
    #[serde(default)]
    pub changes: Vec<Change>,
    /// A component the upgrade fits in place of the car's own (an exhaust system, say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<Component>,
    /// What it looks like on the car.
    #[serde(default)]
    pub look: Look,
    #[serde(default)]
    pub sources: Vec<Source>,
}

/// One change to one number of the car: exactly one of `add`, `scale` or `set`, with the reasoning (`est`) or a
/// source (`src`) behind it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Change {
    /// The component's slot, as in a vehicle file: "aero", "body", "tyre.front", ...
    pub slot: String,
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<f64>,
    /// For a change to the body's mass: the share of the added (or removed) mass carried by the front axle, so
    /// the weight distribution moves with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_share: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub est: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
}

/// What an upgrade adds to the car's looks. The renderer draws the named body pieces of the car's kit
/// (tools/blender/cars.py) in place of the group's stock piece, and moves the body and wheels as given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Look {
    /// The upgrade's group, filled in when it is fitted.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Kit pieces by name, such as "wing-gt".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<String>,
    /// A rim design by name, such as "forged6".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rim: Option<String>,
    /// A tyre's sidewall marking by name: "sport", "semi" or "slick".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre: Option<String>,
    /// Body height change, mm (negative is lower).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ride_mm: f64,
    /// Each wheel moves out by this much, mm.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub track_mm: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Change {
    fn apply(&self, old: f64) -> Result<f64, String> {
        match (self.add, self.scale, self.set) {
            (Some(a), None, None) => Ok(old + a),
            (None, Some(s), None) => Ok(old * s),
            (None, None, Some(v)) => Ok(v),
            _ => Err(format!(
                "{}.{}: give exactly one of add, scale or set",
                self.slot, self.field
            )),
        }
    }

    fn why(&self) -> String {
        self.est.clone().or(self.src.clone()).unwrap_or_default()
    }
}

impl Vehicle {
    /// Fit an upgrade: check it fits this car, swap out any upgrade of the same group's looks, fit its component,
    /// make its changes, and record its looks. Every changed number becomes an estimate that says why.
    pub fn apply_upgrade(&mut self, u: &Upgrade) -> Result<(), String> {
        if !u.fits.is_empty() && !u.fits.iter().any(|f| f == &self.id) {
            return Err(format!("{} does not fit {}", u.id, self.id));
        }
        if let Some(c) = &u.component {
            self.fit(&Part {
                format: crate::PART_FORMAT.into(),
                id: u.id.clone(),
                name: u.name.clone(),
                description: u.description.clone(),
                component: c.clone(),
                relative_to: None,
                sources: u.sources.clone(),
            });
        }
        for ch in &u.changes {
            let comp = self
                .components
                .iter_mut()
                .find(|c| c.slot() == ch.slot)
                .ok_or_else(|| format!("{}: this car has no {} slot", u.id, ch.slot))?;
            let mut v = serde_json::to_value(&*comp).expect("component serializes");
            let field = v
                .get_mut(&ch.field)
                .ok_or_else(|| format!("{}: {} has no field {}", u.id, ch.slot, ch.field))?;
            if let Some(pts) = field.get("points").cloned() {
                // A curve (an engine's torque curve) only scales, every point by the same factor.
                let k = ch.scale.ok_or_else(|| {
                    format!(
                        "{}: {}.{} is a curve: only scale applies",
                        u.id, ch.slot, ch.field
                    )
                })?;
                let mut tag = field.clone();
                if let Some(o) = tag.as_object_mut() {
                    o.remove("points");
                }
                let prov: Provenance = serde_json::from_value(tag)
                    .map_err(|e| format!("{}: {}.{}: {e}", u.id, ch.slot, ch.field))?;
                let pts: Vec<[f64; 2]> = serde_json::from_value(pts)
                    .map_err(|e| format!("{}: {}.{}: {e}", u.id, ch.slot, ch.field))?;
                let pts: Vec<[f64; 2]> = pts.iter().map(|[x, y]| [*x, y * k]).collect();
                let note = format!(
                    "{} with the {} upgrade: {}",
                    provenance_note(&prov),
                    u.name,
                    ch.why()
                );
                *field = serde_json::json!({ "points": pts, "est": note });
                *comp = serde_json::from_value(v)
                    .map_err(|e| format!("{}: {}.{}: {e}", u.id, ch.slot, ch.field))?;
                continue;
            }
            let old = field
                .get("v")
                .and_then(|x| x.as_f64())
                .ok_or_else(|| format!("{}: {}.{} is not a number", u.id, ch.slot, ch.field))?;
            let mut tag = field.clone();
            if let Some(o) = tag.as_object_mut() {
                o.remove("v");
            }
            let prov: Provenance = serde_json::from_value(tag)
                .map_err(|e| format!("{}: {}.{}: {e}", u.id, ch.slot, ch.field))?;
            let new = ch.apply(old)?;
            let note = format!(
                "{} with the {} upgrade: {}",
                provenance_note(&prov),
                u.name,
                ch.why()
            );
            *field = serde_json::json!({ "v": new, "est": note });
            if ch.slot == "body" && ch.field == "mass_kg" {
                // The weight distribution moves with the mass, by where it is added.
                let front = ch.front_share.unwrap_or(0.5);
                if let Some(share) = v.get_mut("front_weight_share") {
                    let s0 = share.get("v").and_then(|x| x.as_f64()).unwrap_or(0.5);
                    let s1 = ((s0 * old + front * (new - old)) / new.max(1.0)).clamp(0.05, 0.95);
                    *share = serde_json::json!({ "v": s1, "est": note });
                }
            }
            *comp = serde_json::from_value(v)
                .map_err(|e| format!("{}: {}.{}: {e}", u.id, ch.slot, ch.field))?;
        }
        for s in &u.sources {
            if !self.sources.iter().any(|x| x.id == s.id) {
                self.sources.push(s.clone());
            }
        }
        self.looks.retain(|l| l.group != u.group);
        self.looks.push(Look {
            group: u.group.clone(),
            ..u.look.clone()
        });
        Ok(())
    }
}

/// Parse an upgrade file.
pub fn parse_upgrade(json: &str) -> Result<Upgrade, crate::LoadError> {
    serde_json::from_str(json).map_err(crate::LoadError::Parse)
}

/// Check an upgrade file on its own: its format, that every change says why, and its component if it has one.
/// Whether the changes make sense on a car is checked by fitting it and validating the car.
pub fn validate_upgrade(u: &Upgrade) -> crate::Report {
    let mut r = match &u.component {
        Some(c) => crate::validate_part(&Part {
            format: crate::PART_FORMAT.into(),
            id: u.id.clone(),
            name: u.name.clone(),
            description: String::new(),
            component: c.clone(),
            relative_to: None,
            sources: u.sources.clone(),
        }),
        None => crate::Report::default(),
    };
    let mut err = |path: String, message: String| {
        r.issues.push(crate::Issue {
            severity: crate::Severity::Error,
            path,
            message,
        })
    };
    if u.format != UPGRADE_FORMAT {
        err(
            "format".into(),
            format!("expected \"{UPGRADE_FORMAT}\", found \"{}\"", u.format),
        );
    }
    if u.group.trim().is_empty() || u.category.trim().is_empty() {
        err(
            "group".into(),
            "an upgrade needs a group and a category".into(),
        );
    }
    for (i, ch) in u.changes.iter().enumerate() {
        let n = [ch.add, ch.scale, ch.set].iter().flatten().count();
        if n != 1 {
            err(
                format!("changes[{i}]"),
                "give exactly one of add, scale or set".into(),
            );
        }
        if [ch.add, ch.scale, ch.set]
            .iter()
            .flatten()
            .any(|v| !v.is_finite())
        {
            err(format!("changes[{i}]"), "not a finite number".into());
        }
        let said = ch.est.as_deref().is_some_and(|s| !s.trim().is_empty())
            || ch
                .src
                .as_deref()
                .is_some_and(|s| u.sources.iter().any(|x| x.id == s));
        if !said {
            err(
                format!("changes[{i}]"),
                "every change needs its reasoning (est) or a source id from sources (src)".into(),
            );
        }
        if ch.scale.is_some_and(|s| s <= 0.0) {
            err(
                format!("changes[{i}].scale"),
                "a scale must be positive".into(),
            );
        }
    }
    r
}
