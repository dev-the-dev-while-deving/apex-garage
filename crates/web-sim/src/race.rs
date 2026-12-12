//! Races against computer drivers, and the other event formats.
//!
//! - **Sprint**: a standing start from a grid, first past the flag after the laps wins.
//! - **Elimination**: every time the leader starts a new lap, the last car is out; the last two race the final lap.
//! - **Drift**: alone on track, scored on angle and speed while sliding (see [`Drift`]).
//! - **Endurance**: a long race on limited fuel with faster tyre wear, so everyone must stop in the pit box (on the
//!   right, just past the start line) for fuel and tyres.
//! - **Time trial**: no race, just the clock (the session's normal laps).
//!
//! The computer drivers ([`apex_sim::ai`]) drive the same car as the player (a one-make race) on the same physics,
//! with the automatic gearbox and anti-lock and traction aids. Before the first race on a track they practise
//! a few laps to learn where the car's grip ends; the page keeps what they learned ([`Learned`]) so later races
//! start at once. Cars collide, and contacts dent them ([`apex_sim::condition`]).

use apex_sim::ai::{ai_vehicle, AiDriver, Course, PitStop, Rival, Rng, Skill};
use apex_sim::racing_line::CarLimits;
use apex_sim::{
    contact, ConditionModel, Controls, Footprint, Mode, ModeSettings, VehicleId, World,
};
use apex_spec::{CentrePoint, Track, Vehicle as Spec};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::laps::{Crossing, LapClock};

/// Most computer drivers in one race.
pub const MAX_OPPONENTS: usize = 11;
/// From the grid forming to the lights going out, s.
pub const COUNTDOWN: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    TimeTrial,
    #[default]
    Sprint,
    Elimination,
    Drift,
    Endurance,
}

/// What the page asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RaceConfig {
    pub format: Format,
    pub laps: u32,
    pub opponents: usize,
    /// 0 (easy) to 1 (hard).
    pub difficulty: f64,
    /// The player's starting place, 0 on pole; `None` starts at the back.
    pub grid_slot: Option<usize>,
    pub seed: u64,
    /// Tyre wear as a multiple of real wear; `None` uses the format's (1x, or 4x for endurance).
    pub wear: Option<f64>,
    /// What the field learned on this track before (from [`Race::learned`]); skips practice.
    pub learned: Option<Learned>,
}

impl Default for RaceConfig {
    fn default() -> Self {
        Self {
            format: Format::Sprint,
            laps: 3,
            opponents: 5,
            difficulty: 0.5,
            grid_slot: None,
            seed: 1,
            wear: None,
            learned: None,
        }
    }
}

impl RaceConfig {
    pub fn tyre_wear(&self) -> f64 {
        self.wear.unwrap_or(match self.format {
            Format::Endurance => 4.0,
            _ => 1.0,
        })
    }

    fn opponents(&self) -> usize {
        match self.format {
            Format::TimeTrial | Format::Drift => 0,
            _ => self.opponents.min(MAX_OPPONENTS),
        }
    }

    fn laps(&self, field: usize) -> u32 {
        match self.format {
            // One car out per lap, the last two race the final lap.
            Format::Elimination => (field as u32).saturating_sub(1).max(1),
            _ => self.laps.clamp(1, 200),
        }
    }
}

/// What the computer drivers learned in practice on one track in one car, to skip practice next time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Learned {
    /// Speed multiplier per course point (see [`Course::limit`]).
    pub limit: Vec<f32>,
    /// Fuel a lap at race pace, L.
    pub fuel_per_lap: f64,
}

/// Driver aids the player chose, over the mode's own.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assists {
    pub abs: bool,
    pub traction_control: bool,
    pub stability_control: bool,
    pub auto_shift: bool,
    /// Less steering lock at speed (keyboard and touch).
    pub steering_aid: bool,
}

impl Assists {
    pub fn apply(&self, s: &mut ModeSettings) {
        s.abs = self.abs;
        s.traction_control = self.traction_control;
        s.stability_control = self.stability_control;
        s.auto_shift = self.auto_shift;
        s.speed_sensitive_steering = self.steering_aid;
    }
}

/// The tyre and damage model for a mode, with tyre wear at `wear` times real wear (0 for none).
pub fn condition_for(mode: Mode, wear: f64) -> ConditionModel {
    match mode {
        Mode::Fun => ConditionModel {
            tyre_heat: false,
            tyre_wear: wear * 0.5,
            flat_spots: false,
            damage: true,
            mechanical_damage: false,
            brake_heat: true,
        },
        Mode::Realistic | Mode::Sandbox => ConditionModel {
            tyre_heat: true,
            tyre_wear: wear,
            flat_spots: true,
            damage: true,
            mechanical_damage: true,
            brake_heat: true,
        },
    }
}

