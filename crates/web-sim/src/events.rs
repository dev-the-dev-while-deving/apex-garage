//! Endless mode's roadside events: cows wandering across the road, rockfall on the mountain roads, and trains
//! through the level crossings. Like the traffic they are kinematic (only the player's car is full physics): each
//! thing is a point on the road with a footprint and a mass, and the car bumps off it through
//! [`apex_sim::contact::obstacle`]. They are decided from the run's seed as the car drives, out of sight ahead.

use apex_sim::contact::obstacle;
use apex_sim::DVec3;
use apex_sim::{Footprint, Kick, Vehicle};
use apex_spec::endless::{Biome, Endless, Feature, ROAD_WIDTH};

use crate::traffic::{road_at, LANE};

/// Renderer kinds (see `apex_render::traffic`): after the five vehicles.
pub const COW: u8 = 5;
pub const ROCK: u8 = 6;
pub const LOCO: u8 = 7;
pub const WAGON: u8 = 8;

/// How far ahead events are set up, m (out of sight, before the car gets there).
const SET_AHEAD: f64 = 520.0;
/// Road between tries at an event, m (plus up to as much again).
const EVERY: f64 = 450.0;
/// A cow's walking pace across the road, m/s (estimated, a slow amble).
const COW_PACE: f64 = 0.7;
/// Train speed through a crossing, m/s (estimated, a slow rural line), and its wagons: half length, m.
const TRAIN_SPEED: f64 = 18.0;
const WAGON_HALF: f64 = 7.0;
const WAGONS: usize = 6;
/// Gap between wagons, m.
const COUPLING: f64 = 1.0;

/// A cow or a fallen rock on or beside the road.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub kind: u8,
    /// Distance along the road, m, and how far left of the centreline, m.
    pub s: f64,
    pub lat: f64,
    /// Sideways speed, m/s (cows crossing), and the side it is heading for.
    vlat: f64,
    /// Seconds a cow stands still before walking on.
    pause: f64,
    /// Paint (hide colour for cows, size for rocks).
    pub paint: u8,
}

/// A train through a level crossing.
#[derive(Clone, Copy, Debug)]
pub struct Train {
    /// The crossing, m along the road.
    pub s: f64,
    /// Position of the locomotive's front along the rails, m from the road's centreline (left positive), and which
    /// way it is going (+1 to the left).
    pub x: f64,
    pub dir: f64,
}

impl Train {
    fn length() -> f64 {
        (WAGONS + 1) as f64 * (2.0 * WAGON_HALF + COUPLING)
    }

    /// Whether any of it is within `m` metres of the road's centreline.
    fn near_road(&self, m: f64) -> bool {
        let head = self.x * self.dir;
        let tail = head - Self::length();
        head > -m && tail < m
    }

    /// Centres of the locomotive and wagons along the rails, m from the road's centreline.
    fn cars(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        (0..=WAGONS).map(move |i| {
            let back = WAGON_HALF + i as f64 * (2.0 * WAGON_HALF + COUPLING);
            (i, self.x - self.dir * back)
        })
    }
}

pub struct Events {
    rng: u64,
    pub things: Vec<Thing>,
    pub trains: Vec<Train>,
    /// Road distance of the next try at an event.
    next_at: f64,
    /// Crossings already decided (with or without a train).
    crossings: Vec<f64>,
    /// Something to tell the driver about, taken by [`Events::take_news`].
    news: Option<&'static str>,
    /// Off for an empty road (and in tests that want one).
    pub on: bool,
}

fn mix(h: u64) -> u64 {
    let mut h = h;
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^ (h >> 33)
}

/// Half length, half width (m) and mass (kg, estimated) of a thing.
fn size(kind: u8, paint: u8) -> (Footprint, f64) {
    let (l, w, m) = match kind {
        COW => (1.05, 0.4, 450.0),
        ROCK => {
            let r = 0.55 + 0.2 * paint as f64;
            (r, r, 2400.0 * r * r * r)
        }
        LOCO => (WAGON_HALF, 1.5, 80_000.0),
        _ => (WAGON_HALF, 1.5, 30_000.0),
    };
    (
        Footprint {
            half_length: l,
            half_width: w,
        },
        m,
    )
}

