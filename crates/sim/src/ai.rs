//! Computer drivers. An [`AiDriver`] drives a car round a [`Course`] (the track's centreline and the car's racing
//! line) with the same controls a player has: steering, pedals and the gearbox (the session gives AI cars the
//! automatic gearbox and the anti-lock and traction aids, as most racing games do).
//!
//! - **Steering** is pure pursuit: aim the rear axle at a point on the path a speed-dependent distance ahead, with a
//!   little yaw-rate feedback so a sliding car is caught, a cross-track pull and damping on sideways drift (so a
//!   change of line doesn't swing the car past it and onto the grass).
//! - **Speed** follows the racing line's speed profile (built from the car's own measured grip, braking and power;
//!   see [`crate::racing_line`]), scaled by the driver's pace, which varies a little from lap to lap.
//! - **Racecraft**: drivers move off the line to pass a slower car on the side with more room (the inside of the
//!   next corner when it is close), hold their side when alongside, and brake rather than drive into a car they
//!   can't pass. Stuck behind a car of the same pace, pressure builds until they commit to a move: pull to the
//!   inside before a braking zone and brake a little later. A driver with a car close behind covers the inside
//!   before the braking zone (one move, never under braking, never into a car already alongside), and one on the
//!   outside of a car that is ahead going into a corner may give the place up rather than be squeezed.
//! - **Mistakes**: going into a braking zone a driver now and then brakes too late, runs wide or hesitates, more
//!   often the less consistent they are and when under attack. A car that is stuck, far off the track or facing
//!   the wrong way asks to be put back.
//! - **Pit stops**: given a stop, the driver steers into the box and stops on its mark.
//!
//! Everything is deterministic: the only randomness comes from a seeded generator, so a race replays exactly.

use apex_spec::{CentrePoint, Track};

use crate::controls::Controls;
use crate::racing_line::{racing_line, CarLimits, LinePoint, Phase};
use crate::vehicle::Vehicle;

/// Spacing of the course's points, m (the same as [`Track::centreline`] at 2 m and the racing line).
pub const SPACING: f64 = 2.0;
/// How close a car's centre may get to the asphalt edge, m.
const EDGE: f64 = 1.15;
/// Share of the car's steady-state cornering grip usable lap after lap.
const DYNAMIC_GRIP: f64 = 0.92;
/// Lateral space a car needs beside another, centre to centre, m.
const ABREAST: f64 = 2.5;

/// The track as computer drivers see it: the centreline, the racing line beside it and the line's speeds.
#[derive(Clone, Debug)]
pub struct Course {
    pub centre: Vec<CentrePoint>,
    pub line: Vec<LinePoint>,
    /// Sideways offset of the racing line from the centreline at each point, m (positive to the left).
    pub offset: Vec<f64>,
    pub half_width: f64,
    /// What the drivers have learned about each point: a multiplier on the line's speed, lowered before places
    /// where a car slid or ran wide and slowly restored where they don't (see [`Course::learn`]).
    pub limit: Vec<f64>,
    /// Fuel a lap at full pace, L, measured in practice ([`Course::calibrate`]).
    pub fuel_per_lap: Option<f64>,
}

impl Course {
    /// The course for a car with `limits` on `track`. Without limits (a car the robot driver couldn't measure),
    /// the line is the centreline at a cautious 0.8 g.
    pub fn new(track: &Track, limits: Option<&CarLimits>) -> Option<Self> {
        let centre = track.centreline(SPACING);
        if centre.len() < 8 {
            return None;
        }
        // The racing line's speeds are the car's steady-state limits; a driver threading corners together gets
        // about 92% of the steady cornering grip and 95% of the straight-line braking (estimated from how far the
        // drivers in these tests can push before they run wide).
        let line = limits.map(|l| {
            let mut l = l.clone();
            l.lateral *= DYNAMIC_GRIP;
            l.traction *= DYNAMIC_GRIP;
            l.braking *= 0.95;
            racing_line(track, &l)
        });
        let mut line = line.unwrap_or_default();
        if line.len() != centre.len() {
            line = cautious_line(&centre);
        }
        let offset = centre
            .iter()
            .zip(&line)
            .map(|(c, l)| (l.pos[0] - c.pos[0]) * -c.dir[1] + (l.pos[1] - c.pos[1]) * c.dir[0])
            .collect();
        let n = centre.len();
        Some(Self {
            centre,
            line,
            offset,
            half_width: track.width_m / 2.0,
            limit: vec![1.0; n],
            fuel_per_lap: None,
        })
    }

    /// Target speed at point `i`: the line's speed with what the drivers have learned, m/s.
    pub fn speed(&self, i: usize) -> f64 {
        let i = i % self.line.len();
        self.line[i].speed * self.limit[i]
    }

    /// A car got into trouble at point `at` (slid or ran wide): arrive slower over the 60 m before it.
    pub fn learn(&mut self, at: usize) {
        let n = self.len();
        for k in 0..30 {
            let i = (at + n - k) % n;
            let w = 1.0 - k as f64 / 40.0;
            self.limit[i] = (self.limit[i] * (1.0 - 0.025 * w)).max(0.6);
        }
    }

    /// A clean lap: give back a little everywhere, so the limits don't stay lower than they need to.
    pub fn relax(&mut self) {
        for l in &mut self.limit {
            *l = (*l * 1.004).min(1.0);
        }
    }