/// Where grid slot `slot` is: two abreast, staggered, 8 m between rows, slot 0 at the front on the left, the first
/// row 6 m behind the line. Answers x, y, heading and the nearest centreline point.
pub fn grid_pose(line: &[CentrePoint], half_width: f64, slot: usize) -> (f64, f64, f64, usize) {
    let n = line.len();
    if n == 0 {
        return (0.0, 0.0, 0.0, 0);
    }
    let s = line[0];
    let back = 6.0 + 8.0 * (slot / 2) as f64 + 4.0 * (slot % 2) as f64;
    let side = if slot.is_multiple_of(2) { 1.0 } else { -1.0 } * half_width * 0.45;
    let (x, y) = (
        s.pos[0] - s.dir[0] * back - s.dir[1] * side,
        s.pos[1] - s.dir[1] * back + s.dir[0] * side,
    );
    let index = (n - 1 - (back / 2.0) as usize % n) % n;
    (x, y, s.dir[1].atan2(s.dir[0]), index)
}

/// Names for the computer drivers (made up).
const NAMES: [&str; 12] = [
    "R. VANCE",
    "M. OKAFOR",
    "L. BRANDT",
    "S. TANAKA",
    "J. MORELL",
    "A. KOVAC",
    "D. ASHFORD",
    "N. QUINTERO",
    "E. LINDQVIST",
    "P. DUBOIS",
    "K. MENSAH",
    "T. HALLORAN",
];
/// Paint for the computer drivers' cars.
const PAINTS: [[f32; 3]; 12] = [
    [0.2, 0.45, 0.95],
    [0.95, 0.75, 0.15],
    [0.2, 0.75, 0.35],
    [0.9, 0.9, 0.92],
    [0.6, 0.3, 0.85],
    [0.95, 0.45, 0.1],
    [0.1, 0.75, 0.8],
    [0.15, 0.15, 0.17],
    [0.85, 0.2, 0.45],
    [0.55, 0.6, 0.2],
    [0.35, 0.25, 0.15],
    [0.7, 0.85, 1.0],
];

/// Drift scoring. Sliding at more than 10° above 30 km/h scores the angle times the speed, multiplied by a
/// multiplier that grows the longer the slide chain lasts (up to x5). A chain is banked 1.5 s after the car
/// straightens up; leaving the asphalt, spinning (past 100°) or hitting someone loses it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drift {
    pub score: f64,
    /// Points in the chain not yet banked.
    pub chain: f64,
    pub multiplier: f64,
    /// Current slip angle, degrees.
    pub angle: f64,
    pub best_chain: f64,
    chain_time: f64,
    idle: f64,
    /// Set for a moment when a chain is lost, for the HUD.
    pub lost: f64,
}

impl Drift {
    pub fn update(&mut self, car: &apex_sim::Vehicle, on_track: bool, hit: bool, dt: f64) {
        let fwd = car.forward();
        let left = car.body.rot * apex_sim::DVec3::Y;
        let v = car.body.vel;
        let (vx, vy) = (v.dot(fwd), v.dot(left));
        let speed = vx.hypot(vy);
        let angle = if speed > 3.0 {
            vy.atan2(vx).to_degrees().abs()
        } else {
            0.0
        };
        self.angle = angle;
        self.lost = (self.lost - dt).max(0.0);
        let spun = speed > 5.0 && angle > 100.0;
        if (spun || !on_track || hit) && self.chain > 0.0 {
            self.chain = 0.0;
            self.chain_time = 0.0;
            self.multiplier = 1.0;
            self.lost = 1.5;
            return;
        }
        let drifting =
            on_track && speed > 30.0 / 3.6 && (10.0..=100.0).contains(&angle) && vx > 0.0;
        if drifting {
            self.idle = 0.0;
            self.chain_time += dt;
            self.multiplier = (1.0 + (self.chain_time / 2.0).floor() * 0.5).min(5.0);
            self.chain += dt * speed * 3.6 * angle / 10.0 * self.multiplier;
        } else {
            self.idle += dt;
            if self.idle > 1.5 && self.chain > 0.0 {
                self.score += self.chain;
                self.best_chain = self.best_chain.max(self.chain);
                self.chain = 0.0;
                self.chain_time = 0.0;
                self.multiplier = 1.0;
            }
        }
        if self.multiplier < 1.0 {
            self.multiplier = 1.0;
        }
    }

    /// Bank whatever is in the chain (the event ended).
    pub fn bank(&mut self) {
        self.score += self.chain;
        self.best_chain = self.best_chain.max(self.chain);
        self.chain = 0.0;
    }
}

