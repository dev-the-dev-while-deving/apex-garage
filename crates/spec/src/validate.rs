//! Checks that a vehicle or part is complete, physically possible and plausible.
//!
//! Errors mean the file cannot be simulated (missing slot, negative mass, unknown source).
//! Warnings mean a value is possible but unusual for a road car, so it should be double-checked.

use std::collections::{HashMap, HashSet};

use crate::model::*;
use crate::{FORMAT, PART_FORMAT};

/// Hard upper bound on `torque_curve.points` length to keep validation and physics lookups bounded.
pub const MAX_TORQUE_CURVE_POINTS: usize = 256;

/// Hard upper bound on `gear_ratios.v` length while preserving the road-car warning above 12 gears.
pub const MAX_GEARS: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Error,
}

/// One finding, with the path of the value it is about (e.g. `components[engine].idle_rpm`).
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    pub path: String,
    pub message: String,
}

/// The result of validating a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub issues: Vec<Issue>,
    /// Values by provenance kind: published, measured, estimated.
    pub published: usize,
    pub measured: usize,
    pub estimated: usize,
    /// Every number range the validator checked, in the order it checked them. Used to document the ranges.
    pub ranges: Vec<Range>,
}

/// One checked number: the possible range (an error outside it) and the usual range for road cars (a warning
/// outside it). Where there is no warning range, `usual` equals `hard`.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub path: String,
    pub hard: (f64, f64),
    pub usual: (f64, f64),
}

impl Report {
    pub fn errors(&self) -> impl Iterator<Item = &Issue> {
        self.issues.iter().filter(|i| i.severity == Severity::Error)
    }
    pub fn warnings(&self) -> impl Iterator<Item = &Issue> {
        self.issues
            .iter()
            .filter(|i| i.severity == Severity::Warning)
    }
    /// True when there are no errors (warnings are allowed).
    pub fn is_ok(&self) -> bool {
        self.errors().next().is_none()
    }
}

struct Ctx<'a> {
    report: Report,
    sources: HashSet<&'a str>,
}

impl<'a> Ctx<'a> {
    fn err(&mut self, path: impl Into<String>, msg: impl Into<String>) {
        self.report.issues.push(Issue {
            severity: Severity::Error,
            path: path.into(),
            message: msg.into(),
        });
    }
    fn warn(&mut self, path: impl Into<String>, msg: impl Into<String>) {
        self.report.issues.push(Issue {
            severity: Severity::Warning,
            path: path.into(),
            message: msg.into(),
        });
    }

    fn prov(&mut self, path: &str, p: &Provenance) {
        match p {
            Provenance::Published(_) => self.report.published += 1,
            Provenance::Measured(_) => self.report.measured += 1,
            Provenance::Estimated(why) => {
                self.report.estimated += 1;
                if why.trim().is_empty() {
                    self.err(path, "estimated value needs a reason in \"est\"");
                }
            }
        }
        if let Some(id) = p.source_id() {
            if !self.sources.contains(id) {
                self.err(path, format!("source \"{id}\" is not listed in sources"));
            }
        }
    }

    /// Check a number: `hard` is the physically possible range (error outside it),
    /// `usual` the range for road cars (warning outside it).
    fn num(&mut self, path: String, q: &Q, hard: (f64, f64), usual: (f64, f64)) {
        self.prov(&path, &q.prov);
        self.report.ranges.push(Range {
            path: path.clone(),
            hard,
            usual,
        });
        let v = q.v;
        if !v.is_finite() {
            self.err(path, "must be a finite number");
        } else if v < hard.0 || v > hard.1 {
            self.err(
                path,
                format!("{v} is outside the possible range {} to {}", hard.0, hard.1),
            );
        } else if v < usual.0 || v > usual.1 {
            self.warn(
                path,
                format!(
                    "{v} is unusual for a road car (typical {} to {})",
                    usual.0, usual.1
                ),
            );
        }
    }
}

