//! A driving session on a track (or the endless road): the physics world, lap timing and the numbers the HUD shows.
//! Plain Rust so it can be tested natively; `lib.rs` wraps it for JavaScript.

use std::sync::{Arc, RwLock};

use apex_sim::{
    Controls, EndlessGround, EnergyLedger, Environment, Footprint, Kick, Mode, TrackGround,
    VehicleId, World, WorldSnapshot,
};
use apex_spec::{CentrePoint, Endless, Track, Vehicle};

use crate::laps::LapClock;
use crate::race::{condition_for, grid_pose, Assists, Learned, Race, RaceConfig};

/// Number of floats in [`Session::state`]. The layout is documented on that method.
pub const STATE_LEN: usize = 84;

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
    /// Cars, vans, lorries, buses and autos on the road.
    traffic: crate::traffic::Traffic,
    /// Cows, rockfall and trains.
    events: crate::events::Events,
}

/// A session's moving state, to wind it back (online races replay ticks after a collision; see `SimCore::kick`).
#[derive(Clone, Debug)]
pub struct SessionSnapshot {
    world: WorldSnapshot,
    spin: [f64; 4],
    controls: Controls,
    clock: LapClock,
    top_speed_kmh: f64,
    fuel_before_reset_l: f64,
    ledger_before_reset: EnergyLedger,
}

pub struct Session {
    world: World,
    car: VehicleId,
    spec: Vehicle,
    mode: Mode,
    /// The track (none on the endless road), for races to build their course from.
    track: Option<Track>,
    line: Vec<CentrePoint>,
    half_width: f64,
    spin: [f64; 4],
    controls: Controls,
    clock: LapClock,
    top_speed_kmh: f64,
    /// Just reset: brakes held on until the player presses the throttle or brake.
    held: bool,
    fuel_before_reset_l: f64,
    /// The energy books of the run before the last reset (a reset clears the car's own ledger).
    ledger_before_reset: EnergyLedger,
    endless: Option<EndlessRun>,
    /// A race against computer drivers, or a drift event (see [`crate::race`]).
    race: Option<Box<Race>>,
    /// Driver aids chosen in the settings (offline only), applied over the mode's own.
    assists: Option<Assists>,
    /// What the driver feels (for force feedback and the camera); not part of the physics.
    feel: Feel,
}

/// Smoothed accelerations and the steering's self-aligning pull, for force feedback and camera motion.
#[derive(Clone, Copy, Debug, Default)]
struct Feel {
    vel: apex_sim::DVec3,
    /// Body-frame accelerations, m/s²: forward, left, up (up high-passed, so only bumps show).
    long: f64,
    lat: f64,
    bump: f64,
    vert: f64,
    ready: bool,
}

impl Feel {
    fn update(&mut self, v: &apex_sim::Vehicle, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let vel = v.body.vel;
        if !self.ready {
            self.vel = vel;
            self.ready = true;
            return;
        }
        let acc = (vel - self.vel) / dt;
        self.vel = vel;
        let r = v.body.rot;
        let (f, l, u) = (
            r * apex_sim::DVec3::X,
            r * apex_sim::DVec3::Y,
            r * apex_sim::DVec3::Z,
        );
        // About 80 ms of smoothing: what a driver's body feels, not the solver's step-to-step noise.
        let k = (dt / 0.08).min(1.0);
        self.long += (acc.dot(f) - self.long) * k;
        self.lat += (acc.dot(l) - self.lat) * k;
        let up = acc.dot(u);
        // Bumps: vertical acceleration minus its slow average.
        self.vert += (up - self.vert) * (dt / 0.3).min(1.0);
        self.bump += ((up - self.vert) - self.bump) * (dt / 0.02).min(1.0);
    }
}