/// One car in the race other than the player's.
#[derive(Clone, Debug)]
pub struct Entrant {
    pub id: VehicleId,
    pub name: String,
    pub paint: [f32; 3],
    pub driver: AiDriver,
    pub clock: LapClock,
    /// Race time at the finish, s.
    pub finish: Option<f64>,
    /// Eliminated as the leader started this lap.
    pub out: Option<u32>,
    pub stops: u32,
    /// Seconds of pit service left (0: not in service).
    pub service: f64,
    /// Waiting to be put back on the track (the place was occupied).
    pub needs_reset: bool,
    /// Fuel this car burns in a lap of the race, L: learnt lap by lap (traffic and pace change it).
    pub burn: f64,
    /// Fuel burnt by the last crossing of the line, L.
    pub burnt_at_line: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// On the grid, lights coming on.
    Countdown,
    Green,
    /// The player has finished (or is out).
    Finished,
}

#[derive(Clone, Debug)]
pub struct Race {
    pub cfg: RaceConfig,
    pub format: Format,
    pub laps: u32,
    pub phase: Phase,
    /// World time the lights went out, s.
    pub green_at: f64,
    pub course: Course,
    pub rivals: Vec<Entrant>,
    player_slot: usize,
    footprint: Footprint,
    /// The pit box (endurance).
    pub pit_box: PitStop,
    pub fuel_per_lap: f64,
    tank: f64,
    pub drift: Drift,
    /// The player's finish (race time), elimination lap, pit stops and service left.
    pub player_finish: Option<f64>,
    pub player_out: Option<u32>,
    pub player_stops: u32,
    pub player_service: f64,
    /// The lap of the player's last stop (one stop a lap).
    player_stop_lap: u32,
    /// The leader's lap when the last car was eliminated.
    eliminated_at: u32,
    /// Something just happened that the HUD should announce, with how long to show it.
    pub message: Option<(String, f64)>,
}

impl Race {
    /// Set up the race in `world` (which holds the player's car `player`): build the course, practise if the
    /// field hasn't learned this track, and put the computer drivers on the grid.
    pub fn new(
        world: &mut World,
        player: VehicleId,
        spec: &Spec,
        mode: Mode,
        track: &Track,
        cfg: RaceConfig,
    ) -> Result<Self, String> {
        // On a wet track the ideal line is planned from the car measured on the wet road.
        let limits = CarLimits::from_spec_in(spec, world.env).ok();
        let mut course =
            Course::new(track, limits.as_ref()).ok_or("the track is too short to race on")?;
        let fuel_per_lap = match cfg.learned.as_ref() {
            Some(l) if l.limit.len() == course.len() => {
                course.limit = l
                    .limit
                    .iter()
                    .map(|&x| f64::from(x).clamp(0.5, 1.0))
                    .collect();
                l.fuel_per_lap
            }
            _ => {
                let car = ai_vehicle(spec, mode).map_err(|e| e.to_string())?;
                course.calibrate(track, car, 6, world.env);
                course.fuel_per_lap.unwrap_or(0.0)
            }
        };
        let opponents = cfg.opponents();
        let field = opponents + 1;
        let player_slot = cfg.grid_slot.unwrap_or(field - 1).min(field - 1);
        let laps = cfg.laps(field);
        let mut rng = Rng::new(cfg.seed ^ 0xA5A5);
        // Shuffle the drivers onto the grid so the fastest aren't always at the front.
        let mut order: Vec<usize> = (0..opponents).collect();
        for i in (1..order.len()).rev() {
            let j = (rng.uniform() * (i + 1) as f64) as usize;
            order.swap(i, j.min(i));
        }
        let wear = cfg.tyre_wear();
        let model = condition_for(mode, wear);
        let mut rivals = Vec::with_capacity(opponents);
        let slots = (0..field).filter(|&s| s != player_slot);
        for (k, slot) in slots.enumerate() {
            let who = order[k];
            let (x, y, heading, index) = grid_pose(&course.centre, course.half_width, slot);
            let mut car = ai_vehicle(spec, mode).map_err(|e| e.to_string())?;
            car.condition.enable(model);
            let id = world.add_vehicle(car, x, y, heading);
            let skill = Skill::for_field(cfg.difficulty, who, opponents, cfg.seed);
            rivals.push(Entrant {
                id,
                name: NAMES[who % NAMES.len()].to_string(),
                paint: PAINTS[who % PAINTS.len()],
                driver: AiDriver::new(skill, cfg.seed.wrapping_add(who as u64 * 7919), index),
                clock: LapClock::new(index),
                finish: None,
                out: None,
                stops: 0,
                service: 0.0,
                needs_reset: false,
                burn: 0.0,
                burnt_at_line: 0.0,
            });
        }
        let footprint = Footprint::from_spec(spec).unwrap_or(Footprint {
            half_length: 2.0,
            half_width: 0.9,
        });
        // The pit box: 30 m past the line, on the right-hand edge of the asphalt.
        let pit_box = PitStop {
            index: 15 % course.len(),
            lateral: -(course.half_width - 1.4).max(0.0),
        };
        let tank = fuel_per_lap * (laps as f64 * 0.6 + 0.5);
        let _ = player;
        Ok(Self {
            format: cfg.format,
            cfg,
            laps,
            phase: Phase::Countdown,
            green_at: world.time + COUNTDOWN,
            course,
            rivals,
            player_slot,
            footprint,
            pit_box,
            fuel_per_lap,
            tank,
            drift: Drift {
                multiplier: 1.0,
                ..Default::default()
            },
            player_finish: None,
            player_out: None,
            player_stops: 0,
            player_service: 0.0,
            player_stop_lap: 0,
            eliminated_at: 1,
            message: None,
        })
    }

