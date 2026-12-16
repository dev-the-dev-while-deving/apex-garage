//! Endless mode's road traffic: cars, vans, trucks, buses and auto-rickshaws that drive the generated road in both
//! directions, for the player to weave past.
//!
//! Traffic is cheap on purpose: each vehicle is a point that moves along the road's centreline at an offset for its
//! lane, keeps a gap to the one in front, slows for bends (crawling round hairpins) and for the player's car in its
//! lane. Only the player's car is a full physics model. When the two touch, [`apex_sim::contact::obstacle`] gives
//! the player's car its kick and the traffic vehicle loses its speed and stops for a few seconds with its hazards
//! on, then moves off again.
//!
//! Vehicles appear out of sight ahead (and, more rarely, behind) and are dropped once far behind, so there are only
//! ever a dozen or so. Everything comes from the seed and the vehicles' own state, so it costs nothing to send.

use apex_sim::contact::obstacle;
use apex_sim::DVec3;
use apex_sim::{Footprint, Kick, Vehicle};
use apex_spec::endless::{Biome, Endless, RoadPoint, STEP};

/// Offset of a lane's centre from the road's centreline, m. Traffic keeps right.
pub const LANE: f64 = 2.3;
/// Lateral grip traffic drivers allow themselves in bends, m/s².
const BEND_ACCEL: f64 = 2.6;
/// How hard traffic speeds up and brakes, m/s².
const ACCEL: f64 = 1.4;
const BRAKE: f64 = 5.0;
/// Time gap traffic keeps to the vehicle in front, s, plus a standing gap, m.
const HEADWAY: f64 = 1.8;
const STANDING: f64 = 9.0;
/// How long a vehicle stops after a bump, s.
const STOP_AFTER_BUMP: f64 = 6.0;
/// Traffic is kept between this far behind and ahead of the player, m.
const BEHIND: f64 = 350.0;
const AHEAD: f64 = 950.0;
/// Numbers in the state for each vehicle (see [`Traffic::state`]).
pub const STRIDE: usize = 8;

/// The kinds of vehicle on the road.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Hatch = 0,
    Van = 1,
    Truck = 2,
    Bus = 3,
    /// A three-wheeled auto-rickshaw.
    Auto = 4,
}

impl Kind {
    /// Half length and half width, m, and mass, kg (estimated, typical of the type).
    fn size(self) -> (Footprint, f64) {
        let (l, w, m) = match self {
            Kind::Hatch => (2.0, 0.85, 1100.0),
            Kind::Van => (2.4, 0.95, 1900.0),
            Kind::Truck => (3.8, 1.25, 9000.0),
            Kind::Bus => (5.5, 1.25, 11000.0),
            Kind::Auto => (1.4, 0.7, 450.0),
        };
        (
            Footprint {
                half_length: l,
                half_width: w,
            },
            m,
        )
    }

    /// The wake it leaves: share of a following car's drag it takes away right behind it, and how far back the
    /// wake reaches (the distance over which that falls to about a third), m. Estimated: road and wind-tunnel
    /// tests find around half the drag gone a few metres behind a lorry, and much less behind a small car.
    fn wake(self) -> (f64, f64) {
        match self {
            Kind::Hatch => (0.25, 12.0),
            Kind::Van => (0.35, 16.0),
            Kind::Truck => (0.5, 28.0),
            Kind::Bus => (0.5, 30.0),
            Kind::Auto => (0.12, 7.0),
        }
    }

    /// Speed the driver likes on an open road, m/s, before a little personal variation.
    fn cruise(self) -> f64 {
        match self {
            Kind::Hatch => 22.0,
            Kind::Van => 20.0,
            Kind::Truck => 16.0,
            Kind::Bus => 17.0,
            Kind::Auto => 11.0,
        }
    }
}