fn check_component(c: &mut Ctx, base: &str, comp: &Component) {
    let p = |f: &str| format!("{base}.{f}");
    match comp {
        Component::Engine {
            torque_curve,
            idle_rpm,
            redline_rpm,
            inertia_kgm2,
            peak_efficiency,
            fuel_energy_mj_per_kg,
            mass_kg,
            displacement_l,
            cylinders,
            layout,
            bank_angle_deg,
            firing_order,
            firing_angles_deg,
            left_bank,
            boost_share,
            spool_s,
            hybrid,
        } => {
            if let Some(h) = hybrid {
                c.num(
                    p("hybrid.motor_kw"),
                    &h.motor_kw,
                    (1.0, 2000.0),
                    (10.0, 400.0),
                );
                c.num(
                    p("hybrid.store_mj"),
                    &h.store_mj,
                    (0.01, 500.0),
                    (0.5, 300.0),
                );
                c.num(
                    p("hybrid.efficiency"),
                    &h.efficiency,
                    (0.5, 1.0),
                    (0.8, 0.98),
                );
                if let Some(e) = &h.exhaust_recovery_kw {
                    c.num(
                        p("hybrid.exhaust_recovery_kw"),
                        e,
                        (0.0, 500.0),
                        (0.0, 120.0),
                    );
                }
            }
            if let Some(b) = boost_share {
                c.num(p("boost_share"), b, (0.0, 0.8), (0.15, 0.5));
            }
            if let Some(t) = spool_s {
                c.num(p("spool_s"), t, (0.0, 5.0), (0.1, 1.2));
            }
            check_engine_layout(
                c,
                base,
                cylinders.as_ref(),
                layout.as_ref(),
                bank_angle_deg.as_ref(),
                firing_order.as_ref(),
                firing_angles_deg.as_ref(),
                left_bank.as_ref(),
            );
            c.num(p("idle_rpm"), idle_rpm, (100.0, 5000.0), (500.0, 1200.0));
            c.num(
                p("redline_rpm"),
                redline_rpm,
                (1000.0, 25000.0),
                (4000.0, 9500.0),
            );
            if idle_rpm.v >= redline_rpm.v {
                c.err(p("redline_rpm"), "redline must be above idle");
            }
            c.num(p("inertia_kgm2"), inertia_kgm2, (0.001, 10.0), (0.05, 0.6));
            c.num(
                p("peak_efficiency"),
                peak_efficiency,
                (0.01, 0.65),
                (0.2, 0.45),
            );
            c.num(
                p("fuel_energy_mj_per_kg"),
                fuel_energy_mj_per_kg,
                (1.0, 150.0),
                (40.0, 48.0),
            );
            if let Some(m) = mass_kg {
                c.num(p("mass_kg"), m, (1.0, 5000.0), (50.0, 400.0));
            }
            if let Some(d) = displacement_l {
                c.num(p("displacement_l"), d, (0.02, 30.0), (0.6, 8.5));
            }
            let path = p("torque_curve");
            c.prov(&path, &torque_curve.prov);
            let pts = &torque_curve.points;
            if pts.len() < 2 {
                c.err(&path, "needs at least two [rpm, Nm] points");
            } else if pts.len() > MAX_TORQUE_CURVE_POINTS {
                c.err(
                    &path,
                    format!(
                        "has {} points; at most {MAX_TORQUE_CURVE_POINTS} are allowed",
                        pts.len()
                    ),
                );
            } else {
                if pts.windows(2).any(|w| w[1][0] <= w[0][0]) {
                    c.err(&path, "rpm values must strictly increase");
                }
                if pts
                    .iter()
                    .any(|[r, t]| !r.is_finite() || !t.is_finite() || *t < 0.0)
                {
                    c.err(
                        &path,
                        "every point needs a finite rpm and a torque of 0 or more",
                    );
                }
                if pts[0][0] > idle_rpm.v + 1.0 || pts[pts.len() - 1][0] < redline_rpm.v - 1.0 {
                    c.warn(
                        &path,
                        "curve should cover idle to redline; values outside it are held flat",
                    );
                }
                let peak_kw = pts
                    .iter()
                    .map(|[r, t]| r * t * std::f64::consts::TAU / 60.0 / 1000.0)
                    .fold(0.0, f64::max);
                if peak_kw > 1500.0 {
                    c.warn(
                        &path,
                        format!("peak power {peak_kw:.0} kW is far beyond road cars"),
                    );
                }
            }
        }
        Component::Transmission {
            gear_ratios,
            reverse_ratio,
            efficiency,
            shift_time_s,
        } => {
            let path = p("gear_ratios");
            c.prov(&path, &gear_ratios.prov);
            let g = &gear_ratios.v;
            if g.is_empty() {
                c.err(&path, "needs at least one forward gear");
            } else if g.len() > MAX_GEARS {
                c.err(
                    &path,
                    format!("has {} gears; at most {MAX_GEARS} are allowed", g.len()),
                );
            } else if g.len() > 12 {
                c.warn(&path, format!("{} gears is unusual", g.len()));
            }
            if g.len() <= MAX_GEARS {
                if g.iter().any(|r| !r.is_finite() || *r <= 0.0) {
                    c.err(&path, "ratios must be positive");
                }
                if g.windows(2).any(|w| w[1] >= w[0]) {
                    c.err(&path, "ratios must decrease from first gear up");
                }
            }
            c.num(p("reverse_ratio"), reverse_ratio, (0.1, 20.0), (2.5, 5.5));
            c.num(p("efficiency"), efficiency, (0.3, 1.0), (0.85, 0.99));
            c.num(p("shift_time_s"), shift_time_s, (0.0, 5.0), (0.02, 1.0));
        }
        Component::Differential {
            final_drive,
            kind,
            locking,
            ..
        } => {
            c.num(p("final_drive"), final_drive, (0.5, 20.0), (2.0, 5.5));
            c.prov(&p("kind"), &kind.prov);
            match (kind.v, locking) {
                (DiffKind::LimitedSlip, None) => {
                    c.err(p("locking"), "a limited-slip diff needs a locking value")
                }
                (_, Some(l)) => c.num(p("locking"), l, (0.0, 1.0), (0.0, 1.0)),
                _ => {}
            }
        }
        Component::Tyre {
            width_mm,
            aspect_pct,
            rim_in,
            peak_mu,
            peak_mu_long,
            rolling_resistance,
            wheel_inertia_kgm2,
            nominal_load_n,
            load_sensitivity,
            shape,
            relaxation_length_long_m,
            relaxation_length_lat_m,
            camber_stiffness_ratio,
            tread_depth_mm,
            ..
        } => {
            if let Some(q) = tread_depth_mm {
                c.num(p("tread_depth_mm"), q, (0.0, 30.0), (0.0, 10.0));
            }
            c.num(
                p("nominal_load_n"),
                nominal_load_n,
                (100.0, 100000.0),
                (1500.0, 8000.0),
            );
            c.num(
                p("load_sensitivity"),
                load_sensitivity,
                (0.0, 0.9),
                (0.05, 0.35),
            );
            c.num(p("width_mm"), width_mm, (50.0, 600.0), (145.0, 355.0));
            c.num(p("aspect_pct"), aspect_pct, (10.0, 120.0), (25.0, 80.0));
            c.num(p("rim_in"), rim_in, (8.0, 30.0), (13.0, 22.0));
            c.num(p("peak_mu"), peak_mu, (0.1, 3.0), (0.7, 1.6));
            if let Some(m) = peak_mu_long {
                c.num(p("peak_mu_long"), m, (0.1, 3.0), (0.7, 1.8));
            }
            c.num(
                p("rolling_resistance"),
                rolling_resistance,
                (0.0005, 0.1),
                (0.006, 0.02),
            );
            c.num(
                p("wheel_inertia_kgm2"),
                wheel_inertia_kgm2,
                (0.05, 20.0),
                (0.4, 3.0),
            );
            if let Some(q) = relaxation_length_long_m {
                c.num(p("relaxation_length_long_m"), q, (0.01, 3.0), (0.05, 0.5));
            }
            if let Some(q) = camber_stiffness_ratio {
                c.num(p("camber_stiffness_ratio"), q, (0.0, 1.0), (0.03, 0.25));
            }
            if let Some(q) = relaxation_length_lat_m {
                c.num(p("relaxation_length_lat_m"), q, (0.02, 5.0), (0.15, 1.2));
            }
            let path = p("shape");
            c.prov(&path, &shape.prov);
            for (name, [b, cc, e]) in [("long_bce", shape.long_bce), ("lat_bce", shape.lat_bce)] {
                if !(b > 0.0 && b < 50.0 && cc > 0.5 && cc < 3.0 && e <= 1.0 && e > -10.0) {
                    c.err(
                        format!("{path}.{name}"),
                        "expected B in (0, 50), C in (0.5, 3), E in (-10, 1]",
                    );
                }
            }
        }
        Component::Suspension {
            design,
            spring_rate_n_per_m,
            damper_bump_ns_per_m,
            damper_rebound_ns_per_m,
            anti_roll_bar_n_per_m,
            travel_m,
            roll_centre_height_m,
            anti_pitch_pct,
            static_camber_deg,
            roll_camber,
            ..
        } => {
            c.prov(&p("design"), &design.prov);
            if let Some(q) = roll_centre_height_m {
                c.num(p("roll_centre_height_m"), q, (-0.3, 1.0), (-0.05, 0.25));
            }
            if let Some(q) = anti_pitch_pct {
                c.num(p("anti_pitch_pct"), q, (-50.0, 150.0), (0.0, 70.0));
            }
            if let Some(q) = static_camber_deg {
                c.num(p("static_camber_deg"), q, (-10.0, 5.0), (-3.5, 0.5));
            }
            if let Some(q) = roll_camber {
                c.num(p("roll_camber"), q, (-0.5, 1.5), (0.2, 1.0));
            }
            c.num(
                p("spring_rate_n_per_m"),
                spring_rate_n_per_m,
                (1000.0, 1.0e6),
                (12000.0, 120000.0),
            );
            c.num(
                p("damper_bump_ns_per_m"),
                damper_bump_ns_per_m,
                (0.0, 1.0e5),
                (500.0, 8000.0),
            );
            c.num(
                p("damper_rebound_ns_per_m"),
                damper_rebound_ns_per_m,
                (0.0, 1.0e5),
                (800.0, 12000.0),
            );
            c.num(
                p("anti_roll_bar_n_per_m"),
                anti_roll_bar_n_per_m,
                (0.0, 1.0e6),
                (0.0, 80000.0),
            );
            c.num(p("travel_m"), travel_m, (0.01, 1.0), (0.08, 0.3));
        }
        Component::Brakes {
            disc_diameter_mm,
            max_torque_nm,
            ..
        } => {
            c.num(
                p("disc_diameter_mm"),
                disc_diameter_mm,
                (50.0, 600.0),
                (200.0, 420.0),
            );
            c.num(
                p("max_torque_nm"),
                max_torque_nm,
                (0.0, 50000.0),
                (500.0, 8000.0),
            );
        }
        Component::Steering {
            ratio,
            lock_to_lock_turns,
        } => {
            c.num(p("ratio"), ratio, (1.0, 40.0), (10.0, 20.0));
            c.num(
                p("lock_to_lock_turns"),
                lock_to_lock_turns,
                (0.2, 10.0),
                (1.5, 4.0),
            );
            let max_deg = lock_to_lock_turns.v / 2.0 * 360.0 / ratio.v;
            if max_deg > 60.0 {
                c.warn(
                    p("ratio"),
                    format!("gives {max_deg:.0} degrees of wheel lock, more than real cars"),
                );
            }
        }
        Component::Body {
            mass_kg,
            front_weight_share,
            cg_height_m,
            wheelbase_m,
            track_front_m,
            track_rear_m,
            length_m,
            width_m,
            height_m,
            yaw_inertia_kgm2,
            roll_inertia_kgm2,
            pitch_inertia_kgm2,
            ..
        } => {
            c.num(
                p("roll_inertia_kgm2"),
                roll_inertia_kgm2,
                (1.0, 1.0e6),
                (150.0, 2000.0),
            );
            c.num(
                p("pitch_inertia_kgm2"),
                pitch_inertia_kgm2,
                (1.0, 1.0e6),
                (500.0, 8000.0),
            );
            c.num(p("mass_kg"), mass_kg, (10.0, 100000.0), (500.0, 3500.0));
            c.num(
                p("front_weight_share"),
                front_weight_share,
                (0.01, 0.99),
                (0.35, 0.65),
            );
            c.num(p("cg_height_m"), cg_height_m, (0.01, 5.0), (0.25, 0.8));
            c.num(p("wheelbase_m"), wheelbase_m, (0.3, 20.0), (2.0, 3.5));
            c.num(p("track_front_m"), track_front_m, (0.3, 5.0), (1.2, 1.8));
            c.num(p("track_rear_m"), track_rear_m, (0.3, 5.0), (1.2, 1.8));
            c.num(p("length_m"), length_m, (0.5, 30.0), (3.0, 5.5));
            c.num(p("width_m"), width_m, (0.3, 6.0), (1.5, 2.1));
            c.num(p("height_m"), height_m, (0.3, 6.0), (1.0, 2.0));
            c.num(
                p("yaw_inertia_kgm2"),
                yaw_inertia_kgm2,
                (1.0, 1.0e6),
                (500.0, 8000.0),
            );
            if wheelbase_m.v >= length_m.v {
                c.err(p("wheelbase_m"), "wheelbase must be shorter than the body");
            }
            if track_front_m.v.max(track_rear_m.v) > width_m.v {
                c.err(p("track_front_m"), "track must be narrower than the body");
            }
            if cg_height_m.v >= height_m.v {
                c.err(
                    p("cg_height_m"),
                    "centre of gravity must be lower than the roof",
                );
            }
            // A uniform box is a rough upper bound for yaw inertia; far above it usually means a units mistake.
            let boxed = mass_kg.v * (length_m.v.powi(2) + width_m.v.powi(2)) / 12.0;
            if yaw_inertia_kgm2.v > boxed * 1.5 || yaw_inertia_kgm2.v < boxed * 0.3 {
                c.warn(
                    p("yaw_inertia_kgm2"),
                    format!(
                        "expected roughly {:.0} to {:.0} for this size and mass",
                        boxed * 0.3,
                        boxed * 1.5
                    ),
                );
            }
        }
        Component::Exhaust {
            header,
            mass_kg,
            torque_scale,
            sound,
        } => {
            c.prov(&p("header"), &header.prov);
            c.num(p("mass_kg"), mass_kg, (0.5, 200.0), (5.0, 40.0));
            c.num(p("torque_scale"), torque_scale, (0.5, 1.3), (0.9, 1.08));
            let path = p("sound");
            c.prov(&path, &sound.prov);
            for (name, v, lo, hi) in [
                ("loudness", sound.loudness, 0.2, 4.0),
                ("muffling", sound.muffling, 0.0, 1.0),
                ("resonance_hz", sound.resonance_hz, 20.0, 400.0),
                ("crackle", sound.crackle, 0.0, 1.0),
            ] {
                c.report.ranges.push(Range {
                    path: format!("{path}.{name}"),
                    hard: (lo, hi),
                    usual: (lo, hi),
                });
                if !(v.is_finite() && v >= lo && v <= hi) {
                    c.err(
                        format!("{path}.{name}"),
                        format!("{v} is outside {lo} to {hi}"),
                    );
                }
            }
        }
        Component::Aero {
            drag_coefficient,
            frontal_area_m2,
            lift_area_front_m2,
            lift_area_rear_m2,
            ride_height_m,
            ride_height_gain,
        } => {
            match (ride_height_m, ride_height_gain) {
                (Some(h), Some(g)) => {
                    c.num(p("ride_height_m"), h, (0.005, 0.5), (0.02, 0.2));
                    c.num(p("ride_height_gain"), g, (0.0, 3.0), (0.0, 1.5));
                }
                (None, None) => {}
                _ => c.err(
                    p("ride_height_m"),
                    "ride_height_m and ride_height_gain go together",
                ),
            }
            c.num(
                p("drag_coefficient"),
                drag_coefficient,
                (0.01, 2.5),
                (0.2, 0.5),
            );
            c.num(
                p("frontal_area_m2"),
                frontal_area_m2,
                (0.1, 20.0),
                (1.6, 3.0),
            );
            c.num(
                p("lift_area_front_m2"),
                lift_area_front_m2,
                (-20.0, 5.0),
                (-1.5, 0.5),
            );
            c.num(
                p("lift_area_rear_m2"),
                lift_area_rear_m2,
                (-20.0, 5.0),
                (-1.5, 0.5),
            );
        }
    }
}