    pub fn player_slot(&self) -> usize {
        self.player_slot
    }

    pub fn learned(&self) -> Learned {
        Learned {
            limit: self.course.limit.iter().map(|&x| x as f32).collect(),
            fuel_per_lap: self.fuel_per_lap,
        }
    }

    /// Endurance: fill every car's tank for about 60% of the race, so everyone has to stop once.
    pub fn fuel_up(&mut self, world: &mut World, player: VehicleId) {
        if self.format != Format::Endurance || self.fuel_per_lap <= 0.0 {
            return;
        }
        world.vehicle_mut(player).condition.fuel_l = Some(self.tank);
        for r in &self.rivals {
            world.vehicle_mut(r.id).condition.fuel_l = Some(self.tank);
        }
    }

    fn race_time(&self, world: &World) -> f64 {
        (world.time - self.green_at).max(0.0)
    }

    /// Before the physics step: hold everyone on the grid until the lights go out, then let the computer drivers
    /// drive. `controls` are the player's, which the race may override (held on the grid or in the pit box).
    pub fn before_step(
        &mut self,
        world: &mut World,
        player: VehicleId,
        player_clock: &LapClock,
        controls: &mut Controls,
        dt: f64,
    ) {
        let hold = Controls {
            brake: 1.0,
            handbrake: 1.0,
            ..Default::default()
        };
        if self.phase == Phase::Countdown {
            // The player may rev against the brakes, nothing more.
            controls.brake = 1.0;
            controls.handbrake = 1.0;
            for r in &self.rivals {
                world.set_controls(r.id, hold);
            }
            return;
        }
        if self.player_service > 0.0 {
            *controls = hold;
        }
        let n = self.course.len();
        // Everyone's place on the course, to tell each driver where the others are.
        let mut cars: Vec<(usize, usize, f64, f64)> = Vec::with_capacity(self.rivals.len() + 1);
        let pv = world.vehicle(player);
        let pi = self
            .course
            .locate(pv.body.pos.x, pv.body.pos.y, player_clock.index);
        cars.push((
            usize::MAX,
            pi,
            self.course.lateral(pi, pv.body.pos.x, pv.body.pos.y),
            pv.forward_speed(),
        ));
        for (k, r) in self.rivals.iter().enumerate() {
            if r.out.is_some() {
                continue;
            }
            let v = world.vehicle(r.id);
            let i = r.driver.index();
            cars.push((
                k,
                i,
                self.course.lateral(i, v.body.pos.x, v.body.pos.y),
                v.forward_speed(),
            ));
        }
        let mut learnt = Vec::new();
        for k in 0..self.rivals.len() {
            let r = &self.rivals[k];
            if r.out.is_some() || r.service > 0.0 {
                world.set_controls(r.id, hold);
                continue;
            }
            if world
                .vehicle(r.id)
                .condition
                .fuel_l
                .is_some_and(|f| f <= 0.0)
            {
                // Run dry: a finished car pulls up; one still racing is out (and taken off the road).
                if r.finish.is_none() {
                    let lap = r.clock.lap;
                    let name = r.name.clone();
                    let id = r.id;
                    self.rivals[k].out = Some(lap);
                    world.place_vehicle(id, 1.0e4 + 30.0 * k as f64, 1.0e4, 0.0);
                    self.say(&format!("{name} OUT OF FUEL"), 2.5);
                }
                world.set_controls(self.rivals[k].id, hold);
                continue;
            }
            if r.needs_reset {
                self.try_reset(world, k, &cars);
                world.set_controls(self.rivals[k].id, hold);
                continue;
            }
            let me = r.driver.index();
            let others: Vec<Rival> = cars
                .iter()
                .filter(|c| c.0 != k)
                .map(|&(_, i, lateral, speed)| Rival {
                    gap: self.course.gap(me, i),
                    lateral,
                    speed,
                })
                .filter(|o| o.gap.abs() < 60.0)
                .collect();
            let r = &mut self.rivals[k];
            let (c, reset) = r
                .driver
                .drive(&self.course, world.vehicle(r.id), &others, dt);
            if let Some(at) = r.driver.trouble.take() {
                learnt.push(at);
            }
            if reset {
                r.needs_reset = true;
                world.set_controls(r.id, hold);
            } else {
                world.set_controls(r.id, c);
            }
        }
        for at in learnt {
            self.course.learn(at);
        }
        let _ = n;
    }