impl Events {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: mix(seed ^ 0xC0C0_EE17) | 1,
            things: Vec::new(),
            trains: Vec::new(),
            next_at: 600.0,
            crossings: Vec::new(),
            news: None,
            on: true,
        }
    }

    fn next(&mut self) -> f64 {
        self.rng = mix(self.rng);
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Put a thing on the road at `s`, `lat` m left of the centreline (for tests).
    pub fn place(&mut self, kind: u8, s: f64, lat: f64) {
        self.things.push(Thing {
            kind,
            s,
            lat,
            vlat: 0.0,
            pause: 0.0,
            paint: 1,
        });
    }

    /// What has just come up ahead, once ("COWS ON THE ROAD AHEAD"...).
    pub fn take_news(&mut self) -> Option<&'static str> {
        self.news.take()
    }

    /// Where traffic must stop: `(s, lat)` of anything in a lane.
    pub fn blocks(&self) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = self
            .things
            .iter()
            .filter(|t| t.lat.abs() < ROAD_WIDTH / 2.0 + 0.5)
            .map(|t| (t.s, t.lat))
            .collect();
        for t in &self.trains {
            if t.near_road(140.0) {
                out.push((t.s, LANE));
                out.push((t.s, -LANE));
            }
        }
        out
    }

    /// Set up events ahead, move them on and bump the car with anything it touches.
    pub fn step(
        &mut self,
        dt: f64,
        road: &Endless,
        player: &Vehicle,
        player_fp: Footprint,
        player_s: f64,
    ) -> Option<Kick> {
        if !self.on {
            self.things.clear();
            self.trains.clear();
            return None;
        }
        self.things
            .retain(|t| t.s > player_s - 300.0 && t.s < player_s + 1200.0);
        self.trains
            .retain(|t| (t.s - player_s).abs() < 1200.0 && t.x * t.dir < Train::length() + 200.0);
        while player_s + SET_AHEAD > self.next_at {
            let at = self.next_at;
            self.next_at += EVERY * (1.0 + self.next());
            self.try_event(road, at);
        }
        self.trains_ahead(road, player_s, player.body.vel.length());

        // Cows amble across (sometimes stopping in the road for a while); rocks stay put.
        let edge = ROAD_WIDTH / 2.0 + 3.0;
        for i in 0..self.things.len() {
            if self.things[i].kind != COW {
                continue;
            }
            let pick = self.next();
            let t = &mut self.things[i];
            if t.pause > 0.0 {
                t.pause -= dt;
                continue;
            }
            t.lat += t.vlat * dt;
            if t.lat.abs() < 1.0 && pick < 0.004 {
                t.pause = 4.0 + 6.0 * pick / 0.004;
            }
            if t.lat.abs() > edge && t.lat * t.vlat > 0.0 {
                t.vlat = 0.0;
            }
        }
        for t in &mut self.trains {
            t.x += t.dir * TRAIN_SPEED * dt;
        }

        // Contact with the player's car.
        let pp = player.body.pos;
        let mut kick: Option<Kick> = None;
        let mut add = |k: Kick| {
            let sum = kick.unwrap_or_default();
            kick = Some(Kick {
                dpos: sum.dpos + k.dpos,
                dvel: sum.dvel + k.dvel,
                dang: sum.dang + k.dang,
            });
        };
        for t in &mut self.things {
            if (t.s - player_s).abs() > 15.0 {
                continue;
            }
            let Some((pos, heading)) = thing_pose(road, t) else {
                continue;
            };
            let (fp, mass) = size(t.kind, t.paint);
            let centre = DVec3::new(pos.x, pos.y, pp.z.clamp(pos.z - 0.5, pos.z + 1.5));
            let vel = road_left(road, t.s) * t.vlat;
            if let Some((k, _)) = obstacle(player, player_fp, centre, heading, vel, fp, mass) {
                add(k);
                if t.kind == COW {
                    // A startled cow trots off the way it was going, or away from the car.
                    let away = if t.vlat != 0.0 {
                        t.vlat.signum()
                    } else {
                        t.lat.signum().max(0.0) * 2.0 - 1.0
                    };
                    t.vlat = away * COW_PACE * 3.0;
                    t.pause = 0.0;
                }
            }
        }
        for t in &self.trains {
            if (t.s - player_s).abs() > 25.0 || !t.near_road(40.0) {
                continue;
            }
            for (i, x) in t.cars() {
                let Some((pos, heading)) = train_pose(road, t.s, x, t.dir) else {
                    continue;
                };
                let (fp, mass) = size(if i == 0 { LOCO } else { WAGON }, 0);
                let centre = DVec3::new(pos.x, pos.y, pp.z.clamp(pos.z - 0.5, pos.z + 1.5));
                let vel = DVec3::new(heading.cos(), heading.sin(), 0.0) * TRAIN_SPEED;
                if let Some((k, _)) = obstacle(player, player_fp, centre, heading, vel, fp, mass) {
                    add(k);
                }
            }
        }
        kick
    }

    /// Maybe set something up at `at` along the road, depending on the land there.
    fn try_event(&mut self, road: &Endless, at: f64) {
        let Some(p) = road.at(at) else {
            return;
        };
        if p.hairpin || p.curvature.abs() > 1.0 / 90.0 {
            return;
        }
        let biome = road.biome(p.pos[0], p.pos[1]);
        let r = self.next();
        let cows = matches!(
            biome,
            Biome::Meadow | Biome::Forest | Biome::Ghat | Biome::Desert
        );
        let rocks = matches!(
            biome,
            Biome::Ghat | Biome::Pass | Biome::Canyon | Biome::Alpine
        );
        let village = road
            .places(at - 300.0, at + 300.0)
            .iter()
            .any(|q| q.kind == Feature::Village);
        if cows && r < if village { 0.6 } else { 0.3 } {
            let n = 1 + (self.next() * 3.0) as usize;
            let from = if self.next() < 0.5 { 1.0 } else { -1.0 };
            for i in 0..n {
                let paint = (self.next() * 2.0) as u8;
                let stagger = self.next();
                self.things.push(Thing {
                    kind: COW,
                    s: at + i as f64 * 4.5 + stagger * 2.0,
                    lat: from * (ROAD_WIDTH / 2.0 + 1.0 + 2.5 * stagger + i as f64 * 1.5),
                    vlat: -from * COW_PACE * (0.8 + 0.4 * stagger),
                    pause: 0.0,
                    paint,
                });
            }
            self.news = Some("COWS ON THE ROAD AHEAD · EASY");
        } else if rocks && r > 0.72 {
            // Rocks come down from the uphill side into the near lane.
            let n = 2 + (self.next() * 3.0) as usize;
            let side = if self.next() < 0.5 { 1.0 } else { -1.0 };
            for i in 0..n {
                let paint = (self.next() * 3.0) as u8;
                let spread = self.next();
                self.things.push(Thing {
                    kind: ROCK,
                    s: at + i as f64 * 3.0 + spread * 3.0,
                    lat: side * (0.8 + 2.8 * spread),
                    vlat: 0.0,
                    pause: 0.0,
                    paint,
                });
            }
            self.news = Some("ROCKFALL AHEAD · SLOW DOWN");
        }
    }

    /// Send a train through the next level crossing about when the car gets there (most of the time).
    fn trains_ahead(&mut self, road: &Endless, player_s: f64, speed: f64) {
        for q in road.places(player_s + 250.0, player_s + 700.0) {
            if q.kind != Feature::Crossing || self.crossings.contains(&q.s) {
                continue;
            }
            self.crossings.push(q.s);
            if self.next() > 0.65 {
                continue;
            }
            // The locomotive reaches the road a few seconds before the car would.
            let eta = (q.s - player_s) / speed.max(12.0);
            let lead = (eta - 3.0).max(4.0) * TRAIN_SPEED;
            let dir = if self.next() < 0.5 { 1.0 } else { -1.0 };
            self.trains.push(Train {
                s: q.s,
                x: -dir * lead,
                dir,
            });
            self.news = Some("TRAIN COMING · LEVEL CROSSING AHEAD");
        }
    }

    /// Everything for the renderer, [`crate::traffic::STRIDE`] numbers each, as the traffic sends them:
    /// `[x, y, z, heading, kind, paint, 0, 0]`.
    pub fn state(&self, road: &Endless) -> Vec<f32> {
        let mut out = Vec::new();
        let mut push = |pos: DVec3, heading: f64, kind: u8, paint: u8| {
            out.extend_from_slice(&[
                pos.x as f32,
                pos.y as f32,
                pos.z as f32,
                heading as f32,
                kind as f32,
                paint as f32,
                0.0,
                0.0,
            ]);
        };
        for t in &self.things {
            if let Some((pos, heading)) = thing_pose(road, t) {
                push(pos, heading, t.kind, t.paint);
            }
        }
        for t in &self.trains {
            for (i, x) in t.cars() {
                if x.abs() > 400.0 {
                    continue;
                }
                if let Some((pos, heading)) = train_pose(road, t.s, x, t.dir) {
                    push(pos, heading, if i == 0 { LOCO } else { WAGON }, 0);
                }
            }
        }
        out
    }
}