fn check_sources<'a>(c: &mut Ctx<'a>, sources: &'a [Source]) {
    let mut seen = HashSet::new();
    for (i, s) in sources.iter().enumerate() {
        if !seen.insert(s.id.as_str()) {
            c.err(
                format!("sources[{i}]"),
                format!("duplicate source id \"{}\"", s.id),
            );
        }
        if s.title.trim().is_empty() {
            c.err(format!("sources[{i}].title"), "needs a title");
        }
    }
    c.sources = seen;
}

fn check_id(c: &mut Ctx, id: &str) {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        && !id.starts_with('-');
    if !ok {
        c.err("id", "use lowercase letters, digits and dashes (max 64)");
    }
}

/// Engine layout fields only affect the sound, but they must describe a real engine.
#[allow(clippy::too_many_arguments)]
fn check_engine_layout(
    c: &mut Ctx,
    base: &str,
    cylinders: Option<&Q<u32>>,
    layout: Option<&Q<EngineLayout>>,
    bank_angle: Option<&Q>,
    firing_order: Option<&Q<Vec<u32>>>,
    firing_angles: Option<&Q<Vec<f64>>>,
    left_bank: Option<&Q<Vec<u32>>>,
) {
    let p = |f: &str| format!("{base}.{f}");
    if let Some(n) = cylinders {
        c.prov(&p("cylinders"), &n.prov);
        if n.v == 0 || n.v > 16 {
            c.err(
                p("cylinders"),
                format!("{} cylinders: expected 1 to 16", n.v),
            );
        }
    }
    if let Some(l) = layout {
        c.prov(&p("layout"), &l.prov);
        if l.v == EngineLayout::V && bank_angle.is_none() {
            c.warn(
                p("bank_angle_deg"),
                "a V engine should give its bank angle; 90° is assumed",
            );
        }
    }
    if let Some(b) = bank_angle {
        c.num(p("bank_angle_deg"), b, (10.0, 180.0), (15.0, 180.0));
    }
    let n = cylinders.map(|q| q.v);
    if let Some(f) = firing_order {
        c.prov(&p("firing_order"), &f.prov);
        let mut seen: Vec<u32> = f.v.clone();
        seen.sort_unstable();
        seen.dedup();
        let count = n.unwrap_or(f.v.len() as u32);
        if seen.len() != f.v.len()
            || f.v.len() as u32 != count
            || f.v.iter().any(|&x| x == 0 || x > count)
        {
            c.err(
                p("firing_order"),
                format!("must list each cylinder 1 to {count} exactly once"),
            );
        }
    }
    if let Some(a) = firing_angles {
        c.prov(&p("firing_angles_deg"), &a.prov);
        let len = firing_order.map(|f| f.v.len()).or(n.map(|n| n as usize));
        if Some(a.v.len()) != len {
            c.err(
                p("firing_angles_deg"),
                "needs one angle per cylinder in firing_order",
            );
        }
        if a.v
            .iter()
            .any(|x| !x.is_finite() || *x < 0.0 || *x >= 720.0)
            || a.v.windows(2).any(|w| w[1] <= w[0])
        {
            c.err(
                p("firing_angles_deg"),
                "angles must increase, from 0 to below 720",
            );
        }
    }
    if let Some(l) = left_bank {
        c.prov(&p("left_bank"), &l.prov);
        let count = n.unwrap_or(0);
        if l.v.iter().any(|&x| x == 0 || x > count) {
            c.err(
                p("left_bank"),
                format!("cylinder numbers must be 1 to {count}"),
            );
        }
    }
}