    /// Put computer driver `k` back on the track near where it got into trouble: on the racing line a few metres
    /// back, or further back or to one side if another car is there; it waits if every spot is taken.
    fn try_reset(&mut self, world: &mut World, k: usize, cars: &[(usize, usize, f64, f64)]) {
        let n = self.course.len();
        let at = self.rivals[k].driver.index();
        let room = self.course.room();
        let others: Vec<[f64; 2]> = cars
            .iter()
            .filter(|c| c.0 != k)
            .map(|c| self.course.point(c.1, c.2))
            .collect();
        for back in [3usize, 10, 20, 35] {
            let i = (at + n - back) % n;
            for lat in [self.course.offset[i], 0.0, room * 0.6, -room * 0.6] {
                let p = self.course.point(i, lat);
                if others
                    .iter()
                    .all(|o| (o[0] - p[0]).hypot(o[1] - p[1]) > 8.0)
                {
                    let c = &self.course.centre[i];
                    let r = &mut self.rivals[k];
                    world.place_vehicle_at(r.id, p[0], p[1], c.z, c.dir[1].atan2(c.dir[0]));
                    r.driver.placed(i);
                    r.clock.valid = false;
                    r.needs_reset = false;
                    return;
                }
            }
        }
    }

    /// After the physics step: lights, laps, finishes, eliminations, contacts, pit stops and drift scoring.
    pub fn after_step(
        &mut self,
        world: &mut World,
        player: VehicleId,
        player_clock: &mut LapClock,
        dt: f64,
    ) {
        let now = world.time;
        if self.phase == Phase::Countdown {
            if now >= self.green_at {
                self.phase = Phase::Green;
                self.say("GO!", 1.5);
            }
            return;
        }
        if let Some((_, t)) = self.message.as_mut() {
            *t -= dt;
            if *t <= 0.0 {
                self.message = None;
            }
        }
        let race_t = self.race_time(world);
        let laps = self.laps;
        let n = self.course.len();
        // Computer drivers' laps.
        for k in 0..self.rivals.len() {
            let r = &mut self.rivals[k];
            if r.out.is_some() {
                continue;
            }
            let p = world.vehicle(r.id).body.pos;
            let crossed =
                r.clock
                    .update(p.x, p.y, &self.course.centre, self.course.half_width, now);
            if let Crossing::Line(_) = crossed {
                r.driver.new_lap();
                let burnt = world.vehicle(r.id).condition.fuel_burnt_l;
                if r.clock.lap > 1 {
                    // Lean towards the heavier figure: running dry costs far more than a litre to spare.
                    let lap = burnt - r.burnt_at_line;
                    r.burn = if lap > r.burn {
                        0.3 * r.burn + 0.7 * lap
                    } else {
                        0.7 * r.burn + 0.3 * lap
                    };
                }
                r.burnt_at_line = burnt;
                if r.clock.lap > laps && r.finish.is_none() {
                    r.finish = Some(race_t);
                }
                if self.format == Format::Endurance && r.finish.is_none() {
                    let left = laps + 1 - r.clock.lap;
                    let c = &world.vehicle(r.id).condition;
                    let fuel = c.fuel_l.unwrap_or(f64::INFINITY);
                    let worn = c.tyres.iter().map(|t| t.wear).fold(0.0, f64::max);
                    // The box is just past the line, so decide a lap ahead: stop next time by if this lap and the
                    // next would leave less than a quarter lap in the tank.
                    let short = fuel < r.burn.max(self.fuel_per_lap) * (left as f64).min(2.3);
                    if left > 0 && (short || worn > 0.6 && left > 2 || c.damage.total() > 0.5) {
                        r.driver.pit = Some(self.pit_box);
                    }
                }
            }
        }
        // The player's finish.
        if player_clock.lap > laps && self.player_finish.is_none() && self.player_out.is_none() {
            self.player_finish = Some(race_t);
            if self.format == Format::Drift {
                self.drift.bank();
            }
            self.phase = Phase::Finished;
        }
        if self.format == Format::Elimination {
            self.eliminate(world, player_clock);
        }
        let hit = self.contacts(world, player);
        if self.format == Format::Drift {
            let v = world.vehicle(player);
            let lat = self
                .course
                .lateral(player_clock.index, v.body.pos.x, v.body.pos.y);
            let on_track = lat.abs() < self.course.half_width + 0.9;
            self.drift.update(v, on_track, hit, dt);
        }
        if self.format == Format::Endurance {
            self.pits(world, player, player_clock, dt);
        }
        let _ = n;
    }

    fn say(&mut self, text: &str, secs: f64) {
        self.message = Some((text.to_string(), secs));
    }