    /// Practice: one driver at full pace laps the course alone in `car` (at rest on the start line) until a lap
    /// is clean or `max_laps` have gone, learning where the car's grip ends. Answers the laps driven.
    pub fn calibrate(
        &mut self,
        track: &Track,
        car: crate::vehicle::Vehicle,
        max_laps: usize,
        env: crate::world::Environment,
    ) -> usize {
        use crate::world::World;
        let mut world = World::new(Box::new(crate::TrackGround::new(track)), env);
        let s = self.centre[0];
        let id = world.add_vehicle(car, s.pos[0], s.pos[1], s.dir[1].atan2(s.dir[0]));
        let skill = Skill {
            pace: 1.0,
            consistency: 1.0,
            aggression: 0.0,
        };
        let mut d = AiDriver::new(skill, 0, 0);
        let n = self.len();
        let (mut last, mut laps, mut clean) = (0usize, 0usize, true);
        let mut fuel_at_line = 0.0;
        let dt = 0.01;
        let limit_time = 240.0 * max_laps as f64;
        while laps < max_laps && world.time < limit_time {
            let (c, reset) = d.drive(self, world.vehicle(id), &[], dt);
            if let Some(at) = d.trouble.take() {
                self.learn(at);
                clean = false;
            }
            if reset {
                let p = self.centre[d.index()];
                world.place_vehicle(id, p.pos[0], p.pos[1], p.dir[1].atan2(p.dir[0]));
                d.placed(d.index());
                clean = false;
                continue;
            }
            world.set_controls(id, c);
            world.step(dt);
            let i = d.index();
            if last > n * 3 / 4 && i < n / 4 {
                laps += 1;
                let fuel = world.vehicle(id).energy.fuel_litres();
                if laps > 1 {
                    self.fuel_per_lap = Some(fuel - fuel_at_line);
                }
                fuel_at_line = fuel;
                // The first lap starts from rest, so only flying laps can be clean.
                if clean && laps > 1 {
                    break;
                }
                clean = true;
                self.relax();
            }
            last = i;
        }
        laps
    }

    pub fn len(&self) -> usize {
        self.centre.len()
    }

    pub fn is_empty(&self) -> bool {
        self.centre.is_empty()
    }

    /// Lap length, m.
    pub fn length(&self) -> f64 {
        self.centre.len() as f64 * SPACING
    }

    /// The nearest centreline point to `(x, y)`, searching 40 points either side of `hint`.
    pub fn locate(&self, x: f64, y: f64, hint: usize) -> usize {
        let n = self.centre.len();
        let d = |i: usize| {
            let p = self.centre[i % n].pos;
            (p[0] - x).powi(2) + (p[1] - y).powi(2)
        };
        let mut best = hint % n;
        for k in 1..40 {
            for i in [hint + k, hint + n - k] {
                if d(i) < d(best) {
                    best = i % n;
                }
            }
        }
        best
    }

    /// Signed sideways distance of `(x, y)` from the centreline at point `i`, m (positive to the left).
    pub fn lateral(&self, i: usize, x: f64, y: f64) -> f64 {
        let c = &self.centre[i % self.centre.len()];
        (x - c.pos[0]) * -c.dir[1] + (y - c.pos[1]) * c.dir[0]
    }

    /// The point `lat` metres left of the centreline at point `i`.
    pub fn point(&self, i: usize, lat: f64) -> [f64; 2] {
        let c = &self.centre[i % self.centre.len()];
        [c.pos[0] - c.dir[1] * lat, c.pos[1] + c.dir[0] * lat]
    }

    /// Signed distance along the lap from point `from` to point `to`, wrapped to half a lap either way, m.
    pub fn gap(&self, from: usize, to: usize) -> f64 {
        let n = self.centre.len() as i64;
        let mut d = (to as i64 - from as i64).rem_euclid(n);
        if d > n / 2 {
            d -= n;
        }
        d as f64 * SPACING
    }

    /// How much room there is beside the line: the furthest a car's centre can go from the centreline, m.
    pub fn room(&self) -> f64 {
        (self.half_width - EDGE).max(0.0)
    }
}

/// The centreline at a speed every car can manage (0.8 g in the corners, 6 m/s² braking).
fn cautious_line(centre: &[CentrePoint]) -> Vec<LinePoint> {
    let n = centre.len();
    let mut v: Vec<f64> = centre
        .iter()
        .map(|c| (0.8 * 9.81 / c.curvature.abs().max(1e-4)).sqrt().min(60.0))
        .collect();
    for _ in 0..2 {
        for k in (0..2 * n).rev() {
            let i = k % n;
            let j = (i + 1) % n;
            v[i] = v[i].min((v[j] * v[j] + 2.0 * 6.0 * SPACING).sqrt());
        }
    }
    centre
        .iter()
        .zip(&v)
        .map(|(c, &speed)| LinePoint {
            pos: c.pos,
            speed,
            phase: Phase::Hold,
        })
        .collect()
}

/// A car set up for a computer driver in `mode`: the mode's physics (grip), with the automatic gearbox and the
/// anti-lock and traction aids that AI drivers always use, and no speed-sensitive steering (they steer precisely).
pub fn ai_vehicle(
    spec: &apex_spec::Vehicle,
    mode: crate::mode::Mode,
) -> Result<Vehicle, crate::params::ParamsError> {
    let mut v = Vehicle::from_spec(spec, mode)?;
    v.settings.abs = true;
    v.settings.traction_control = true;
    v.settings.auto_shift = true;
    v.settings.speed_sensitive_steering = false;
    Ok(v)
}