/// Validate a complete vehicle.
pub fn validate_vehicle(v: &Vehicle) -> Report {
    let mut c = Ctx {
        report: Report::default(),
        sources: HashSet::new(),
    };
    if v.format != FORMAT {
        c.err(
            "format",
            format!("expected \"{FORMAT}\", found \"{}\"", v.format),
        );
    }
    check_id(&mut c, &v.id);
    check_sources(&mut c, &v.sources);

    let mut count: HashMap<String, usize> = HashMap::new();
    for comp in &v.components {
        let slot = comp.slot();
        *count.entry(slot.clone()).or_default() += 1;
        check_component(&mut c, &format!("components[{slot}]"), comp);
    }
    for slot in OPTIONAL_SLOTS {
        if count.get(slot).copied().unwrap_or(0) > 1 {
            c.err(
                format!("components[{slot}]"),
                "more than one component fills this slot",
            );
        }
    }
    for slot in CAR_SLOTS {
        match count.get(slot).copied().unwrap_or(0) {
            0 => c.err(format!("components[{slot}]"), "missing"),
            1 => {}
            n => c.err(
                format!("components[{slot}]"),
                format!("{n} components fill this slot; expected one"),
            ),
        }
    }

    check_whole_vehicle(&mut c, v);

    for (i, r) in v.reference_performance.iter().enumerate() {
        let path = format!("reference_performance[{i}]");
        if !(r.v.is_finite() && r.v > 0.0) {
            c.err(&path, "value must be positive");
        }
        if !c.sources.contains(r.src.as_str()) {
            c.err(
                &path,
                format!("source \"{}\" is not listed in sources", r.src),
            );
        }
    }
    c.report
}