    /// Elimination: when the leader starts lap `L` (2 and up), the last car still in is out.
    fn eliminate(&mut self, world: &mut World, player_clock: &LapClock) {
        let leader = self
            .rivals
            .iter()
            .filter(|r| r.out.is_none())
            .map(|r| r.clock.lap)
            .chain(self.player_out.is_none().then_some(player_clock.lap))
            .max()
            .unwrap_or(0);
        while leader > self.eliminated_at && self.eliminated_at <= self.laps {
            self.eliminated_at += 1;
            let order = self.order(player_clock);
            let in_race: Vec<Option<usize>> =
                order.into_iter().filter(|w| self.is_in(*w)).collect();
            if in_race.len() <= 1 {
                return;
            }
            let last = *in_race.last().unwrap();
            match last {
                None => {
                    self.player_out = Some(self.eliminated_at);
                    self.phase = Phase::Finished;
                    self.say("ELIMINATED", 3.0);
                }
                Some(k) => {
                    let lap = self.eliminated_at;
                    let r = &mut self.rivals[k];
                    r.out = Some(lap);
                    // Off the track and out of the way.
                    world.place_vehicle(r.id, 1.0e4 + 30.0 * k as f64, 1.0e4, 0.0);
                    let name = r.name.clone();
                    self.say(&format!("{name} ELIMINATED"), 2.5);
                }
            }
        }
    }

    fn is_in(&self, who: Option<usize>) -> bool {
        match who {
            None => self.player_out.is_none(),
            Some(k) => self.rivals[k].out.is_none(),
        }
    }

    /// Check every pair of cars still racing for contact, and push and dent them. Answers whether the player was
    /// hit.
    fn contacts(&mut self, world: &mut World, player: VehicleId) -> bool {
        let mut ids = vec![player];
        ids.extend(self.rivals.iter().filter(|r| r.out.is_none()).map(|r| r.id));
        let fp = self.footprint;
        let env = world.env;
        let mut player_hit = false;
        for a in 0..ids.len() {
            for b in a + 1..ids.len() {
                let hit = contact::collide(world.vehicle(ids[a]), fp, world.vehicle(ids[b]), fp);
                if let Some((ka, kb)) = hit {
                    for (id, k) in [(ids[a], ka), (ids[b], kb)] {
                        let v = world.vehicle_mut(id);
                        v.apply_kick(&k, &env);
                        let rot = v.body.rot;
                        v.condition.hit(&k, rot);
                    }
                    if a == 0 && ka.dvel.length() > 1.0 {
                        player_hit = true;
                    }
                }
            }
        }
        player_hit
    }

    /// Endurance pit stops: a car stopped in the box is serviced (fuel to the finish or a full tank, new tyres,
    /// repairs), held there until the work is done.
    fn pits(&mut self, world: &mut World, player: VehicleId, player_clock: &LapClock, dt: f64) {
        let tank = self.tank;
        let per_lap = self.fuel_per_lap;
        let laps = self.laps;
        let box_at = self.pit_box;
        let mut msg: Option<(&str, f64)> = None;
        let course = &self.course;
        let in_box = |world: &World, id: VehicleId, index: usize| {
            let v = world.vehicle(id);
            let p = v.body.pos;
            course.gap(index, box_at.index).abs() < 6.0
                && (course.lateral(index, p.x, p.y) - box_at.lateral).abs() < 1.8
                && v.speed() < 0.7
        };
        // Fuel for the laps left (the one under way included) and a reserve, at what this car has been burning.
        let service_time = |world: &World, id: VehicleId, lap: u32, burn: f64| {
            let c = &world.vehicle(id).condition;
            let left = (laps + 1).saturating_sub(lap) as f64;
            let want = (burn.max(per_lap) * 1.08 * (left + 0.25)).min(tank);
            let fuel = (want - c.fuel_l.unwrap_or(0.0)).max(0.0);
            let repair = if c.damage.total() > 0.05 {
                4.0 + 8.0 * c.damage.total()
            } else {
                0.0
            };
            (3.0 + 6.0 + fuel / 2.5 + repair, want)
        };
        // The player.
        if self.player_service > 0.0 {
            self.player_service -= dt;
            if self.player_service <= 0.0 {
                self.player_service = 0.0;
                let (_, want) = service_time(world, player, player_clock.lap, per_lap);
                let c = &mut world.vehicle_mut(player).condition;
                c.service(true, Some(want), 60.0);
                c.repair();
                self.player_stops += 1;
                msg = Some(("GO GO GO!", 1.5));
            }
        } else if player_clock.lap >= 1
            && self.player_finish.is_none()
            && in_box(world, player, player_clock.index)
            && self.player_stop_lap != player_clock.lap
        {
            let (t, _) = service_time(world, player, player_clock.lap, per_lap);
            self.player_service = t;
            self.player_stop_lap = player_clock.lap;
            msg = Some(("PIT STOP: FUEL, TYRES AND REPAIRS", 2.0));
        }
        // The computer drivers.
        for k in 0..self.rivals.len() {
            let r = &self.rivals[k];
            if r.driver.pit.is_none() || r.out.is_some() {
                continue;
            }
            if r.service > 0.0 {
                let left = r.service - dt;
                if left <= 0.0 {
                    let (_, want) = service_time(world, r.id, r.clock.lap, r.burn);
                    let c = &mut world.vehicle_mut(r.id).condition;
                    c.service(true, Some(want), 60.0);
                    c.repair();
                    let r = &mut self.rivals[k];
                    r.service = 0.0;
                    r.stops += 1;
                    r.driver.pit = None;
                } else {
                    self.rivals[k].service = left;
                }
            } else if in_box(world, r.id, r.driver.index()) {
                let (t, _) = service_time(world, r.id, r.clock.lap, r.burn);
                self.rivals[k].service = t;
            }
        }
        if let Some((text, secs)) = msg {
            self.say(text, secs);
        }
    }