/// The steering's self-aligning torque from the front tyres, scaled so about 1 is a firm pull: their side force
/// times its trail (caster plus a pneumatic trail that shrinks to nothing as the tyre slides). It goes light at
/// the limit, which is the cue a real wheel gives. Positive turns the wheel left.
pub fn aligning_pull(v: &apex_sim::Vehicle) -> f64 {
    const CASTER_TRAIL: f64 = 0.02;
    const PNEUMATIC_TRAIL: f64 = 0.035;
    let mut torque = 0.0;
    let mut load = 0.0;
    for i in 0..2 {
        let w = &v.wheels[i];
        let peak = v.params.corners[i].tyre.peak_tan_alpha.max(1e-3);
        let used = (w.slip_angle.tan().abs() / peak).min(1.5);
        let trail = CASTER_TRAIL + PNEUMATIC_TRAIL * (1.0 - used).max(-0.15);
        torque -= w.fy * trail;
        load += w.load;
    }
    // A full-grip corner on this car's front tyres pulls about 1.
    let scale = (load * 0.9 * (CASTER_TRAIL + PNEUMATIC_TRAIL * 0.5)).max(1.0);
    (torque / scale).clamp(-1.5, 1.5)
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
        let terrain = Arc::new(apex_spec::Terrain::new(track));
        Self::from_parts(spec, track, line, terrain, mode)
    }

    /// Like [`Session::new`], reusing a pre-built shared [`apex_spec::Terrain`] across sessions.
    pub fn with_terrain(
        spec: Vehicle,
        track: &Track,
        terrain: Arc<apex_spec::Terrain>,
        mode: Mode,
    ) -> Result<Self, String> {
        let line = track.centreline(2.0);
        if line.is_empty() {
            return Err("track has no centreline".into());
        }
        Self::from_parts(spec, track, line, terrain, mode)
    }

    fn from_parts(
        spec: Vehicle,
        track: &Track,
        line: Vec<CentrePoint>,
        terrain: Arc<apex_spec::Terrain>,
        mode: Mode,
    ) -> Result<Self, String> {
        let mut world = World::new(
            Box::new(TrackGround::from_terrain(terrain)),
            Environment::default(),
        );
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
            track: Some(track.clone()),
            line,
            half_width: track.width_m / 2.0,
            spin: [0.0; 4],
            controls: Controls::default(),
            clock: LapClock::new(index),
            top_speed_kmh: 0.0,
            fuel_before_reset_l: 0.0,
            held: false,
            ledger_before_reset: EnergyLedger::default(),
            endless: None,
            race: None,
            assists: None,
            feel: Feel::default(),
        }
        .with_condition())
    }

    /// A session on the endless road generated from `seed`. No laps: the HUD counts distance instead.
    pub fn new_endless(spec: Vehicle, seed: u64, mode: Mode) -> Result<Self, String> {
        let mut road = Endless::new(seed);
        // The page decides junctions (it sees the car first) and tells this copy, so both stay the same world.
        road.set_auto(false);
        road.ensure(ENDLESS_AHEAD);
        Self::on_road(spec, road, seed, mode)
    }

    /// A session in the open world of `seed` (see [`Endless::world`]), starting out of its first city.
    pub fn new_world(spec: Vehicle, seed: u64, mode: Mode) -> Result<Self, String> {
        Self::on_road(spec, Endless::world(seed), seed, mode)
    }

    fn on_road(spec: Vehicle, road: Endless, seed: u64, mode: Mode) -> Result<Self, String> {
        let (start, heading) = road.start().ok_or("no road")?;
        let road = Arc::new(RwLock::new(road));
        let mut world = World::new(
            Box::new(EndlessGround::new(road.clone())),
            Environment::default(),
        );
        let car = world
            .add_spec(&spec, mode, start.pos[0], start.pos[1], heading)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            world,
            car,
            spec,
            mode,
            track: None,
            line: Vec::new(),
            half_width: apex_spec::endless::ROAD_WIDTH / 2.0,
            spin: [0.0; 4],
            controls: Controls::default(),
            clock: LapClock::new(0),
            top_speed_kmh: 0.0,
            fuel_before_reset_l: 0.0,
            held: false,
            ledger_before_reset: EnergyLedger::default(),
            endless: Some(EndlessRun {
                road,
                s: start.s,
                furthest: start.s,
                traffic: crate::traffic::Traffic::new(seed),
                events: crate::events::Events::new(seed),
            }),
            race: None,
            assists: None,
            feel: Feel::default(),
        }
        .with_condition())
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

    /// Move the endless road's traffic on and bump the car with anything it touches.
    fn traffic_step(&mut self, dt: f64) {
        let fp = self.footprint();
        let Some(run) = self.endless.as_mut() else {
            return;
        };
        let road = run.road.read().unwrap_or_else(|e| e.into_inner());
        let bump = run
            .events
            .step(dt, &road, self.world.vehicle(self.car), fp, run.s);
        run.traffic.blocks = run.events.blocks();
        let kick = run
            .traffic
            .step(dt, &road, self.world.vehicle(self.car), fp, run.s);
        let v = self.world.vehicle(self.car);
        let f = v.forward();
        let fwd = apex_sim::DVec3::new(f.x, f.y, 0.0).normalize_or(apex_sim::DVec3::X);
        let draft = run
            .traffic
            .slipstream(&road, v.body.pos, fwd, fp.half_length);
        drop(road);
        self.world.vehicle_mut(self.car).slipstream = draft;
        for k in [bump, kick].into_iter().flatten() {
            self.apply_kick(&k);
        }
    }

    /// Endless mode's traffic for the renderer (see [`crate::traffic::Traffic::state`]); empty on a circuit.
    pub fn traffic_state(&self) -> Vec<f32> {
        self.endless.as_ref().map_or(Vec::new(), |run| {
            let road = run.road.read().unwrap_or_else(|e| e.into_inner());
            let mut out = run.traffic.state(&road);
            out.extend(run.events.state(&road));
            out
        })
    }

    /// Endless mode's roadside events (cows, rockfall, trains); `None` on a circuit.
    pub fn events_mut(&mut self) -> Option<&mut crate::events::Events> {
        self.endless.as_mut().map(|r| &mut r.events)
    }

    /// Something that has just come up on the road ahead, to tell the driver once.
    pub fn take_news(&mut self) -> Option<&'static str> {
        self.endless.as_mut().and_then(|r| r.events.take_news())
    }

    /// Endless mode's traffic (`None` on a circuit).
    pub fn traffic(&self) -> Option<&crate::traffic::Traffic> {
        self.endless.as_ref().map(|r| &r.traffic)
    }

    pub fn traffic_mut(&mut self) -> Option<&mut crate::traffic::Traffic> {
        self.endless.as_mut().map(|r| &mut r.traffic)
    }

    /// Follow the car along the endless road, generate more ahead of it and forget what is far behind.
    fn endless_progress(&mut self) {
        let p = self.world.vehicle(self.car).body.pos;
        let Some(run) = self.endless.as_mut() else {
            return;
        };
        // The open world: load the roads round the car and drive the nearest (its distances are its own).
        {
            let mut r = run.road.write().unwrap_or_else(|e| e.into_inner());
            if r.is_world() {
                let before = r.main_id();
                r.aim(p.x, p.y);
                if r.main_id() != before {
                    if let Some(s) = r.locate(p.x, p.y, 1e5) {
                        run.s = s;
                        run.furthest = s;
                    }
                }
            }
        }
        // Near the car's last place on the road, so a car between two legs of a hairpin flight stays on its own.
        let found = run
            .road
            .read()
            .ok()
            .and_then(|r| r.locate_near(p.x, p.y, 200.0, run.s));
        if let Some(s) = found {
            run.s = s;
            run.furthest = run.furthest.max(s);
        }
        let mut r = run.road.write().unwrap_or_else(|e| e.into_inner());
        r.ensure(run.furthest + ENDLESS_AHEAD);
        // Everything that shapes the ground around the car is known (a hairpin flight ahead may double back).
        r.ensure_x(p.x + 200.0);
        r.trim(run.s.min(run.furthest) - ENDLESS_BEHIND);
    }

    pub fn save(&self) -> SessionSnapshot {
        SessionSnapshot {
            world: self.world.snapshot(),
            spin: self.spin,
            controls: self.controls,
            clock: self.clock.clone(),
            top_speed_kmh: self.top_speed_kmh,
            fuel_before_reset_l: self.fuel_before_reset_l,
            ledger_before_reset: self.ledger_before_reset.clone(),
        }
    }

    pub fn restore(&mut self, s: &SessionSnapshot) {
        self.world.restore(&s.world);
        self.spin = s.spin;
        self.controls = s.controls;
        self.clock.clone_from(&s.clock);
        self.top_speed_kmh = s.top_speed_kmh;
        self.fuel_before_reset_l = s.fuel_before_reset_l;
        self.ledger_before_reset.clone_from(&s.ledger_before_reset);
    }

    /// Apply a contact with another car.
    pub fn apply_kick(&mut self, k: &Kick) {
        let env = self.world.env;
        let v = self.world.vehicle_mut(self.car);
        v.apply_kick(k, &env);
        let rot = v.body.rot;
        v.condition.hit(k, rot);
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
        let mut controls = self.controls;
        if self.held {
            if controls.throttle > 0.05 || controls.brake > 0.05 {
                self.held = false;
            } else {
                controls.brake = 1.0;
            }
        }
        if let Some(race) = self.race.as_mut() {
            race.before_step(&mut self.world, self.car, &self.clock, &mut controls, dt);
        }
        self.world.set_controls(self.car, controls);
        self.world.step(dt);
        // A last line of defence: should the car's state ever stop being real numbers, put it back on the
        // road rather than leave a broken car the player can't recover.
        let b = &self.world.vehicle(self.car).body;
        if !(b.pos.is_finite() && b.vel.is_finite() && b.ang_vel.is_finite()) {
            self.reset_to_track();
        }
        // Gear requests are one-shot.
        self.controls.shift_up = false;
        self.controls.shift_down = false;
        let v = self.world.vehicle(self.car);
        for (i, w) in v.wheels.iter().enumerate() {
            self.spin[i] = (self.spin[i] + w.omega * dt) % std::f64::consts::TAU;
        }
        self.top_speed_kmh = self.top_speed_kmh.max(v.speed() * 3.6);
        self.feel.update(v, dt);
        if self.endless.is_some() {
            self.endless_progress();
            self.traffic_step(dt);
        } else {
            self.track_progress();
            if let Some(race) = self.race.as_mut() {
                race.after_step(&mut self.world, self.car, &mut self.clock, dt);
            }
        }
    }

    /// Follow the car along the centreline and time laps at the start line.
    fn track_progress(&mut self) {
        let p = self.world.vehicle(self.car).body.pos;
        self.clock
            .update(p.x, p.y, &self.line, self.half_width, self.world.time);
    }

    /// Put the car back on the centreline, facing the right way, at rest. The current lap stops counting.
    /// Move the car to its place on a starting grid (online races): two abreast, staggered, 8 m between rows,
    /// slot 0 at the front on the left. Call before the first step.
    pub fn grid_slot(&mut self, slot: usize) {
        if self.line.is_empty() {
            return;
        }
        let (x, y, heading, index) = grid_pose(&self.line, self.half_width, slot);
        self.world.place_vehicle(self.car, x, y, heading);
        self.clock.index = index;
    }

    pub fn reset_to_track(&mut self) {
        let energy = &self.world.vehicle(self.car).energy;
        self.fuel_before_reset_l += energy.fuel_litres();
        self.ledger_before_reset.add(energy);
        if let Some(run) = &self.endless {
            let p = run.road.read().ok().and_then(|r| r.at(run.s));
            if let Some(c) = p {
                self.world.place_vehicle_at(
                    self.car,
                    c.pos[0],
                    c.pos[1],
                    c.z,
                    c.dir[1].atan2(c.dir[0]),
                );
                self.settle_after_reset();
            }
            return;
        }
        if self.line.is_empty() {
            return;
        }
        let c = self.line[self.clock.index % self.line.len()];
        self.world
            .place_vehicle_at(self.car, c.pos[0], c.pos[1], c.z, c.dir[1].atan2(c.dir[0]));
        self.settle_after_reset();
        self.clock.valid = false;
    }

    /// The open world: move the car to the road nearest `(x, y)` (world m), facing along it, settled and held on
    /// its brakes (fast travel from the map). The roads there are loaded first; the traffic starts afresh. False off
    /// the open world or with no road within reach.
    pub fn travel(&mut self, x: f64, y: f64) -> bool {
        let Some(run) = self.endless.as_mut() else {
            return false;
        };
        let p = {
            let mut r = run.road.write().unwrap_or_else(|e| e.into_inner());
            if !r.is_world() {
                return false;
            }
            r.aim(x, y);
            let Some(s) = r.locate(x, y, 20_000.0) else {
                return false;
            };
            // Roads end at a city's middle: start a little way out, facing along the road away from its end.
            let pts = r.line().points();
            let (lo, hi) = match (pts.front(), pts.back()) {
                (Some(a), Some(b)) => (a.s, b.s),
                _ => return false,
            };
            let room = (0.25 * (hi - lo)).min(80.0);
            let s = s.clamp(lo + room, hi - room);
            // Face the longer way on: towards the nearer end the car would meet a dead end within a few seconds.
            let back = hi - s < s - lo;
            run.s = s;
            run.furthest = s;
            r.at(s).map(|c| (c, back))
        };
        let Some((c, back)) = p else { return false };
        let heading = c.dir[1].atan2(c.dir[0]) + if back { std::f64::consts::PI } else { 0.0 };
        let seed = (x.to_bits() ^ y.to_bits().rotate_left(17)) | 1;
        run.traffic = crate::traffic::Traffic::new(seed);
        run.events = crate::events::Events::new(seed);
        self.world
            .place_vehicle_at(self.car, c.pos[0], c.pos[1], c.z, heading);
        self.settle_after_reset();
        true
    }

    /// After a reset: the car settled on its springs and held on its brakes until the player drives off (so it
    /// stays completely still, even on a hill).
    fn settle_after_reset(&mut self) {
        self.world.settle_vehicle(self.car);
        self.held = true;
        // What led to the reset (a stuck throttle, a gear request) doesn't carry over.
        self.controls = Controls::default();
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        let v = self.world.vehicle_mut(self.car);
        v.set_mode(mode);
        v.condition.enable(condition_for(mode, 0.0));
        if let Some(a) = self.assists {
            a.apply(&mut self.world.vehicle_mut(self.car).settings);
        }
    }

    /// The tyre and damage model each mode runs: Realistic and Sandbox warm and wear the tyres and let damage
    /// hurt the car; Fun keeps tyres in their window and damage only shows.
    fn with_condition(mut self) -> Self {
        let model = condition_for(self.mode, 0.0);
        self.world.vehicle_mut(self.car).condition.enable(model);
        self
    }

    /// Driver aids chosen in the settings, over the mode's own (not used online, where the mode decides).
    /// Water on the road, 0 dry to 1 soaked. Set it before [`Session::start_race`], so the field plans for it.
    pub fn set_wetness(&mut self, wetness: f64) {
        self.world.env.wetness = wetness.clamp(0.0, 1.0);
    }

    pub fn set_assists(&mut self, a: Option<Assists>) {
        self.assists = a;
        let mode = self.mode;
        let v = self.world.vehicle_mut(self.car);
        v.settings = mode.settings();
        if let Some(a) = a {
            a.apply(&mut v.settings);
        }
    }

    /// Start a race on this track (see [`crate::race`]): the computer drivers join the grid and the lights come
    /// on. Answers what the field learned while practising, to keep for next time.
    pub fn start_race(&mut self, cfg: RaceConfig) -> Result<Learned, String> {
        let Some(track) = self.track.as_ref() else {
            return Err("races need a track".into());
        };
        let wear = cfg.tyre_wear();
        let v = self.world.vehicle_mut(self.car);
        v.condition.enable(condition_for(self.mode, wear));
        let race = Race::new(&mut self.world, self.car, &self.spec, self.mode, track, cfg)?;
        let slot = race.player_slot();
        let learned = race.learned();
        self.race = Some(Box::new(race));
        self.grid_slot(slot);
        if let Some(r) = self.race.as_mut() {
            r.fuel_up(&mut self.world, self.car);
        }
        self.clock = LapClock::new(self.clock.index);
        self.top_speed_kmh = 0.0;
        self.fuel_before_reset_l = 0.0;
        self.ledger_before_reset = EnergyLedger::default();
        Ok(learned)
    }

    pub fn race(&self) -> Option<&Race> {
        self.race.as_deref()
    }

    /// Race numbers for the HUD (see [`Race::state`]); empty when there is no race.
    pub fn race_state(&self) -> Vec<f32> {
        self.race
            .as_ref()
            .map(|r| r.state(&self.world, self.car, &self.clock))
            .unwrap_or_default()
    }

    /// The standings and results as JSON (see [`Race::results_json`]).
    pub fn race_json(&self) -> String {
        self.race
            .as_ref()
            .map(|r| r.results_json(&self.world, &self.clock).to_string())
            .unwrap_or_else(|| "null".into())
    }

    pub fn spec(&self) -> &Vehicle {
        &self.spec
    }

    pub fn lap(&self) -> u32 {
        self.clock.lap
    }

    pub fn completed_laps(&self) -> &[f64] {
        &self.clock.laps
    }

    pub fn best_lap(&self) -> Option<f64> {
        self.clock.best
    }

    /// How far round the current lap the car is, 0 to 1.
    pub fn progress(&self) -> f64 {
        if self.line.is_empty() {
            return 0.0;
        }
        self.clock.index as f64 / self.line.len() as f64
    }

    pub fn centreline(&self) -> &[CentrePoint] {
        &self.line
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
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
    /// | 64 | slipstream: share of aero drag taken away, 0-0.6 |
    /// | 65 | hottest brake disc, °C |
    /// | 66 | weakest brake's bite, share of full (cold or faded brakes below 1) |
    /// | 82 | water over the ground under the deepest wheel, m (0 on dry land) |
    /// | 83 | engine drowned: its intake is under water (1) or not (0) |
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
        let c = &self.clock;
        s[30] = c.lap as f32;
        s[31] = if c.lap > 0 {
            (self.world.time - c.lap_start) as f32
        } else {
            0.0
        };
        s[32] = c.best.map_or(-1.0, |x| x as f32);
        s[33] = c.last.map_or(-1.0, |x| x as f32);
        s[34] = self.world.time as f32;
        s[35] = v.energy.litres_per_100km().map_or(-1.0, |x| x as f32);
        s[36] = (self.fuel_before_reset_l + v.energy.fuel_litres()) as f32;
        s[37] = self.top_speed_kmh as f32;
        s[38] = if c.valid { 1.0 } else { 0.0 };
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
        // What the driver feels: the wheel's pull, road texture, and accelerations in g.
        s[50] = aligning_pull(v) as f32;
        s[51] = (0.5 * (v.wheels[0].compression_rate.abs() + v.wheels[1].compression_rate.abs()))
            as f32;
        let g = 9.81;
        s[52] = (self.feel.lat / g) as f32;
        s[53] = (self.feel.long / g) as f32;
        s[54] = (self.feel.bump / g) as f32;
        s[55] = if v.wheels.iter().all(|w| w.contact) {
            1.0
        } else {
            0.0
        };
        // Per wheel, for smoke, dust and spray: how fast the tyre slides over the ground (m/s), and what the
        // ground is (0 road, 1 kerb, 2 grass, 3 sand or gravel).
        for i in 0..4 {
            let c = &v.params.corners[i];
            let w = &v.wheels[i];
            let centre =
                b.to_world(c.mount - apex_sim::DVec3::Z * (c.suspension.travel - w.compression));
            let hit = self.world.ground.sample_at(centre.x, centre.y, centre.z);
            s[60 + i] = match hit.surface.rolling {
                r if r < 1.2 => 0.0,
                r if r < 2.0 => 1.0,
                r if r < 5.0 => 2.0,
                _ => 3.0,
            };
            if !w.contact {
                continue;
            }
            let vc = b.point_velocity(centre);
            let fwd = b.rot * apex_sim::DVec3::new(w.steer.cos(), w.steer.sin(), 0.0);
            let fwd = apex_sim::DVec3::new(fwd.x, fwd.y, 0.0).normalize_or_zero();
            let flat = apex_sim::DVec3::new(vc.x, vc.y, 0.0);
            let v_long = flat.dot(fwd);
            let v_lat = (flat - fwd * v_long).length();
            s[56 + i] = (w.omega * c.tyre.radius - v_long).hypot(v_lat) as f32;
        }
        // Slipstream and brakes, for the HUD: share of drag the air ahead takes away, the hottest brake disc, °C,
        // and the weakest brake's bite (1 in its working range).
        s[64] = v.slipstream as f32;
        s[65] = v
            .condition
            .brake_temp_c
            .iter()
            .copied()
            .fold(f64::MIN, f64::max) as f32;
        s[66] = (0..4)
            .map(|i| v.condition.brake_scale(i, v.params.corners[i].disc))
            .fold(1.0, f64::min) as f32;
        // The run's energy books, MJ (km for distance), for the dawn card: where the fuel's energy went.
        let e = self.run_ledger();
        let mj = |j: f64| (j / 1e6) as f32;
        s[68] = mj(e.fuel_j);
        s[69] = mj(e.crank_work_j + e.engine_braking_j);
        s[70] = mj(e.aero_drag_j);
        s[71] = mj(e.rolling_j);
        s[72] = mj(e.brakes_j);
        s[73] = mj(e.tyre_slip_j);
        s[74] = mj(e.drivetrain_j + e.clutch_j);
        s[75] = mj(e.engine_braking_j);
        s[76] = mj(e.dampers_j + e.body_ground_j + e.aero_lift_j + e.water_j);
        s[77] = (e.distance_m / 1000.0) as f32;
        // Hybrid: energy the generator caught under braking, energy the motor gave the crank, and how full the
        // store is (-1 without one).
        s[78] = mj(e.harvest_j);
        s[79] = mj(e.electric_j);
        s[80] = v
            .params
            .engine
            .hybrid
            .as_ref()
            .map_or(-1.0, |h| (v.powertrain.store_j / h.store_j) as f32);
        // Share of the tyres' load on the front axle, for the weight-transfer lesson.
        let total: f64 = v.wheels.iter().map(|w| w.load).sum();
        s[81] = if total > 1.0 {
            ((v.wheels[0].load + v.wheels[1].load) / total) as f32
        } else {
            0.0
        };
        // Rivers and lakes: how deep the car is in, and whether the water has reached the engine's intake.
        s[82] = v.water_depth as f32;
        s[83] = if v.drowned { 1.0 } else { 0.0 };
        s
    }

    /// Endless mode: decide junction `id`, taking its branch if `branch` (see [`apex_spec::endless::Endless::take`]).
    pub fn choose_fork(&mut self, id: i64, branch: bool) -> bool {
        self.endless
            .as_ref()
            .and_then(|run| run.road.write().ok().map(|mut r| r.take(id, branch)))
            .unwrap_or(false)
    }

    /// The whole run's energy books, across resets.
    pub fn run_ledger(&self) -> EnergyLedger {
        let mut e = self.ledger_before_reset.clone();
        e.add(&self.world.vehicle(self.car).energy);
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_energy_books_survive_a_reset() {
        let spec = apex_spec::parse_vehicle(crate::MX5).unwrap();
        let mut session = Session::new_endless(spec, 42, Mode::Fun).unwrap();
        session.set_controls(Controls {
            throttle: 1.0,
            ..Default::default()
        });
        for _ in 0..600 {
            session.step(1.0 / 120.0);
        }
        let before = session.run_ledger();
        assert!(before.fuel_j > 0.0 && before.distance_m > 1.0);
        session.reset_to_track();
        let after = session.run_ledger();
        assert!((after.fuel_j - before.fuel_j).abs() < 1.0);
        assert!((after.distance_m - before.distance_m).abs() < 1e-6);
        let s = session.state();
        assert!((s[68] as f64 - before.fuel_j / 1e6).abs() < 1e-3);
        assert!(s[69] > 0.0 && s[68] > s[69]);
    }

    #[test]
    fn grid_slot_on_endless_session_is_a_safe_noop() {
        let spec = apex_spec::parse_vehicle(crate::MX5).unwrap();
        let mut session = Session::new_endless(spec, 42, Mode::Fun).unwrap();
        let before = session.world().vehicles()[0].body.pos;
        session.grid_slot(0);
        session.grid_slot(7);
        session.step(1.0 / 60.0);
        let after = session.world().vehicles()[0].body.pos;
        assert!(after.is_finite());
        assert!((after - before).length() < 1.0);
    }

    #[test]
    fn suzuka_bridge_surface_uses_3d_height() {
        let suzuka = apex_spec::parse_track(include_str!("../../../tracks/suzuka.json")).unwrap();
        let line = suzuka.centreline(2.0);
        let top = line
            .iter()
            .max_by(|a, b| a.z.total_cmp(&b.z))
            .expect("suzuka has a bridge");
        let spec = apex_spec::parse_vehicle(crate::MX5).unwrap();
        let mut session = Session::new(spec, &suzuka, Mode::Realistic).unwrap();
        let heading = top.dir[1].atan2(top.dir[0]);
        let car = session.car;
        session
            .world_mut()
            .place_vehicle_at(car, top.pos[0], top.pos[1], top.z, heading);
        let st = session.state();
        for i in 0..4 {
            assert_eq!(
                st[60 + i],
                0.0,
                "wheel {i} on bridge deck should see asphalt"
            );
        }
    }
}