/// Cross-component checks that only make sense on a whole vehicle.
fn check_whole_vehicle(c: &mut Ctx, v: &Vehicle) {
    let (Some(Component::Body { mass_kg, .. }), Some(Component::Engine { torque_curve, .. })) =
        (v.component("body"), v.component("engine"))
    else {
        return;
    };
    let peak_w = torque_curve
        .points
        .iter()
        .map(|[r, t]| r * t * std::f64::consts::TAU / 60.0)
        .fold(0.0, f64::max);
    let w_per_kg = peak_w / mass_kg.v;
    if w_per_kg > 1500.0 {
        c.warn(
            "components",
            format!("{w_per_kg:.0} W/kg power-to-weight is beyond any road car"),
        );
    }
    // The springs must hold the car up within their travel.
    if let Some(Component::Body {
        front_weight_share, ..
    }) = v.component("body")
    {
        for (slot, share) in [
            ("suspension.front", front_weight_share.v),
            ("suspension.rear", 1.0 - front_weight_share.v),
        ] {
            if let Some(Component::Suspension {
                spring_rate_n_per_m: k,
                travel_m,
                ..
            }) = v.component(slot)
            {
                let sag = mass_kg.v * share / 2.0 * 9.81 / k.v;
                let path = format!("components[{slot}].spring_rate_n_per_m");
                if sag >= travel_m.v {
                    c.err(path, format!("springs sag {sag:.3} m under the car's weight, more than the {:.3} m of travel", travel_m.v));
                } else if sag > travel_m.v * 0.8 {
                    c.warn(
                        path,
                        format!("springs sag {sag:.3} m at rest, leaving little bump travel"),
                    );
                }
            }
        }
    }
}