    /// Everyone in race order: `None` is the player, `Some(k)` the computer driver `k`. Finished cars by finish
    /// time, then cars running by distance covered (and who got there first), then eliminated cars, last out last.
    pub fn order(&self, player_clock: &LapClock) -> Vec<Option<usize>> {
        let n = self.course.len();
        let key = |who: Option<usize>| -> (u8, f64, f64) {
            let (clock, finish, out) = match who {
                None => (player_clock, self.player_finish, self.player_out),
                Some(k) => {
                    let r = &self.rivals[k];
                    (&r.clock, r.finish, r.out)
                }
            };
            if let Some(f) = finish {
                (0, f, 0.0)
            } else if let Some(l) = out {
                (2, -(l as f64), 0.0)
            } else {
                let at = clock.marks.last().copied().unwrap_or(0.0);
                (1, -(clock.progress(n) as f64), at)
            }
        };
        let mut all: Vec<Option<usize>> = std::iter::once(None)
            .chain((0..self.rivals.len()).map(Some))
            .collect();
        all.sort_by(|&a, &b| {
            let (ka, kb) = (key(a), key(b));
            ka.0.cmp(&kb.0)
                .then(ka.1.total_cmp(&kb.1))
                .then(ka.2.total_cmp(&kb.2))
        });
        all
    }