/// The road's left at `s` (unit, flat).
fn road_left(road: &Endless, s: f64) -> DVec3 {
    road_at(road, s).map_or(DVec3::Y, |(_, d)| DVec3::new(-d.y, d.x, 0.0))
}

/// Where a thing stands and which way it faces: cows face the way they walk (across), rocks lie any way.
fn thing_pose(road: &Endless, t: &Thing) -> Option<(DVec3, f64)> {
    let (p, d) = road_at(road, t.s)?;
    let left = DVec3::new(-d.y, d.x, 0.0);
    let pos = p + left * t.lat;
    let ground = if t.lat.abs() < ROAD_WIDTH / 2.0 {
        p.z
    } else {
        road.height(pos.x, pos.y)
    };
    let facing = if t.kind == COW {
        let w = if t.vlat == 0.0 { 1.0 } else { t.vlat.signum() };
        (left * w).y.atan2((left * w).x) + 0.25 * (t.s * 7.0).sin()
    } else {
        t.s * 3.7
    };
    Some((DVec3::new(pos.x, pos.y, ground), facing))
}

/// A train car `x` m along the rails at the crossing at `s`, heading the way the train goes.
fn train_pose(road: &Endless, s: f64, x: f64, dir: f64) -> Option<(DVec3, f64)> {
    let (p, d) = road_at(road, s)?;
    let left = DVec3::new(-d.y, d.x, 0.0);
    let pos = p + left * x;
    let travel = left * dir;
    Some((DVec3::new(pos.x, pos.y, p.z), travel.y.atan2(travel.x)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cows_rocks_and_trains_turn_up_along_the_road() {
        let mut road = Endless::new(2024);
        road.ensure(42_000.0);
        let mut e = Events::new(2024);
        let (mut cows, mut rocks, mut trains) = (0, 0, 0);
        let mut s = 0.0;
        while s < 40_000.0 {
            while s + SET_AHEAD > e.next_at {
                let at = e.next_at;
                e.next_at += EVERY * (1.0 + e.next());
                e.try_event(&road, at);
            }
            e.trains_ahead(&road, s, 20.0);
            s += 50.0;
        }
        for t in &e.things {
            match t.kind {
                COW => cows += 1,
                ROCK => rocks += 1,
                _ => {}
            }
            assert!(!road.at(t.s).unwrap().hairpin);
        }
        trains += e.trains.len();
        eprintln!("cows {cows} rocks {rocks} trains {trains}");
        // Seed 2024's road now runs mostly through mountains, so herds are rarer than rocks here.
        assert!(cows >= 3 && rocks >= 4 && trains >= 1);
        // Rocks lie in a lane; cows start off the road and walk across it.
        assert!(e
            .things
            .iter()
            .filter(|t| t.kind == ROCK)
            .all(|t| t.lat.abs() < ROAD_WIDTH / 2.0));
        assert!(e
            .things
            .iter()
            .filter(|t| t.kind == COW)
            .all(|t| t.lat.abs() > ROAD_WIDTH / 2.0 && t.lat * t.vlat < 0.0));
        // Everything renders.
        assert_eq!(e.state(&road).len() % crate::traffic::STRIDE, 0);
    }

    #[test]
    fn a_train_crosses_the_road_and_blocks_it_while_it_does() {
        let mut t = Train {
            s: 100.0,
            x: -200.0,
            dir: 1.0,
        };
        let mut blocked = 0;
        let mut steps = 0;
        while t.x < Train::length() + 200.0 {
            t.x += TRAIN_SPEED * 0.1;
            steps += 1;
            if t.near_road(20.0) {
                blocked += 1;
            }
        }
        // The whole train passes the road: about its length plus 40 m at 18 m/s.
        let secs = blocked as f64 * 0.1;
        let want = (Train::length() + 40.0) / TRAIN_SPEED;
        assert!((secs - want).abs() < 0.3, "{secs} s vs {want} s");
        assert!(steps > blocked);
    }
}