/// How a computer driver drives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skill {
    /// Share of the racing line's speed they aim for, about 0.85 (novice) to 1.0 (the car's limit).
    pub pace: f64,
    /// How alike their laps are, 0 to 1: lower varies the pace more from lap to lap.
    pub consistency: f64,
    /// How readily they pass, 0 to 1: higher moves off the line sooner and squeezes closer.
    pub aggression: f64,
}

impl Skill {
    /// The skill of driver `i` of `n` in a field at `difficulty` (0 easy to 1 hard): the field spreads below
    /// the top pace so there is always someone to race, with each driver's character drawn from `seed`.
    pub fn for_field(difficulty: f64, i: usize, n: usize, seed: u64) -> Self {
        let d = difficulty.clamp(0.0, 1.0);
        let mut rng = Rng::new(seed ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let spread = if n > 1 {
            i as f64 / (n - 1) as f64
        } else {
            0.0
        };
        Self {
            pace: (0.86 + 0.125 * d) - 0.035 * spread + 0.006 * (rng.uniform() - 0.5),
            consistency: (0.7 + 0.25 * d + 0.1 * (rng.uniform() - 0.5)).clamp(0.0, 1.0),
            aggression: (0.3 + 0.5 * rng.uniform() + 0.2 * d).clamp(0.0, 1.0),
        }
    }
}

/// Another car as one driver sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rival {
    /// Distance along the track ahead of the driver, m (negative behind).
    pub gap: f64,
    /// Sideways position from the centreline, m (positive to the left).
    pub lateral: f64,
    /// Speed, m/s.
    pub speed: f64,
}

/// A driver's mistake going into a corner, and how long it lasts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mistake {
    /// Brakes too late: arrives too fast and runs wide.
    LateBrake(f64),
    /// Misses the apex, running wide on the outside.
    Wide(f64),
    /// Brakes too early or lifts: loses time.
    Hesitate(f64),
}

impl Mistake {
    fn left(&mut self, dt: f64) -> f64 {
        let (Mistake::LateBrake(t) | Mistake::Wide(t) | Mistake::Hesitate(t)) = self;
        *t -= dt;
        *t
    }
}

/// Where a pit stop's box is: a point on the course and how far off the centreline to stop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitStop {
    pub index: usize,
    pub lateral: f64,
}