/// Validate a part file on its own.
pub fn validate_part(p: &Part) -> Report {
    let mut c = Ctx {
        report: Report::default(),
        sources: HashSet::new(),
    };
    if p.format != PART_FORMAT {
        c.err(
            "format",
            format!("expected \"{PART_FORMAT}\", found \"{}\"", p.format),
        );
    }
    check_id(&mut c, &p.id);
    check_sources(&mut c, &p.sources);
    let slot = p.component.slot();
    check_component(&mut c, &format!("component[{slot}]"), &p.component);
    c.report
}

/// The number ranges the validator checks, as Markdown: one table per component type, from the reports of files
/// that between them use the fields to document. The part kit ships this so tools can stay in range.
pub fn ranges_markdown(reports: &[Report]) -> String {
    let mut types: Vec<(String, Vec<(String, Range)>)> = Vec::new();
    for r in reports {
        for range in &r.ranges {
            let rest = range
                .path
                .strip_prefix("components[")
                .or_else(|| range.path.strip_prefix("component["))
                .unwrap_or(&range.path);
            let Some((slot, field)) = rest.split_once("].") else {
                continue;
            };
            let kind = slot.split('.').next().unwrap_or(slot).to_string();
            let i = match types.iter().position(|(k, _)| *k == kind) {
                Some(i) => i,
                None => {
                    types.push((kind, Vec::new()));
                    types.len() - 1
                }
            };
            if !types[i].1.iter().any(|(f, _)| f == field) {
                types[i].1.push((field.to_string(), range.clone()));
            }
        }
    }
    let n = |x: f64| format!("{x}");
    let mut s = String::new();
    for (kind, fields) in types {
        s += &format!("## `{kind}`\n\n| Field | Possible (error outside) | Usual for road cars (warning outside) |\n|---|---|---|\n");
        for (f, r) in fields {
            let usual = if r.usual == r.hard {
                "same".to_string()
            } else {
                format!("{} to {}", n(r.usual.0), n(r.usual.1))
            };
            s += &format!("| `{f}` | {} to {} | {usual} |\n", n(r.hard.0), n(r.hard.1));
        }
        s += "\n";
    }
    s
}
