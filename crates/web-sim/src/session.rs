//! A driving session on a track (or the endless road): the physics world, lap timing and the numbers the HUD shows.
//! Plain Rust so it can be tested natively; `lib.rs` wraps it for JavaScript.

use std::sync::{Arc, RwLock};

use apex_sim::{
    Controls, EndlessGround, Environment, Footprint, Kick, Mode, TrackGround, VehicleId, World,
    WorldSnapshot,
};
use apex_spec::{CentrePoint, Endless, Track, Vehicle};

/// Number of floats in [`Session::state`]. The layout is documented on that method.
pub const STATE_LEN: usize = 50;

/// How far ahead of the car the endless road is generated, and how far behind it is kept, m.
const ENDLESS_AHEAD: f64 = 1500.0;
const ENDLESS_BEHIND: f64 = 2500.0;

/// Endless mode: the generated road and how far along it the car has got.
struct EndlessRun {
    road: Arc<RwLock<Endless>>,
    /// Distance along the road of the car, m.
    s: f64,
    /// Furthest the car has been along the road, m.
    furthest: f64,
}

/// A session's moving state, to wind it back (online races replay ticks after a collision; see `SimCore::kick`).
#[derive(Clone, Debug)]
pub struct SessionSnapshot {
    world: WorldSnapshot,
    index: usize,
    spin: [f64; 4],
    controls: Controls,
    lap: u32,
    lap_start: f64,
    best: Option<f64>,
    last: Option<f64>,
    laps: Vec<f64>,
    lap_valid: bool,
    top_speed_kmh: f64,
    fuel_before_reset_l: f64,
}

pub struct Session {
    world: World,
    car: VehicleId,
    spec: Vehicle,
    mode: Mode,
    line: Vec<CentrePoint>,
    half_width: f64,
    index: usize,
    spin: [f64; 4],
    controls: Controls,
    // Lap timing.
    lap: u32,
    lap_start: f64,
    best: Option<f64>,
    last: Option<f64>,
    laps: Vec<f64>,
    lap_valid: bool,
    top_speed_kmh: f64,
    fuel_before_reset_l: f64,
    endless: Option<EndlessRun>,
}

pub fn parse_mode(name: &str) -> Mode {
    match name {
        "realistic" => Mode::Realistic,
        "sandbox" => Mode::Sandbox,
        _ => Mode::Fun,
    }
}

impl Session {
    pub fn new(spec: Vehicle, track: &Track, mode: Mode) -> Result<Self, String> {
        let line = track.centreline(2.0);
        if line.is_empty() {
            return Err("track has no centreline".into());
        }
        let mut world = World::new(Box::new(TrackGround::new(track)), Environment::default());
        // Start a car length behind the line, so the first crossing starts lap 1.
        let s = line[0];
        let (x, y) = (s.pos[0] - s.dir[0] * 6.0, s.pos[1] - s.dir[1] * 6.0);
        let car = world
            .add_spec(&spec, mode, x, y, s.dir[1].atan2(s.dir[0]))
            .map_err(|e| e.to_string())?;
        let index = line.len() - 3;
        Ok(Self {
            world,
            car,
            spec,
            mode,
            line,
            half_width: track.width_m / 2.0,
            index,
            spin: [0.0; 4],
            controls: Controls::default(),
            lap: 0,
            lap_start: 0.0,
            best: None,
            last: None,
            laps: Vec::new(),
            lap_valid: true,
            top_speed_kmh: 0.0,
            fuel_before_reset_l: 0.0,
            endless: None,
        })
    }