/// One vehicle of traffic.
#[derive(Clone, Copy, Debug)]
pub struct Car {
    /// Distance along the road, m, and which way it drives (+1 the road's own direction, -1 oncoming).
    pub s: f64,
    pub dir: f64,
    pub speed: f64,
    cruise: f64,
    pub kind: Kind,
    /// Paint, an index into the renderer's palette.
    pub paint: u8,
    /// Seconds left standing after a bump.
    stopped: f64,
    /// Braking now (for its brake lights).
    pub braking: bool,
}

/// The road's traffic in Endless mode.
pub struct Traffic {
    rng: u64,
    pub cars: Vec<Car>,
    /// Time to the next try at adding a vehicle, s.
    spawn_in: f64,
    /// Whether the road has had its first traffic (spread along it, some already in sight).
    filled: bool,
    /// Share of the usual number of vehicles (0 for an empty road).
    pub density: f64,
    /// Things in the lanes that traffic stops for (cows, rocks, a train at a crossing): `(s, lat)`, lat m left of
    /// the centreline. Set before each step.
    pub blocks: Vec<(f64, f64)>,
}

fn mix(h: u64) -> u64 {
    let mut h = h;
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^ (h >> 33)
}

/// The road at `s`, between samples: position, unit direction and height.
pub(crate) fn road_at(road: &Endless, s: f64) -> Option<(DVec3, DVec3)> {
    let k = (s / STEP).floor();
    let a = road.at(k * STEP)?;
    let b = road.at((k + 1.0) * STEP).unwrap_or(a);
    let t = s / STEP - k;
    let lerp = |p: &RoadPoint, q: &RoadPoint| {
        DVec3::new(
            p.pos[0] + (q.pos[0] - p.pos[0]) * t,
            p.pos[1] + (q.pos[1] - p.pos[1]) * t,
            p.z + (q.z - p.z) * t,
        )
    };
    let d = DVec3::new(
        a.dir[0] + (b.dir[0] - a.dir[0]) * t,
        a.dir[1] + (b.dir[1] - a.dir[1]) * t,
        0.0,
    );
    Some((lerp(&a, &b), d.normalize_or(DVec3::X)))
}

impl Car {
    /// Where it is: centre on the ground, heading.
    pub fn pose(&self, road: &Endless) -> Option<(DVec3, f64)> {
        let (p, d) = road_at(road, self.s)?;
        let left = DVec3::new(-d.y, d.x, 0.0);
        // Keep right: for traffic going the road's way that is to the road's right, for oncoming to its left.
        let pos = p - left * (LANE * self.dir);
        let travel = d * self.dir;
        Some((pos, travel.y.atan2(travel.x)))
    }

    fn velocity(&self, heading: f64) -> DVec3 {
        DVec3::new(heading.cos(), heading.sin(), 0.0) * self.speed
    }
}