    /// Numbers for the HUD, as a flat array:
    ///
    /// | Index | Value |
    /// |---|---|
    /// | 0 | phase: 1 on the grid, 2 racing, 3 finished (or out) |
    /// | 1 | seconds until the lights go out |
    /// | 2 | player's position (1 is leading) |
    /// | 3 | cars still in the race |
    /// | 4 | gap to the car ahead, s (-1 none) |
    /// | 5 | gap to the car behind, s (-1 none) |
    /// | 6 | race time since the lights went out, s |
    /// | 7-10 | drift: score, chain, multiplier, angle (degrees) |
    /// | 11 | fuel left, L (-1 unlimited) |
    /// | 12 | fuel a lap, L |
    /// | 13 | pit service seconds left (0 none) |
    /// | 14 | laps in the race |
    /// | 15 | format: 0 time trial, 1 sprint, 2 elimination, 3 drift, 4 endurance |
    /// | 16 | drift chain just lost (seconds to show it) |
    /// | 17 | pit stops made |
    /// | 18 | the pit box ahead, m along the road (endurance; -1 otherwise) |
    /// | 19 | the pit box's side: how far left of the car, m |
    /// | 20-31 | tyres FL FR RL RR: temperature °C, wear 0-1, flat spot 0-1 |
    /// | 32-35 | damage: front, rear, left, right (0-1) |
    /// | 36 | tyre heat modelled (1/0) |
    /// | 39 | number of other cars drawn, k |
    /// | 40.. | k cars, 12 numbers each: x y z, quaternion x y z w, paint r g b, damage, position |
    pub fn state(&self, world: &World, player: VehicleId, player_clock: &LapClock) -> Vec<f32> {
        let order = self.order(player_clock);
        let place = |who: Option<usize>| order.iter().position(|&w| w == who).unwrap_or(0);
        let me = place(None);
        let in_race = order.iter().filter(|&&w| self.is_in(w)).count();
        let clock_of = |w: Option<usize>| match w {
            None => player_clock,
            Some(k) => &self.rivals[k].clock,
        };
        let gap = |a: Option<usize>, b: Option<usize>| {
            clock_of(b).gap_to(clock_of(a)).map_or(-1.0, |g| g.max(0.0))
        };
        let ahead = if me > 0 {
            gap(order[me - 1], None)
        } else {
            -1.0
        };
        let behind = order
            .get(me + 1)
            .filter(|&&w| self.is_in(w))
            .map_or(-1.0, |&w| gap(None, w));
        let shown: Vec<&Entrant> = self.rivals.iter().filter(|r| r.out.is_none()).collect();
        let mut s = vec![0f32; 40 + 12 * shown.len()];
        s[0] = match self.phase {
            Phase::Countdown => 1.0,
            Phase::Green => 2.0,
            Phase::Finished => 3.0,
        };
        s[1] = (self.green_at - world.time).max(0.0) as f32;
        s[2] = (me + 1) as f32;
        s[3] = in_race as f32;
        s[4] = ahead as f32;
        s[5] = behind as f32;
        s[6] = self.player_finish.unwrap_or_else(|| self.race_time(world)) as f32;
        let d = &self.drift;
        s[7..11].copy_from_slice(&[
            d.score as f32,
            d.chain as f32,
            d.multiplier as f32,
            d.angle as f32,
        ]);
        let pv = world.vehicle(player);
        let c = &pv.condition;
        s[11] = c.fuel_l.map_or(-1.0, |f| f as f32);
        s[12] = self.fuel_per_lap as f32;
        s[13] = self.player_service as f32;
        s[14] = self.laps as f32;
        s[15] = match self.format {
            Format::TimeTrial => 0.0,
            Format::Sprint => 1.0,
            Format::Elimination => 2.0,
            Format::Drift => 3.0,
            Format::Endurance => 4.0,
        };
        s[16] = d.lost as f32;
        s[17] = self.player_stops as f32;
        s[18] = -1.0;
        if self.format == Format::Endurance {
            let p = pv.body.pos;
            let i = player_clock.index;
            s[18] = self.course.gap(i, self.pit_box.index) as f32;
            s[19] = (self.pit_box.lateral - self.course.lateral(i, p.x, p.y)) as f32;
        }
        for (i, t) in c.tyres.iter().enumerate() {
            s[20 + i * 3..23 + i * 3].copy_from_slice(&[
                t.temp_c as f32,
                t.wear as f32,
                t.flat_spot as f32,
            ]);
        }
        let dm = c.damage;
        s[32..36].copy_from_slice(&[
            dm.front as f32,
            dm.rear as f32,
            dm.left as f32,
            dm.right as f32,
        ]);
        s[36] = if c.model.tyre_heat { 1.0 } else { 0.0 };
        s[39] = shown.len() as f32;
        for (j, r) in shown.iter().enumerate() {
            let v = world.vehicle(r.id);
            let b = &v.body;
            let k = self.rivals.iter().position(|q| q.id == r.id).unwrap_or(0);
            let o = 40 + 12 * j;
            s[o..o + 12].copy_from_slice(&[
                b.pos.x as f32,
                b.pos.y as f32,
                b.pos.z as f32,
                b.rot.x as f32,
                b.rot.y as f32,
                b.rot.z as f32,
                b.rot.w as f32,
                r.paint[0],
                r.paint[1],
                r.paint[2],
                v.condition.damage.total() as f32,
                (place(Some(k)) + 1) as f32,
            ]);
        }
        s
    }

    /// The standings as JSON: `{format, laps, phase, message, cars: [...]}`, each car with `name`, `player`,
    /// `position`, `laps` (completed), `best`, `finish` (race time, s, or null), `projected` (an estimate of the
    /// finish for cars still running when the player finished), `out` (the lap they were eliminated) and `stops`.
    pub fn results_json(&self, world: &World, player_clock: &LapClock) -> serde_json::Value {
        let n = self.course.len();
        let race_t = self.race_time(world);
        let total = self.laps as f64 * n as f64;
        let order = self.order(player_clock);
        let cars: Vec<serde_json::Value> = order
            .iter()
            .enumerate()
            .map(|(pos, &who)| {
                let (name, clock, finish, out, stops) = match who {
                    None => (
                        "YOU".to_string(),
                        player_clock,
                        self.player_finish,
                        self.player_out,
                        self.player_stops,
                    ),
                    Some(k) => {
                        let r = &self.rivals[k];
                        (r.name.clone(), &r.clock, r.finish, r.out, r.stops)
                    }
                };
                let done = clock.progress(n).max(0) as f64;
                let projected = (finish.is_none() && out.is_none() && done > 0.0 && race_t > 1.0)
                    .then(|| race_t + (total - done).max(0.0) * race_t / done);
                json!({
                    "name": name,
                    "player": who.is_none(),
                    "position": pos + 1,
                    "laps": clock.laps.len(),
                    "best": clock.best,
                    "finish": finish,
                    "projected": projected,
                    "out": out,
                    "stops": stops,
                })
            })
            .collect();
        json!({
            "format": self.format,
            "laps": self.laps,
            "finished": self.phase == Phase::Finished,
            "message": self.message.as_ref().map(|m| m.0.clone()),
            "drift": { "score": self.drift.score.round(), "best_chain": self.drift.best_chain.round() },
            "cars": cars,
        })
    }
}