/// A small deterministic random generator (xorshift64*).
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1)
    }

    /// Uniform in [0, 1).
    pub fn uniform(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// One computer driver.
#[derive(Clone, Debug)]
pub struct AiDriver {
    pub skill: Skill,
    rng: Rng,
    index: usize,
    /// Current and wanted sideways move off the racing line, m.
    bias: f64,
    /// This lap's pace (the skill's pace with this lap's variation).
    lap_pace: f64,
    stuck: f64,
    /// Seconds spent crawling (a jam round a stopped car that the cars in it can't sort out).
    crawl: f64,
    off: f64,
    wrong_way: f64,
    /// Steering held from the last call, for smoothing.
    steer: f64,
    /// Grows while the front tyres are past their grip, and slows the driver down for a while (they learn the
    /// car is at its limit there), 0 to 1.
    caution: f64,
    /// Drive into this box and stop (a pit stop); the session clears it once the car is serviced.
    pub pit: Option<PitStop>,
    /// Where the car last got into trouble (slid or ran wide), for the course to learn from; take it.
    pub trouble: Option<usize>,
    trouble_cooldown: f64,
    /// Seconds spent close behind a car without getting by; builds the urge to make a move.
    pressure: f64,
    /// A committed overtaking move: seconds left and the side (+1 left, -1 right).
    attack: f64,
    attack_side: f64,
    /// A defensive move covering the inside: seconds left, the side, and the wait before the next one.
    defend: f64,
    defend_side: f64,
    defend_cooldown: f64,
    mistake: Option<Mistake>,
    /// Whether the line was braking at the look-ahead point last call (to notice a new braking zone).
    braking_ahead: bool,
    /// Off a standing start among other cars: the lane across the road to hold until the field has spread out
    /// (None once it has, or for a car alone).
    lane: Option<f64>,
    /// Whether the driver has driven yet (the first call decides the launch lane).
    started: bool,
    /// Scratch buffers reused across `drive` calls to avoid per-tick heap allocations.
    ahead_buf: Vec<Rival>,
    alongside_buf: Vec<(f64, f64)>,
}

impl AiDriver {
    pub fn new(skill: Skill, seed: u64, index: usize) -> Self {
        let mut d = Self {
            skill,
            rng: Rng::new(seed),
            index,
            bias: 0.0,
            lap_pace: skill.pace,
            stuck: 0.0,
            crawl: 0.0,
            off: 0.0,
            wrong_way: 0.0,
            steer: 0.0,
            caution: 0.0,
            pit: None,
            trouble: None,
            trouble_cooldown: 0.0,
            pressure: 0.0,
            attack: 0.0,
            attack_side: 0.0,
            defend: 0.0,
            defend_side: 0.0,
            defend_cooldown: 0.0,
            mistake: None,
            braking_ahead: false,
            lane: None,
            started: false,
            ahead_buf: Vec::new(),
            alongside_buf: Vec::new(),
        };
        d.new_lap();
        d
    }

    /// The course point the car was last nearest.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Draw this lap's pace: inconsistent drivers vary up to 3%.
    pub fn new_lap(&mut self) {
        let spread = 0.03 * (1.0 - self.skill.consistency);
        self.lap_pace = self.skill.pace * (1.0 - spread * self.rng.uniform());
    }

    /// Forget the trouble timers (after the car was put back on the track at `index`).
    pub fn placed(&mut self, index: usize) {
        self.index = index;
        self.bias = 0.0;
        self.stuck = 0.0;
        self.crawl = 0.0;
        self.off = 0.0;
        self.wrong_way = 0.0;
        self.steer = 0.0;
        self.pressure = 0.0;
        self.attack = 0.0;
        self.defend = 0.0;
        self.mistake = None;
        self.lane = None;
    }

    /// The controls for the next `dt` seconds, and whether the car needs putting back on the track.
    pub fn drive(
        &mut self,
        course: &Course,
        car: &Vehicle,
        rivals: &[Rival],
        dt: f64,
    ) -> (Controls, bool) {
        let n = course.len();
        let pos = car.body.pos;
        let fwd3 = car.forward();
        let flat = (fwd3.x.hypot(fwd3.y)).max(1e-6);
        let (fx, fy) = (fwd3.x / flat, fwd3.y / flat);
        let v = car.forward_speed();
        self.index = course.locate(pos.x, pos.y, self.index);
        let i = self.index;
        let my_lat = course.lateral(i, pos.x, pos.y);
        let room = course.room();

        // --- Trouble: off the track, stuck or facing the wrong way for too long asks for a reset.
        let c = &course.centre[i];
        let along = fx * c.dir[0] + fy * c.dir[1];
        self.off = if my_lat.abs() > course.half_width + 5.0 {
            self.off + dt
        } else {
            0.0
        };
        self.stuck = if v.abs() < 1.5 && self.pit.is_none() {
            self.stuck + dt
        } else {
            0.0
        };
        self.wrong_way = if along < -0.3 && v > -2.0 {
            self.wrong_way + dt
        } else {
            0.0
        };
        self.crawl = if v < 3.0 && self.pit.is_none() && self.lane.is_none() {
            self.crawl + dt
        } else {
            0.0
        };
        if self.off > 3.0 || self.stuck > 4.0 || self.wrong_way > 2.5 || self.crawl > 8.0 {
            return (Controls::default(), true);
        }

        // --- Where to be across the track, and how fast.
        let ahead_pts = ((v.max(0.0) * 0.35) / SPACING).ceil() as usize + 1;
        let window = ((v.max(0.0) * 0.6) / SPACING).ceil() as usize + 2;
        let mut target_v = f64::INFINITY;
        for k in ahead_pts..ahead_pts + window {
            target_v = target_v.min(course.speed(i + k));
        }
        target_v *= self.lap_pace;
        let mut want_bias = 0.0;
        let line_lat = course.offset[i];
        // Turn direction of the next corner within 80 m: positive left.
        let next_turn: f64 = (0..40)
            .map(|k| course.centre[(i + k) % n].curvature)
            .sum::<f64>();
        // How far to the next braking zone (within 160 m), and which way the corner after it turns.
        let brake_in = (0..80usize)
            .find(|&k| course.line[(i + k) % n].phase == Phase::Brake)
            .map(|k| k as f64 * SPACING);
        let corner_side = {
            let from = brake_in.map_or(0, |d| (d / SPACING) as usize);
            let turn: f64 = (from..from + 40)
                .map(|k| course.centre[(i + k) % n].curvature)
                .sum();
            if turn.abs() > 0.02 {
                turn.signum()
            } else {
                0.0
            }
        };
        let braking_now = course.line[i].phase == Phase::Brake;

        // Off the grid, hold the lane: a field all heading for the racing line at once would merge into itself.
        if !self.started {
            self.started = true;
            if v.abs() < 1.0 && !rivals.is_empty() {
                self.lane = Some(my_lat);
            }
        }
        if let Some(lane) = self.lane {
            if v > 22.0 || brake_in.is_some_and(|d| d < 40.0 + 1.5 * v) {
                self.lane = None;
            } else {
                want_bias = lane - line_lat;
            }
        }

        // Mistakes, rolled once as each braking zone comes into view: the less consistent and the more pressed
        // from behind, the likelier.
        let in_view = course.line[(i + ahead_pts + window / 2) % n].phase == Phase::Brake;
        let threatened = rivals
            .iter()
            .any(|r| r.gap < -2.0 && r.gap > -15.0 && r.speed > v - 1.0);
        if in_view && !self.braking_ahead && self.mistake.is_none() && self.pit.is_none() {
            let p = 0.15 * (1.0 - self.skill.consistency) * if threatened { 1.8 } else { 1.0 };
            if p > 0.0 && self.rng.uniform() < p {
                let pick = self.rng.uniform();
                self.mistake = Some(if pick < 0.4 {
                    Mistake::LateBrake(2.2)
                } else if pick < 0.75 {
                    Mistake::Wide(2.5)
                } else {
                    Mistake::Hesitate(1.2)
                });
            }
        }
        self.braking_ahead = in_view;
        if let Some(m) = &mut self.mistake {
            if m.left(dt) <= 0.0 {
                self.mistake = None;
            }
        }
        match self.mistake {
            Some(Mistake::LateBrake(_)) => target_v *= 1.04,
            Some(Mistake::Wide(_)) => {
                target_v *= 0.985;
                want_bias = -corner_side * 1.6;
            }
            Some(Mistake::Hesitate(_)) => target_v *= 0.88,
            None => {}
        }

        // Racecraft. The car close ahead that we would hit on our current plan, if any.
        let lead = rivals
            .iter()
            .filter(|r| r.gap > 2.0 && r.gap < 40.0 && (r.lateral - my_lat).abs() < ABREAST + 0.8)
            .min_by(|a, b| a.gap.total_cmp(&b.gap));
        self.pressure = if lead.is_some() && v > 12.0 && my_lat.abs() < room {
            self.pressure + dt
        } else {
            (self.pressure - 0.5 * dt).max(0.0)
        };
        let squeeze = ABREAST + 0.3 - 0.4 * self.skill.aggression;
        // Stuck behind long enough: commit to a move into the next braking zone, up the inside if there is room
        // (else round the outside, if a bold driver).
        if let (Some(r), true) = (lead, self.attack <= 0.0 && corner_side != 0.0) {
            let patience = 3.5 - 2.5 * self.skill.aggression;
            let inside = room - corner_side * r.lateral;
            let outside = room + corner_side * r.lateral;
            // In time to get across before the braking zone.
            let timing = brake_in.is_some_and(|d| d > 15.0 && d < 40.0 + 2.0 * v);
            if self.pressure > patience && timing {
                if inside > squeeze {
                    self.attack = 5.0;
                    self.attack_side = corner_side;
                } else if outside > squeeze + 0.5 && self.skill.aggression > 0.5 {
                    self.attack = 5.0;
                    self.attack_side = -corner_side;
                }
            }
        }
        // The car being passed: the nearest ahead, wherever it is across the road.
        let target = rivals
            .iter()
            .filter(|r| r.gap > -3.0 && r.gap < 40.0)
            .min_by(|a, b| a.gap.total_cmp(&b.gap));
        if self.attack > 0.0 {
            self.attack -= dt;
            match target.filter(|r| r.gap > 2.0) {
                Some(r) => {
                    let k = (r.gap / SPACING) as usize;
                    // Not right to the edge: a car swinging across at speed overshoots a little.
                    let edge = (room - 0.7).max(0.0);
                    let lat = (r.lateral + self.attack_side * squeeze).clamp(-edge, edge);
                    want_bias = lat - course.offset[(i + k) % n];
                    // Brake a little later than the line would: the move is won or lost here.
                    if braking_now {
                        target_v *= 1.0 + 0.02 * self.skill.aggression;
                    }
                }
                None => {
                    // Got alongside or by: the alongside rule below keeps us apart; the move is done.
                    if !rivals.iter().any(|r| r.gap.abs() < 5.0) {
                        self.attack = 0.0;
                        self.pressure = 0.0;
                    }
                }
            }
        }
        // Defend: a car close behind and quicker, a corner coming: cover the inside before the braking zone. One
        // move, made off the brakes, and never into a car that is already alongside.
        self.defend_cooldown = (self.defend_cooldown - dt).max(0.0);
        let chaser = rivals
            .iter()
            .filter(|r| r.gap < -4.0 && r.gap > -22.0 && (r.speed > v + 0.3 || r.gap > -10.0))
            .max_by(|a, b| a.gap.total_cmp(&b.gap));
        if self.defend <= 0.0
            && self.defend_cooldown == 0.0
            && chaser.is_some()
            && self.attack <= 0.0
            && self.mistake.is_none()
            && !braking_now
            && corner_side != 0.0
            && brake_in.is_some_and(|d| d < 30.0 + 2.5 * v)
            && !rivals.iter().any(|r| r.gap.abs() < 6.0)
        {
            // Not every time: covering costs time, and the bolder the driver the likelier.
            self.defend_cooldown = 6.0;
            if self.rng.uniform() < 0.2 + 0.6 * self.skill.aggression {
                self.defend = 3.0;
                self.defend_side = corner_side;
            }
        }
        if self.defend > 0.0 {
            self.defend -= dt;
            // Let go at the corner itself (from there the line is the quickest way round), or if the chaser has
            // already got a nose up the inside: moving across now would be a chop.
            let beaten = chaser
                .is_some_and(|r| r.gap > -10.0 && (r.lateral - my_lat) * self.defend_side > 0.8);
            if chaser.is_none() || beaten || course.centre[i].curvature.abs() > 0.02 && !braking_now
            {
                self.defend = 0.0;
            } else {
                let cover = self.defend_side * (0.45 + 0.25 * self.skill.aggression) * room;
                want_bias = cover - line_lat;
            }
        }

        // Then every car near enough to matter, nearest first.
        let mut ahead = std::mem::take(&mut self.ahead_buf);
        ahead.clear();
        ahead.extend(
            rivals
                .iter()
                .copied()
                .filter(|r| r.gap > -5.0 && r.gap < 60.0),
        );
        ahead.sort_by(|a, b| a.gap.abs().total_cmp(&b.gap.abs()));
        let mut passing = self.attack > 0.0 && lead.is_some();
        let mut alongside = std::mem::take(&mut self.alongside_buf);
        alongside.clear();
        for r in &ahead {
            let closing = v - r.speed;
            if r.gap > 2.0 {
                // Where we'll be when we get there, on our current plan.
                let k = (r.gap / SPACING) as usize;
                let planned = course.offset[(i + k) % n] + self.bias;
                let overlap_now = (r.lateral - my_lat).abs() < ABREAST - 0.2;
                let overlap_planned = (r.lateral - planned).abs() < ABREAST - 0.2;
                // Start a pass early enough to get across at the closing speed (about 2 m/s sideways).
                let horizon = 10.0 + closing.max(0.0) * (2.5 + 1.5 * self.skill.aggression);
                // A stopped or crawling car (spun, broken down, parked on the grid) is always gone round, even
                // once we have slowed to its speed behind it: waiting for it to move could take for ever. (But not
                // off the grid, where everyone is stopped and about to go.)
                let blocking = r.speed < 2.0 && self.lane.is_none();
                // (Not by swerving out under hard braking, which spins a car: moves start before the braking zone.)
                if !passing
                    && (overlap_planned || overlap_now)
                    && (closing > 0.3 && (!braking_now || self.bias.abs() > 1.0) || blocking)
                    && r.gap < horizon
                {
                    let left_room = room - r.lateral;
                    let right_room = room + r.lateral;
                    let inside_left = next_turn > 0.02;
                    let inside_right = next_turn < -0.02;
                    let go_left = if inside_left && left_room > squeeze {
                        true
                    } else if inside_right && right_room > squeeze {
                        false
                    } else {
                        left_room >= right_room
                    };
                    let free = if go_left { left_room } else { right_room };
                    if free > squeeze {
                        let lat = if go_left {
                            r.lateral + squeeze
                        } else {
                            r.lateral - squeeze
                        };
                        // The bias is added to the line wherever we are on it, and the line can sweep across
                        // the road before we get there: measure it against the line at the car we are passing.
                        want_bias = lat - course.offset[(i + k) % n];
                        passing = true;
                    }
                }
                // Until we're beside them, never arrive faster than we could stop behind them if they braked as
                // hard as they can (they are braking too, so this lets a driver close right up in a braking zone).
                if overlap_now {
                    let room_to_stop = (r.gap - 5.5).max(0.0);
                    let decel = 7.0 + 1.0 * self.skill.aggression;
                    let mut cap = (r.speed.max(0.0).powi(2) + 2.0 * decel * room_to_stop).sqrt();
                    if passing && r.gap > 4.5 {
                        // Edging out round a slow or stopped car: keep rolling so the wheels can steer us clear.
                        cap = cap.max(2.5);
                    } else if passing && r.gap > 2.5 && (r.lateral - my_lat).abs() > 0.8 {
                        // Nose to their corner: creep, steering out, rather than stop where we can't.
                        cap = cap.max(1.2);
                    }
                    target_v = target_v.min(cap);
                }
            } else {
                // Alongside: keep at least a car's width apart (on top of whatever else we want: passing a third
                // car may take us further out still).
                let sep = my_lat - r.lateral;
                // (A car only just overlapping from behind gives way: it is the one that has to fit in.)
                if sep.abs() < ABREAST + 0.3 && r.gap > -3.0 {
                    let away = if sep >= 0.0 { 1.0 } else { -1.0 };
                    alongside.push((r.lateral + away * (ABREAST + 0.2), away));
                    self.defend = 0.0;
                    // On the outside of a car that is ahead into a corner: a cautious driver gives it up and tucks
                    // in behind rather than be squeezed off.
                    let outside = sep * next_turn < 0.0 && next_turn.abs() > 0.02;
                    if outside && r.gap > 1.0 && self.skill.aggression < 0.6 {
                        target_v = target_v.min(r.speed - 0.5);
                        self.attack = 0.0;
                    }
                }
            }
        }
        for &(bound, away) in &alongside {
            let lat = line_lat + want_bias;
            want_bias = if away > 0.0 {
                lat.max(bound)
            } else {
                lat.min(bound)
            } - line_lat;
        }
        self.ahead_buf = ahead;
        self.alongside_buf = alongside;
        // Never move across into a car that overlaps us lengthwise: hold the line we have beside it.
        for r in rivals.iter().filter(|r| r.gap > -3.5 && r.gap < 5.0) {
            let side = r.lateral - my_lat;
            if side.abs() < 0.8 {
                continue; // nose to tail: the rules above deal with it
            }
            let lat = line_lat + want_bias;
            let limit = r.lateral - side.signum() * ABREAST;
            if side > 0.0 && lat > limit || side < 0.0 && lat < limit {
                want_bias = limit.clamp(my_lat.min(lat), my_lat.max(lat)) - line_lat;
            }
        }
        // Pit stop: steer to the box and stop on its mark.
        let mut braking_to_stop = false;
        if let Some(p) = self.pit {
            let mut dist = course.gap(i, p.index);
            if dist.abs() < 40.0 {
                // Close by: measure exactly, along the road at the box.
                let c = &course.centre[p.index % n];
                dist = (c.pos[0] - pos.x) * c.dir[0] + (c.pos[1] - pos.y) * c.dir[1];
            }
            if dist > -3.0 && dist < 250.0 {
                want_bias = p.lateral - line_lat;
                // Brake gently (3 m/s²) to stop on the mark, creeping the last few metres.
                let stop = (2.0 * 3.0 * dist.max(0.0)).sqrt();
                target_v = target_v.min(if dist > 0.3 { stop.max(1.0) } else { 0.0 });
                braking_to_stop = dist <= 0.3 || v < 1.5 && dist < 3.0;
            }
        }
        let lim = room;
        want_bias = (line_lat + want_bias).clamp(-lim, lim) - line_lat;
        // Move across at up to 1.2 to 2.7 m/s, easing in as the car nears where it is going so it doesn't overshoot
        // (at speed an overshoot near the edge puts a wheel on the grass).
        let diff = want_bias - self.bias;
        let rate = (1.2 + 1.5 * self.skill.aggression).min(0.3 + 0.9 * diff.abs()) * dt;
        self.bias += diff.clamp(-rate, rate);
        // Tyres past their peak: how far, front and rear (1 is at the peak slip angle).
        let p = &car.params;
        let sat = |a: usize, b: usize| {
            let f = |k: usize| {
                car.wheels[k].slip_angle.tan().abs() / p.corners[k].tyre.peak_tan_alpha.max(1e-3)
            };
            0.5 * (f(a) + f(b))
        };
        let (front, rear) = (sat(0, 1), sat(2, 3));
        self.caution = if front > 1.3 {
            (self.caution + 1.5 * dt).min(1.0)
        } else {
            (self.caution - 0.15 * dt).max(0.0)
        };
        target_v *= 1.0 - 0.06 * self.caution;
        // Trouble worth remembering: well past the tyres' grip, or a long way off the line.
        self.trouble_cooldown = (self.trouble_cooldown - dt).max(0.0);
        let path_off = my_lat - (line_lat + self.bias);
        // (Not while making a move, defending, racing close or making a mistake: those are the driver's doing, not
        // the corner's, and learning from them would slow the whole field.)
        if self.trouble_cooldown == 0.0
            && self.attack <= 0.0
            && self.defend <= 0.0
            && self.mistake.is_none()
            && !rivals.iter().any(|r| r.gap.abs() < 15.0)
            && v > 8.0
            && (front > 1.45 || rear > 1.45 || path_off.abs() > 1.8)
        {
            self.trouble = Some(i);
            self.trouble_cooldown = 0.5;
        }
        // Running wide of the path on the outside of a corner: ease off until the car is back on it.
        let path_err = my_lat - (line_lat + self.bias);
        let turning = course.centre[i].curvature;
        if path_err * turning < 0.0 && path_err.abs() > 0.8 {
            target_v *= 1.0 - 0.07 * (path_err.abs() - 0.8).min(4.0);
        }
        let on_grass = my_lat.abs() > course.half_width + 0.5;
        if on_grass {
            target_v = target_v.min(v.max(8.0) * 0.8);
        }
        if self.bias.abs() > 0.5 {
            // Off the ideal line the corners are tighter: give up a little speed.
            target_v *= 1.0 - 0.06 * (self.bias.abs() / 3.0).min(1.0);
        }

        // --- Steering: pure pursuit from the rear axle.
        let axle = (pos.x - fx * p.cg_to_rear, pos.y - fy * p.cg_to_rear);
        let look = (3.0 + 0.38 * v.abs()).clamp(6.0, 36.0);
        let k = (look / SPACING).round().max(1.0) as usize;
        let j = (i + k) % n;
        let lat_j = (course.offset[j] + self.bias).clamp(-lim, lim);
        let t = course.point(j, lat_j);
        let (dx, dy) = (t[0] - axle.0, t[1] - axle.1);
        let ahead = dx * fx + dy * fy;
        let left = -dx * fy + dy * fx;
        let d2 = (ahead * ahead + left * left).max(1.0);
        let kappa = 2.0 * left / d2;
        let yaw_rate = car.body.ang_vel.z;
        let yaw_gain = if rear > 1.15 { 0.12 } else { 0.05 };
        // Plus a cross-track term (as in the Stanley controller) so a car that has run wide is pulled back firmly
        // rather than only aimed back at a point far ahead.
        let cross = (-1.2 * path_err / (v.abs() + 3.0))
            .atan()
            .clamp(-0.12, 0.12);
        // And damping on how fast the car is drifting across its path, so that catching up with a path that has
        // moved sideways (a change of line) doesn't swing the car past it.
        let drift = {
            let c = &course.centre[i];
            let vel = car.body.vel;
            let car_lat_speed = vel.x * -c.dir[1] + vel.y * c.dir[0];
            let path_slope = (course.offset[(i + 1) % n] - course.offset[i]) / SPACING;
            car_lat_speed - path_slope * v
        };
        let damp = (-0.5 * drift / (v.abs() + 3.0)).clamp(-0.06, 0.06);
        let mut delta =
            (p.wheelbase * kappa).atan() + yaw_gain * (v * kappa - yaw_rate) + cross + damp;
        if front > 1.3 && delta.abs() > 1e-3 {
            // Understeering: more lock only scrubs. Take off what is past the peak so the fronts bite again.
            let peak = p.corners[0].tyre.peak_tan_alpha.atan();
            let over = 0.5 * (car.wheels[0].slip_angle.abs() + car.wheels[1].slip_angle.abs())
                - 1.25 * peak;
            delta = delta.signum() * (delta.abs() - over.max(0.0)).max(0.5 * delta.abs());
        }
        if rear > 1.25 && v > 3.0 {
            // The rear is sliding: steer into the slide, towards where the car is going (opposite lock), and damp
            // the spin, more the further past the rear tyres' grip.
            let vel = car.body.vel;
            let beta = (-vel.x * fy + vel.y * fx).atan2(vel.x * fx + vel.y * fy);
            let w = ((rear - 1.25) * 2.0).min(1.0);
            delta = delta * (1.0 - w) + (beta + 0.25 * (v * kappa - yaw_rate)) * w;
        }
        if v < 0.0 {
            delta = -delta;
        }
        let steer = (delta / p.max_steer).clamp(-1.0, 1.0);
        // A touch of smoothing (about 30 ms) so the wheel doesn't chatter.
        let a = (dt / 0.03).min(1.0);
        self.steer += (steer - self.steer) * a;

        // --- Pedals.
        let e = target_v - v;
        let (mut throttle, mut brake) = if braking_to_stop {
            (0.0, 1.0)
        } else if e > -0.3 {
            ((0.55 + 0.45 * e).clamp(0.0, 1.0), 0.0)
        } else if e > -0.9 {
            (0.0, 0.0)
        } else {
            (0.0, ((-e - 0.9) * 0.5).clamp(0.0, 1.0))
        };
        if front > 1.3 {
            // Understeering: no more power, but don't lift off completely mid-corner (that swings the tail out).
            throttle = throttle.min(0.3);
        }
        if front.max(rear) > 1.1 && !braking_to_stop {
            // Cornering hard: only a light brake, trailed, or the tyres lose their sideways grip.
            brake = brake.min(0.35);
        }
        // Feed the power in as the rear tyres' sideways grip allows (a rear-drive car would spin otherwise).
        throttle = throttle.min((2.0 - rear).clamp(0.1, 1.0));
        if on_grass {
            throttle = throttle.min(0.5);
        }
        (
            Controls {
                throttle,
                brake,
                steer: self.steer,
                ..Default::default()
            },
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode::Mode;
    use crate::world::{Environment, World};
    use crate::TrackGround;

    const MX5: &str = include_str!("../../../vehicles/mx5-nd2.json");
    const TEST_LOOP: &str = include_str!("../../../tracks/test-loop.json");

    /// Drive `laps` laps alone; answer the lap times and the most the car strayed from the centreline.
    fn solo(pace: f64, laps: usize) -> (Vec<f64>, f64, usize) {
        let spec = apex_spec::parse_vehicle(MX5).unwrap();
        let track = apex_spec::parse_track(TEST_LOOP).unwrap();
        let limits = CarLimits::from_spec(&spec).unwrap();
        let mut course = Course::new(&track, Some(&limits)).unwrap();
        let practice = course.calibrate(
            &track,
            ai_vehicle(&spec, Mode::Realistic).unwrap(),
            8,
            Environment::default(),
        );
        assert!(practice >= 2);
        let mut world = World::new(Box::new(TrackGround::new(&track)), Environment::default());
        let s = course.centre[0];
        let id = world.add_vehicle(
            ai_vehicle(&spec, Mode::Realistic).unwrap(),
            s.pos[0],
            s.pos[1],
            s.dir[1].atan2(s.dir[0]),
        );
        let skill = Skill {
            pace,
            consistency: 1.0,
            aggression: 0.5,
        };
        let mut d = AiDriver::new(skill, 1, 0);
        let n = course.len();
        let (mut last, mut times, mut worst, mut resets) = (0usize, Vec::new(), 0.0f64, 0);
        let mut lap_start = 0.0;
        let dt = 0.004;
        while times.len() < laps && world.time < 400.0 {
            let (c, reset) = d.drive(&course, world.vehicle(id), &[], dt);
            if reset {
                resets += 1;
                let p = course.centre[d.index()];
                world.place_vehicle(id, p.pos[0], p.pos[1], p.dir[1].atan2(p.dir[0]));
                d.placed(d.index());
                continue;
            }
            world.set_controls(id, c);
            world.step(dt);
            let i = d.index();
            let b = world.vehicle(id).body.pos;
            worst = worst.max(course.lateral(i, b.x, b.y).abs());
            if last > n * 3 / 4 && i < n / 4 {
                times.push(world.time - lap_start);
                lap_start = world.time;
            }
            last = i;
        }
        (times, worst, resets)
    }

    #[test]
    fn a_driver_laps_the_test_loop_on_the_asphalt() {
        let (times, worst, resets) = solo(0.96, 3);
        assert_eq!(times.len(), 3, "laps {times:?}");
        assert_eq!(resets, 0);
        let half = apex_spec::parse_track(TEST_LOOP).unwrap().width_m / 2.0;
        // On the asphalt or the kerb (0.9 m) at worst.
        assert!(
            worst < half + 1.0,
            "strayed {worst:.2} m (half width {half})"
        );
        // Flying laps are steady.
        assert!((times[1] - times[2]).abs() < 1.0, "{times:?}");
    }

    #[test]
    fn slower_pace_means_slower_laps() {
        let (fast, ..) = solo(0.96, 2);
        let (slow, ..) = solo(0.88, 2);
        assert!(slow[1] > fast[1] + 1.0, "fast {fast:?} slow {slow:?}");
    }

    #[test]
    fn fields_spread_and_rng_is_repeatable() {
        let a = Skill::for_field(0.5, 0, 6, 7);
        let b = Skill::for_field(0.5, 5, 6, 7);
        assert!(a.pace > b.pace);
        assert_eq!(a, Skill::for_field(0.5, 0, 6, 7));
        let mut r = Rng::new(3);
        let x: Vec<f64> = (0..100).map(|_| r.uniform()).collect();
        assert!(x.iter().all(|v| (0.0..1.0).contains(v)));
    }
}