impl Traffic {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: mix(seed ^ 0x7AFF_1C00) | 1,
            cars: Vec::new(),
            spawn_in: 0.0,
            filled: false,
            blocks: Vec::new(),
            density: 1.0,
        }
    }

    fn next(&mut self) -> f64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// How many vehicles the road carries around the player in `biome`.
    fn wanted(&self, biome: Biome) -> usize {
        let n: f64 = match biome {
            Biome::Meadow => 7.0,
            Biome::Forest => 5.0,
            Biome::Desert => 3.0,
            Biome::Alpine => 5.0,
            Biome::Ghat => 8.0,
            Biome::Pass => 4.0,
            Biome::Canyon => 3.0,
            // The city is the busiest: traffic to weave through under the neon.
            Biome::City => 10.0,
            // Empty country: the odd lorry across the sand and salt, a few cars over the lava and the ice.
            Biome::Dunes | Biome::SaltFlat => 2.0,
            Biome::Volcanic | Biome::Tundra => 3.0,
            Biome::Marsh => 4.0,
            Biome::Vineyard => 6.0,
        };
        (n * self.density).round() as usize
    }

    fn pick_kind(&mut self, biome: Biome) -> Kind {
        let r = self.next();
        match biome {
            // Ghat roads: lorries, buses and autos as well as cars.
            Biome::Ghat => match r {
                r if r < 0.35 => Kind::Hatch,
                r if r < 0.5 => Kind::Van,
                r if r < 0.72 => Kind::Truck,
                r if r < 0.85 => Kind::Bus,
                _ => Kind::Auto,
            },
            Biome::Pass
            | Biome::Desert
            | Biome::Canyon
            | Biome::Dunes
            | Biome::SaltFlat
            | Biome::Volcanic
            | Biome::Tundra => match r {
                r if r < 0.45 => Kind::Hatch,
                r if r < 0.65 => Kind::Van,
                r if r < 0.9 => Kind::Truck,
                _ => Kind::Bus,
            },
            _ => match r {
                r if r < 0.6 => Kind::Hatch,
                r if r < 0.8 => Kind::Van,
                r if r < 0.93 => Kind::Truck,
                _ => Kind::Bus,
            },
        }
    }

    /// Move the traffic on by `dt` seconds around the player's car (`player`, at `player_s` along the road), and
    /// collide it with that car. Returns the kick for the player's car, if anything hit it.
    pub fn step(
        &mut self,
        dt: f64,
        road: &Endless,
        player: &Vehicle,
        player_fp: Footprint,
        player_s: f64,
    ) -> Option<Kick> {
        // Forget what is far away; add vehicles out of sight when there are too few.
        if self.density <= 0.0 {
            self.cars.clear();
        }
        self.cars
            .retain(|c| c.s > player_s - BEHIND && c.s < player_s + AHEAD + 100.0);
        let biome = road
            .at(player_s)
            .map_or(Biome::Meadow, |p| road.biome(p.pos[0], p.pos[1]));
        if !self.filled {
            self.filled = true;
            for i in 0..self.wanted(biome) {
                let at = player_s + 80.0 + i as f64 * 110.0 + self.next() * 60.0;
                let dir = if self.next() < 0.5 { 1.0 } else { -1.0 };
                self.spawn_at(road, biome, player_s, dir, at);
            }
        }
        self.spawn_in -= dt;
        if self.spawn_in <= 0.0 && self.cars.len() < self.wanted(biome) {
            self.spawn_in = 0.6 + self.next();
            self.spawn(road, biome, player_s);
        }

        // Where the player's car is on the road, to give way to it.
        let pp = player.body.pos;
        let player_lane = road_at(road, player_s).map(|(p, d)| {
            let left = DVec3::new(-d.y, d.x, 0.0);
            (pp - p).dot(left)
        });

        let snapshot: Vec<(f64, f64)> = self.cars.iter().map(|c| (c.s, c.dir)).collect();
        for i in 0..self.cars.len() {
            let c = self.cars[i];
            let mut want = c.cruise;
            // Slow for the bends ahead (hairpins down to a crawl).
            let mut k: f64 = 0.0;
            for j in 0..30 {
                if let Some(p) = road.at(c.s + c.dir * j as f64 * 2.5) {
                    k = k.max(p.curvature.abs());
                }
            }
            want = want.min((BEND_ACCEL / k.max(1e-4)).sqrt());
            // Keep a gap to whatever is ahead in the same lane: other traffic, or the player's car.
            let mut gap = f64::MAX;
            for &(s, d) in &snapshot {
                let ahead = (s - c.s) * c.dir;
                if d == c.dir && ahead > 0.1 {
                    gap = gap.min(ahead);
                }
            }
            for &(s, lat) in &self.blocks {
                let ahead = (s - c.s) * c.dir;
                if (lat + LANE * c.dir).abs() < 2.2 && ahead > 0.0 {
                    gap = gap.min(ahead);
                }
            }
            if let Some(lat) = player_lane {
                let ahead = (player_s - c.s) * c.dir;
                if (lat + LANE * c.dir).abs() < 2.0 && ahead > 0.0 {
                    gap = gap.min(ahead);
                }
            }
            want = want.min(((gap - STANDING) / HEADWAY).max(0.0));
            let car = &mut self.cars[i];
            if car.stopped > 0.0 {
                car.stopped -= dt;
                want = 0.0;
            }
            let before = car.speed;
            car.speed = if want > car.speed {
                (car.speed + ACCEL * dt).min(want)
            } else {
                (car.speed - BRAKE * dt).max(want)
            };
            car.braking = car.speed < before - 0.5 * dt || car.stopped > 0.0;
            car.s += car.dir * car.speed * dt;
        }

        // Contact with the player's car.
        let mut kick: Option<Kick> = None;
        for car in &mut self.cars {
            if (car.s - player_s).abs() > 20.0 {
                continue;
            }
            let Some((pos, heading)) = car.pose(road) else {
                continue;
            };
            let (fp, mass) = car.kind.size();
            let centre = pos + DVec3::Z * player_fp.half_width.min(0.6);
            let centre = DVec3::new(centre.x, centre.y, pp.z.clamp(pos.z - 0.5, pos.z + 1.5));
            if let Some((k, dv)) = obstacle(
                player,
                player_fp,
                centre,
                heading,
                car.velocity(heading),
                fp,
                mass,
            ) {
                // The traffic vehicle loses what the bump took and stops for a while.
                let along = DVec3::new(heading.cos(), heading.sin(), 0.0);
                car.speed = (car.speed + dv.dot(along)).max(0.0);
                if dv.length() > 0.5 {
                    car.stopped = STOP_AFTER_BUMP;
                }
                let sum = kick.unwrap_or_default();
                kick = Some(Kick {
                    dpos: sum.dpos + k.dpos,
                    dvel: sum.dvel + k.dvel,
                    dang: sum.dang + k.dang,
                });
            }
        }
        kick
    }

    /// Put a vehicle on the road at `s` driving `dir` (+1 the road's way), at `speed` (for tests and events).
    pub fn place(&mut self, s: f64, dir: f64, kind: Kind, speed: f64) {
        self.cars.push(Car {
            s,
            dir,
            speed,
            cruise: speed,
            kind,
            paint: 0,
            stopped: 0.0,
            braking: false,
        });
    }

    /// Whether the vehicle `i` is standing after a bump.
    pub fn bumped(&self, i: usize) -> bool {
        self.cars.get(i).is_some_and(|c| c.stopped > 0.0)
    }

    fn spawn(&mut self, road: &Endless, biome: Biome, player_s: f64) {
        // Mostly oncoming traffic far ahead and slower traffic ahead to catch up with; sometimes a faster car
        // coming up from behind.
        let r = self.next();
        let (dir, s) = if r < 0.5 {
            (-1.0, player_s + 700.0 + self.next() * 220.0)
        } else if r < 0.9 {
            (1.0, player_s + 450.0 + self.next() * 400.0)
        } else {
            (1.0, player_s - BEHIND + 20.0)
        };
        self.spawn_at(road, biome, player_s, dir, s);
    }

    fn spawn_at(&mut self, road: &Endless, biome: Biome, player_s: f64, dir: f64, s: f64) {
        if road.at(s + 4.0).is_none() || road.at(s - 4.0).is_none() {
            return;
        }
        // Not on top of another vehicle in the same lane.
        if self
            .cars
            .iter()
            .any(|c| c.dir == dir && (c.s - s).abs() < 60.0)
        {
            return;
        }
        let kind = self.pick_kind(biome);
        let behind = s < player_s;
        let cruise = kind.cruise() * (0.85 + 0.3 * self.next()) * if behind { 1.35 } else { 1.0 };
        let paint = (self.next() * 8.0) as u8;
        self.cars.push(Car {
            s,
            dir,
            speed: cruise * 0.8,
            cruise,
            kind,
            paint,
            stopped: 0.0,
            braking: false,
        });
    }

    /// Share of drag the traffic's wakes take from a car at `pos` heading `fwd` (unit, flat) whose nose is
    /// `nose` m ahead of `pos`: 0 in clean air, up to [`apex_sim::vehicle::MAX_SLIPSTREAM`] tucked in behind a
    /// truck. Only vehicles going the same way count; wakes overlap as `1 - product of (1 - each)`.
    pub fn slipstream(&self, road: &Endless, pos: DVec3, fwd: DVec3, nose: f64) -> f64 {
        let left = DVec3::new(-fwd.y, fwd.x, 0.0);
        let mut clean = 1.0;
        for c in &self.cars {
            let Some((p, h)) = c.pose(road) else {
                continue;
            };
            let heading = DVec3::new(h.cos(), h.sin(), 0.0);
            if heading.dot(fwd) < 0.8 {
                continue;
            }
            let rel = p - pos;
            let (fp, _) = c.kind.size();
            let gap = rel.dot(fwd) - fp.half_length - nose;
            if gap < 0.0 {
                continue;
            }
            let (share, reach) = c.kind.wake();
            // Full shelter while lined up within the vehicle's width, fading out over a metre beyond it.
            let side = rel.dot(left).abs() - fp.half_width;
            let lined_up = (1.0 - side.max(0.0)).max(0.0);
            clean *= 1.0 - share * (-gap / reach).exp() * lined_up;
        }
        (1.0 - clean).clamp(0.0, apex_sim::vehicle::MAX_SLIPSTREAM)
    }

    /// The traffic for the renderer, [`STRIDE`] numbers each: `[x, y, z, heading, kind, paint, braking, hazard]`.
    pub fn state(&self, road: &Endless) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.cars.len() * STRIDE);
        for c in &self.cars {
            if let Some((p, h)) = c.pose(road) {
                out.extend_from_slice(&[
                    p.x as f32,
                    p.y as f32,
                    p.z as f32,
                    h as f32,
                    c.kind as u8 as f32,
                    c.paint as f32,
                    c.braking as u8 as f32,
                    (c.stopped > 0.0) as u8 as f32,
                ]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A truck 6 m ahead of the car's nose, going the same way in the same lane.
    fn lined_up(dir: f64, side: f64, gap: f64) -> f64 {
        let mut road = Endless::new(3);
        road.ensure(600.0);
        let mut t = Traffic::new(3);
        t.density = 0.0;
        let s_car = 200.0;
        let (truck, _) = Kind::Truck.size();
        t.place(
            s_car + 2.5 + truck.half_length + gap,
            dir,
            Kind::Truck,
            16.0,
        );
        let me = Car {
            s: s_car,
            dir: 1.0,
            speed: 0.0,
            cruise: 0.0,
            kind: Kind::Hatch,
            paint: 0,
            stopped: 0.0,
            braking: false,
        };
        let (p, h) = me.pose(&road).unwrap();
        let fwd = DVec3::new(h.cos(), h.sin(), 0.0);
        let left = DVec3::new(-fwd.y, fwd.x, 0.0);
        t.slipstream(&road, p + left * side, fwd, 2.5)
    }

    #[test]
    fn a_truck_ahead_takes_drag_away_and_its_wake_fades_with_distance() {
        let close = lined_up(1.0, 0.0, 3.0);
        let far = lined_up(1.0, 0.0, 40.0);
        assert!((0.35..0.6).contains(&close), "{close}");
        assert!(far < 0.15 && far < close, "{far}");
    }

    #[test]
    fn no_slipstream_beside_the_wake_or_from_oncoming_traffic() {
        assert!(lined_up(1.0, 3.5, 3.0) < 1e-9);
        assert!(lined_up(-1.0, 0.0, 3.0) < 1e-9);
    }
}