    /// A session on the endless road generated from `seed`. No laps: the HUD counts distance instead.
    pub fn new_endless(spec: Vehicle, seed: u64, mode: Mode) -> Result<Self, String> {
        let mut road = Endless::new(seed);
        road.ensure(ENDLESS_AHEAD);
        let start = road.at(20.0).ok_or("no road")?;
        let road = Arc::new(RwLock::new(road));
        let mut world = World::new(
            Box::new(EndlessGround::new(road.clone())),
            Environment::default(),
        );
        let car = world
            .add_spec(
                &spec,
                mode,
                start.pos[0],
                start.pos[1],
                start.dir[1].atan2(start.dir[0]),
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            world,
            car,
            spec,
            mode,
            line: Vec::new(),
            half_width: apex_spec::endless::ROAD_WIDTH / 2.0,
            index: 0,
            spin: [0.0; 4],
            controls: Controls::default(),
            lap: 0,
            lap_start: 0.0,
            best: None,
            last: None,
            laps: Vec::new(),
            lap_valid: true,
            top_speed_kmh: 0.0,
            fuel_before_reset_l: 0.0,
            endless: Some(EndlessRun {
                road,
                s: 20.0,
                furthest: 20.0,
            }),
        })
    }

    /// Distance along the endless road, m (`None` on a circuit).
    pub fn road_distance(&self) -> Option<f64> {
        self.endless.as_ref().map(|e| e.s)
    }

    /// The endless road's point `s` metres from the start, if it is generated (`None` on a circuit).
    pub fn road_point(&self, s: f64) -> Option<apex_spec::endless::RoadPoint> {
        let run = self.endless.as_ref()?;
        run.road.read().ok()?.at(s)
    }

    /// Follow the car along the endless road, generate more ahead of it and forget what is far behind.
    fn endless_progress(&mut self) {
        let p = self.world.vehicle(self.car).body.pos;
        let Some(run) = self.endless.as_mut() else {
            return;
        };
        let found = run.road.read().ok().and_then(|r| r.locate(p.x, p.y, 200.0));
        if let Some(s) = found {
            run.s = s;
            run.furthest = run.furthest.max(s);
        }
        let mut r = run.road.write().unwrap_or_else(|e| e.into_inner());
        r.ensure(run.furthest + ENDLESS_AHEAD);
        r.trim(run.s.min(run.furthest) - ENDLESS_BEHIND);
    }

    pub fn save(&self) -> SessionSnapshot {
        SessionSnapshot {
            world: self.world.snapshot(),
            index: self.index,
            spin: self.spin,
            controls: self.controls,
            lap: self.lap,
            lap_start: self.lap_start,
            best: self.best,
            last: self.last,
            laps: self.laps.clone(),
            lap_valid: self.lap_valid,
            top_speed_kmh: self.top_speed_kmh,
            fuel_before_reset_l: self.fuel_before_reset_l,
        }
    }

    pub fn restore(&mut self, s: &SessionSnapshot) {
        self.world.restore(&s.world);
        self.index = s.index;
        self.spin = s.spin;
        self.controls = s.controls;
        self.lap = s.lap;
        self.lap_start = s.lap_start;
        self.best = s.best;
        self.last = s.last;
        self.laps.clone_from(&s.laps);
        self.lap_valid = s.lap_valid;
        self.top_speed_kmh = s.top_speed_kmh;
        self.fuel_before_reset_l = s.fuel_before_reset_l;
    }

    /// Apply a contact with another car.
    pub fn apply_kick(&mut self, k: &Kick) {
        let env = self.world.env;
        self.world.vehicle_mut(self.car).apply_kick(k, &env);
    }

    /// The car's footprint for contacts.
    pub fn footprint(&self) -> Footprint {
        Footprint::from_spec(&self.spec).unwrap_or(Footprint {
            half_length: 2.0,
            half_width: 0.9,
        })
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_controls(&mut self, c: Controls) {
        self.controls = c;
    }

    /// Advance the simulation by `dt` seconds of real time (run in fixed 1 ms substeps).
    pub fn step(&mut self, dt: f64) {
        let dt = dt.clamp(0.0, 0.1);
        self.world.set_controls(self.car, self.controls);
        self.world.step(dt);
        // Gear requests are one-shot.
        self.controls.shift_up = false;
        self.controls.shift_down = false;
        let v = self.world.vehicle(self.car);
        for (i, w) in v.wheels.iter().enumerate() {
            self.spin[i] = (self.spin[i] + w.omega * dt) % std::f64::consts::TAU;
        }
        self.top_speed_kmh = self.top_speed_kmh.max(v.speed() * 3.6);
        if self.endless.is_some() {
            self.endless_progress();
        } else {
            self.track_progress();
        }
    }

    /// Follow the car along the centreline and time laps at the start line.
    fn track_progress(&mut self) {
        let p = self.world.vehicle(self.car).body.pos;
        let n = self.line.len();
        let dist = |i: usize| {
            let q = self.line[i % n].pos;
            (q[0] - p.x).hypot(q[1] - p.y)
        };
        let before = self.index;
        let mut best = before;
        for k in 1..40 {
            for i in [before + k, before + n - k] {
                if dist(i) < dist(best) {
                    best = i;
                }
            }
        }
        let best = best % n;
        self.index = best;
        if dist(best) > self.half_width + 4.0 {
            self.lap_valid = false;
        }
        // Crossing the line forwards: the index wraps from the end of the lap to its start.
        if before > n * 3 / 4 && best < n / 4 {
            let now = self.world.time;
            if self.lap > 0 {
                let t = now - self.lap_start;
                self.last = Some(t);
                self.laps.push(if self.lap_valid { t } else { -t });
                if self.lap_valid && self.best.is_none_or(|b| t < b) {
                    self.best = Some(t);
                }
            }
            self.lap += 1;
            self.lap_start = now;
            self.lap_valid = true;
        } else if before < n / 4 && best > n * 3 / 4 && self.lap > 0 {
            // Reversed over the line: that lap no longer counts.
            self.lap_valid = false;
        }
    }

    /// Put the car back on the centreline, facing the right way, at rest. The current lap stops counting.
    /// Move the car to its place on a starting grid (online races): two abreast, staggered, 8 m between rows,
    /// slot 0 at the front on the left. Call before the first step.
    pub fn grid_slot(&mut self, slot: usize) {
        let n = self.line.len();
        let s = self.line[0];
        let back = 6.0 + 8.0 * (slot / 2) as f64 + 4.0 * (slot % 2) as f64;
        let side = if slot % 2 == 0 { 1.0 } else { -1.0 } * self.half_width * 0.45;
        let (x, y) = (
            s.pos[0] - s.dir[0] * back - s.dir[1] * side,
            s.pos[1] - s.dir[1] * back + s.dir[0] * side,
        );
        self.world
            .place_vehicle(self.car, x, y, s.dir[1].atan2(s.dir[0]));
        self.index = (n - 1 - (back / 2.0) as usize % n) % n;
    }

    pub fn reset_to_track(&mut self) {
        let fuel = self.world.vehicle(self.car).energy.fuel_litres();
        self.fuel_before_reset_l += fuel;
        if let Some(run) = &self.endless {
            let p = run.road.read().ok().and_then(|r| r.at(run.s));
            if let Some(c) = p {
                self.world
                    .place_vehicle(self.car, c.pos[0], c.pos[1], c.dir[1].atan2(c.dir[0]));
            }
            return;
        }
        let c = self.line[self.index];
        self.world
            .place_vehicle(self.car, c.pos[0], c.pos[1], c.dir[1].atan2(c.dir[0]));
        self.lap_valid = false;
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.world.vehicle_mut(self.car).set_mode(mode);
    }

    pub fn spec(&self) -> &Vehicle {
        &self.spec
    }

    pub fn lap(&self) -> u32 {
        self.lap
    }

    pub fn completed_laps(&self) -> &[f64] {
        &self.laps
    }

    pub fn best_lap(&self) -> Option<f64> {
        self.best
    }

    /// How far round the current lap the car is, 0 to 1.
    pub fn progress(&self) -> f64 {
        if self.line.is_empty() {
            return 0.0;
        }
        self.index as f64 / self.line.len() as f64
    }

    pub fn centreline(&self) -> &[CentrePoint] {
        &self.line
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// Everything the renderer and HUD need each frame, as a flat array:
    ///
    /// | Index | Value |
    /// |---|---|
    /// | 0-2 | body position, m |
    /// | 3-6 | body rotation, quaternion x y z w |
    /// | 7-26 | per wheel FL FR RL RR: centre x y z in the body frame, spin angle, steer angle |
    /// | 27 | speed, km/h |
    /// | 28 | engine rpm |
    /// | 29 | gear (0 neutral, -1 reverse) |
    /// | 30 | current lap (0 before the first crossing) |
    /// | 31 | current lap time, s |
    /// | 32 | best lap, s (-1 none) |
    /// | 33 | last lap, s (-1 none) |
    /// | 34 | simulation time, s |
    /// | 35 | fuel use, L/100 km since the start (-1 not yet) |
    /// | 36 | fuel used, L |
    /// | 37 | top speed, km/h |
    /// | 38 | current lap valid (1/0) |
    /// | 39-42 | grip used per tyre, 0-1+ |
    /// | 43 | throttle reaching the engine, 0-1 |
    /// | 44 | brake pedal, 0-1 |
    /// | 45 | ABS active (1/0) |
    /// | 46 | traction control cutting power (1/0) |
    /// | 47 | redline rpm |
    /// | 48 | endless road: distance along it, m (-1 on a circuit) |
    /// | 49 | endless road: furthest reached, m (-1 on a circuit) |
    pub fn state(&self) -> [f32; STATE_LEN] {
        let v = self.world.vehicle(self.car);
        let t = v.telemetry();
        let mut s = [0f32; STATE_LEN];
        let b = &v.body;
        s[0..3].copy_from_slice(&[b.pos.x as f32, b.pos.y as f32, b.pos.z as f32]);
        s[3..7].copy_from_slice(&[
            b.rot.x as f32,
            b.rot.y as f32,
            b.rot.z as f32,
            b.rot.w as f32,
        ]);
        for i in 0..4 {
            let c = &v.params.corners[i];
            let w = &v.wheels[i];
            let centre = c.mount - apex_sim::DVec3::Z * (c.suspension.travel - w.compression);
            let o = 7 + i * 5;
            s[o..o + 5].copy_from_slice(&[
                centre.x as f32,
                centre.y as f32,
                centre.z as f32,
                self.spin[i] as f32,
                w.steer as f32,
            ]);
            let mu = c.tyre.peak_mu.max(c.tyre.peak_mu_long) * v.settings.grip_scale;
            s[39 + i] = if w.load > 1.0 {
                (w.fx.hypot(w.fy) / (mu * w.load)) as f32
            } else {
                0.0
            };
        }
        s[27] = t.speed_kmh as f32;
        s[28] = t.engine_rpm as f32;
        s[29] = t.gear as f32;
        s[30] = self.lap as f32;
        s[31] = if self.lap > 0 {
            (self.world.time - self.lap_start) as f32
        } else {
            0.0
        };
        s[32] = self.best.map_or(-1.0, |x| x as f32);
        s[33] = self.last.map_or(-1.0, |x| x as f32);
        s[34] = self.world.time as f32;
        s[35] = v.energy.litres_per_100km().map_or(-1.0, |x| x as f32);
        s[36] = (self.fuel_before_reset_l + v.energy.fuel_litres()) as f32;
        s[37] = self.top_speed_kmh as f32;
        s[38] = if self.lap_valid { 1.0 } else { 0.0 };
        s[43] = v.powertrain.effective_throttle as f32;
        s[44] = v.controls.brake as f32;
        s[45] = if v.wheels.iter().any(|w| w.abs_scale < 0.99) {
            1.0
        } else {
            0.0
        };
        s[46] = if v.traction_control_active() {
            1.0
        } else {
            0.0
        };
        s[47] = v.params.engine.redline_rpm as f32;
        s[48] = self.endless.as_ref().map_or(-1.0, |e| e.s as f32);
        s[49] = self.endless.as_ref().map_or(-1.0, |e| e.furthest as f32);
        s
    }
}
