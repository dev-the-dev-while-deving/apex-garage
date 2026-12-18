//! Great roads: the best stretches of the island's roads, named, with a start and a finish, so a drive has
//! something to chase. A stretch is great when it keeps turning and climbing for its whole length (and is not
//! city streets). The game times each run along one and scores how well the car flowed.
//!
//! Found from the road alone (its id and distance along it), so the same road always has the same great roads
//! with the same names, whichever roads happen to be loaded. A stretch is only judged once all of it is loaded.

use super::{hash, Biome, Endless, Line, RoadPoint};

/// Each road is split into windows this long; a window holds at most one great road.
pub const WINDOW: f64 = 2500.0;
/// How long a great road is, m.
pub const LENGTH: f64 = 2000.0;
/// How often a window is even considered, percent.
const CHANCE: u64 = 70;
/// How good a stretch must be to count: its turning (radians of heading change, all turns added up) plus its
/// climbing and falling (m) over [`CLIMB`]. Tuned to the island, whose roads mostly sweep gently: this keeps
/// the twistiest and hilliest fifth or so.
const SCORE: f64 = 2.4;
const CLIMB: f64 = 30.0;
const STEP: f64 = 20.0;

const ADJ: [&str; 16] = [
    "Black", "Silver", "Copper", "Old", "Widow's", "Lantern", "Cinder", "Midnight", "Hollow",
    "Saint's", "Raven", "Glass", "Iron", "Velvet", "Thunder", "Moon",
];
const TWISTY: [&str; 4] = ["Serpent", "Ribbon", "Coil", "Snake"];
const CLIMBY: [&str; 4] = ["Stair", "Climb", "Ladder", "Ascent"];
const FAST: [&str; 4] = ["Run", "Mile", "Sweep", "Line"];

/// One great road.
#[derive(Clone, Debug, PartialEq)]
pub struct GreatRoad {
    /// The road's street number and the window along it: the same stretch always has the same key.
    pub key: (i64, i64),
    pub name: String,
    /// Where it starts and ends, distances along its road, m.
    pub s0: f64,
    pub s1: f64,
    pub start: RoadPoint,
    pub end: RoadPoint,
    /// Total turning, radians, and total climb and fall, m.
    pub turning: f64,
    pub climb: f64,
}

impl Endless {
    /// The great road on the current road (the one the car drives) that `s` falls in, or the next one starting
    /// within `ahead` m. Only in the open world.
    pub fn great_road_at(&self, s: f64, ahead: f64) -> Option<GreatRoad> {
        let id = self.main_id()?;
        let line = &self.main.line;
        let n0 = (s / WINDOW).floor() as i64;
        (n0..=((s + ahead) / WINDOW).floor() as i64)
            .filter_map(|n| self.great_window(id, line, n, None))
            .find(|g| s <= g.s1 && g.s0 <= s + ahead)
    }

    /// The great roads with a start or finish within `r` m of `(x, y)`. Only in the open world.
    pub fn great_roads_near(&self, x: f64, y: f64, r: f64) -> Vec<GreatRoad> {
        if !self.is_world() {
            return Vec::new();
        }
        let mut lines: Vec<(i64, &Line)> = Vec::new();
        if let Some(id) = self.main_id() {
            lines.push((id, &self.main.line));
        }
        for st in &self.streets {
            lines.push((st.id, &st.line));
        }
        let mut found = Vec::new();
        for (id, line) in lines {
            let pts = line.points();
            let (Some(a), Some(b)) = (pts.front(), pts.back()) else {
                continue;
            };
            for n in (a.s / WINDOW).floor() as i64..=(b.s / WINDOW).floor() as i64 {
                let Some(g) = self.great_window(id, line, n, Some([x, y, r])) else {
                    continue;
                };
                if !found.iter().any(|f: &GreatRoad| f.key == g.key) {
                    found.push(g);
                }
            }
        }
        found
    }

    /// Window `n` of street `id`'s line, if it holds a great road (and, given `near` as `[x, y, r]`, if that
    /// road starts or ends within `r` m of `(x, y)`).
    fn great_window(
        &self,
        id: i64,
        line: &Line,
        n: i64,
        near: Option<[f64; 3]>,
    ) -> Option<GreatRoad> {
        if !self.is_world() {
            return None;
        }
        let h = hash(self.seed() ^ 0x6EA7_120D, id, n);
        if h % 100 >= CHANCE {
            return None;
        }
        let s0 = n as f64 * WINDOW + ((h >> 8) % 1000) as f64 / 1000.0 * (WINDOW - LENGTH);
        let s1 = s0 + LENGTH;
        let start = line.at(s0)?;
        let end = line.at(s1)?;
        if let Some([x, y, r]) = near {
            let close = |p: &RoadPoint| (p.pos[0] - x).hypot(p.pos[1] - y) <= r;
            if !close(&start) && !close(&end) {
                return None;
            }
        }
        let (mut turning, mut climb, mut city) = (0.0, 0.0, 0);
        let mut z = start.z;
        let mut dir = start.dir;
        let mut s = s0;
        while s < s1 {
            s += STEP;
            let p = line.at(s.min(s1))?;
            // Heading change straight from the direction, so it counts however the road's bends were drawn.
            turning += (dir[0] * p.dir[1] - dir[1] * p.dir[0])
                .atan2(dir[0] * p.dir[0] + dir[1] * p.dir[1])
                .abs();
            dir = p.dir;
            climb += (p.z - z).abs();
            z = p.z;
            if (s as i64 / 500) != ((s - STEP) as i64 / 500)
                && self.biome(p.pos[0], p.pos[1]) == Biome::City
            {
                city += 1;
            }
        }
        if city > 1 {
            return None;
        }
        if turning + climb / CLIMB < SCORE {
            return None;
        }
        let nouns = if climb >= CLIMB * 1.5 {
            &CLIMBY
        } else if turning >= 2.3 {
            &TWISTY
        } else {
            &FAST
        };
        let name = format!(
            "{} {}",
            ADJ[((h >> 20) % ADJ.len() as u64) as usize],
            nouns[((h >> 28) % nouns.len() as u64) as usize]
        );
        Some(GreatRoad {
            key: (id, n),
            name,
            s0,
            s1,
            start,
            end,
            turning,
            climb,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_island_has_named_great_roads() {
        let mut e = Endless::world(7);
        let (start, _) = e.start().expect("a start");
        let mut probes = vec![start.pos];
        for k in 0..8 {
            let t = k as f64 * 0.8;
            probes.push([
                start.pos[0] + 20_000.0 * t.cos() * (1.0 + k as f64 * 0.5),
                start.pos[1] + 15_000.0 * t.sin(),
            ]);
        }
        let mut all: Vec<GreatRoad> = Vec::new();
        for q in probes {
            e.aim(q[0], q[1]);
            for g in e.great_roads_near(q[0], q[1], 8000.0) {
                // Same road, same stretch, same name.
                let again = e.great_roads_near(g.start.pos[0], g.start.pos[1], 30.0);
                assert!(again.iter().any(|a| a.key == g.key && a.name == g.name));
                assert!((g.s1 - g.s0 - LENGTH).abs() < 1e-6);
                if !all.iter().any(|a| a.key == g.key) {
                    all.push(g);
                }
            }
        }
        for g in &all {
            eprintln!(
                "{:?} {} turn {:.1} rad climb {:.0} m",
                g.key, g.name, g.turning, g.climb
            );
        }
        assert!(
            all.len() >= 4,
            "only {} great roads round 9 probes",
            all.len()
        );
    }
}
