//! Postcard places: one-of-a-kind set pieces you drive through, about one every two minutes of road, so a drive
//! across the island keeps showing you something new. Each stands on (or over) a road of the open world and
//! follows the land it is in: a lighthouse where the road runs by the sea, a rock arch over a canyon road, a lantern
//! festival with a big wheel in the vineyards, a bridge over a lava river under the volcano, and more.
//!
//! Placed from the road alone (its id and distance along it), so the same road always has the same postcards in
//! the same places, whichever roads happen to be loaded. Scenery only: the physics does not know about them, so
//! anything over the road clears it by 6 m and stands its legs beyond the verges.

use super::{hash, Biome, Endless, RoadPoint, EDGE};

/// One postcard place every this many metres of each road (some windows stay empty).
pub const SPACING: f64 = 2200.0;
/// How many windows in a hundred hold one.
const CHANCE: u64 = 80;
/// Two postcards stand at least this far apart, m (where roads meet or run side by side).
const APART: f64 = 500.0;

/// What a postcard place is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Postcard {
    /// A striped lighthouse on the shore beside the road, its beam sweeping out to sea.
    Lighthouse,
    /// A natural arch of banded red rock over the road.
    RockArch,
    /// A village festival: strings of coloured bulbs over the road, market stalls, a lit big wheel in the field.
    Lanterns,
    /// The road crosses a glowing lava river on a stone bridge.
    LavaBridge,
    /// A long row of vermilion gates over the road, each with a lamp.
    Gates,
    /// An avenue of giant trees that meet over the road.
    Canopy,
    /// An avalanche gallery: a concrete roof over the road on columns, lamps inside, snow on top.
    SnowShed,
    /// A lone roadside diner with a tall neon sign and cars parked out front.
    Diner,
    /// A row of tall wind turbines along a ridge, red lights blinking on their tops.
    Turbines,
    /// An old stone aqueduct striding across the road on arches.
    Aqueduct,
    /// A neon gateway over a city's road: a lit frame and a sign.
    NeonGate,
}

impl Postcard {
    pub const ALL: [Postcard; 11] = [
        Postcard::Lighthouse,
        Postcard::RockArch,
        Postcard::Lanterns,
        Postcard::LavaBridge,
        Postcard::Gates,
        Postcard::Canopy,
        Postcard::SnowShed,
        Postcard::Diner,
        Postcard::Turbines,
        Postcard::Aqueduct,
        Postcard::NeonGate,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Postcard::Lighthouse => "Lighthouse",
            Postcard::RockArch => "Rock arch",
            Postcard::Lanterns => "Lantern festival",
            Postcard::LavaBridge => "Lava bridge",
            Postcard::Gates => "Hundred gates",
            Postcard::Canopy => "Giants' avenue",
            Postcard::SnowShed => "Avalanche gallery",
            Postcard::Diner => "Roadside diner",
            Postcard::Turbines => "Wind ridge",
            Postcard::Aqueduct => "Old aqueduct",
            Postcard::NeonGate => "Neon gate",
        }
    }

    /// Whether it stands over the road (and so wants a gentle, straight-ish stretch).
    pub fn spans_road(self) -> bool {
        matches!(
            self,
            Postcard::RockArch
                | Postcard::Lanterns
                | Postcard::Gates
                | Postcard::Canopy
                | Postcard::SnowShed
                | Postcard::Aqueduct
                | Postcard::NeonGate
        )
    }

    /// The postcards a kind of land can hold, picked between by the window's hash.
    fn of(b: Biome) -> &'static [Postcard] {
        use Postcard::*;
        match b {
            Biome::Canyon | Biome::Desert => &[RockArch, Diner, Turbines],
            Biome::Dunes | Biome::SaltFlat => &[Diner, Turbines, RockArch],
            Biome::Volcanic => &[LavaBridge, Diner, LavaBridge],
            Biome::Vineyard => &[Lanterns, Aqueduct, Turbines, Gates],
            Biome::Meadow => &[Lanterns, Turbines, Aqueduct, Canopy],
            Biome::Marsh => &[Turbines, Lanterns, Aqueduct],
            Biome::Forest => &[Canopy, Gates, Lanterns, Turbines],
            Biome::Ghat => &[Gates, Canopy, Lanterns],
            Biome::Pass | Biome::Alpine | Biome::Tundra => &[SnowShed, Turbines, Gates],
            Biome::City => &[NeonGate],
        }
    }
}

/// One postcard place: where on which road, and what.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// The road's street number and the window along it: the same place always has the same key.
    pub key: (i64, i64),
    pub kind: Postcard,
    /// The road point it stands at (position, direction, height).
    pub at: RoadPoint,
    /// Which side of the road its main part stands (1 left, -1 right), and how far out, m.
    pub side: f64,
    pub out: f64,
}

impl Endless {
    /// The postcard places within `r` m of `(x, y)`, nearest first. Only in the open world.
    pub fn postcards_near(&self, x: f64, y: f64, r: f64) -> Vec<Spot> {
        if !self.is_world() {
            return Vec::new();
        }
        let mut lines: Vec<(i64, usize, &super::Line)> = Vec::new();
        if let Some(id) = self.main_id() {
            lines.push((id, 0, &self.main.line));
        }
        let first = 1 + self.spurs.len();
        for (i, st) in self.streets.iter().enumerate() {
            lines.push((st.id, first + i, &st.line));
        }
        let mut found: Vec<Spot> = Vec::new();
        for (id, own, line) in lines {
            let pts = line.points();
            let (Some(a), Some(b)) = (pts.front(), pts.back()) else {
                continue;
            };
            for n in (a.s / SPACING).floor() as i64..=(b.s / SPACING).ceil() as i64 {
                let h = hash(self.seed() ^ 0x9057_CA4D, id, n);
                if h % 100 >= CHANCE {
                    continue;
                }
                let s = n as f64 * SPACING
                    + 300.0
                    + ((h >> 8) % 1000) as f64 / 1000.0 * (SPACING - 600.0);
                if s < a.s + 150.0 || s > b.s - 150.0 {
                    continue;
                }
                let Some(p) = line.at(s) else { continue };
                if (p.pos[0] - x).hypot(p.pos[1] - y) > r {
                    continue;
                }
                if let Some(spot) = self.judge(id, n, own, h, p) {
                    found.push(spot);
                }
            }
        }
        // Keep the lowest key where two would stand close together.
        found.sort_by_key(|s| s.key);
        let mut kept: Vec<Spot> = Vec::new();
        for s in found {
            if kept
                .iter()
                .all(|k| (k.at.pos[0] - s.at.pos[0]).hypot(k.at.pos[1] - s.at.pos[1]) > APART)
            {
                kept.push(s);
            }
        }
        kept.sort_by(|a, b| {
            let d = |s: &Spot| (s.at.pos[0] - x).hypot(s.at.pos[1] - y);
            d(a).total_cmp(&d(b))
        });
        kept
    }

    /// What, if anything, stands at road point `p` of line `own` (street `id`, window `n`).
    fn judge(&self, id: i64, n: i64, own: usize, h: u64, p: RoadPoint) -> Option<Spot> {
        let left = [-p.dir[1], p.dir[0]];
        let at = |side: f64, d: f64| [p.pos[0] + left[0] * side * d, p.pos[1] + left[1] * side * d];
        let sea = |q: [f64; 2]| self.sea(q[0], q[1]);
        // By the sea: a lighthouse on the shore, on whichever side the sea is.
        if !self.biome(p.pos[0], p.pos[1]).eq(&Biome::City) {
            for side in [1.0, -1.0] {
                if sea(at(side, 40.0)) > 0.0 {
                    continue;
                }
                if let Some(k) = (1..=20).find(|k| sea(at(side, 40.0 + *k as f64 * 20.0)) > 0.5) {
                    let out = (40.0 + k as f64 * 20.0 - 35.0).max(28.0);
                    return Some(Spot {
                        key: (id, n),
                        kind: Postcard::Lighthouse,
                        at: p,
                        side,
                        out,
                    });
                }
            }
        }
        let b = self.biome(p.pos[0], p.pos[1]);
        let pick = Postcard::of(b);
        // Turn through the land's kinds window by window, from a start set by the 3 km square, so neighbours
        // along a road differ. Cities get a gate only now and then.
        let cell = hash(
            self.seed() ^ 0xCA7D,
            (p.pos[0] / 3000.0).floor() as i64,
            (p.pos[1] / 3000.0).floor() as i64,
        );
        let kind = pick[((cell % 97) as i64 + n).rem_euclid(pick.len() as i64) as usize];
        if kind == Postcard::NeonGate && !(h >> 44).is_multiple_of(3) {
            return None;
        }
        if kind.spans_road() && (p.hairpin || p.curvature.abs() > 1.0 / 220.0 || p.bridge > 0.05) {
            return None;
        }
        if p.bridge > 0.05 && kind != Postcard::LavaBridge {
            return None;
        }
        // Clear of other roads, so nothing stands over a junction.
        if self
            .distance_to_road_except(own, p.pos[0], p.pos[1], 70.0)
            .is_some()
        {
            return None;
        }
        let side = if (h >> 20) & 1 == 0 { 1.0 } else { -1.0 };
        let out = match kind {
            Postcard::Lanterns => 40.0,
            Postcard::Diner => EDGE + 18.0,
            Postcard::Turbines => 70.0,
            _ => 0.0,
        };
        // Anything beside the road must stand on land.
        if out > 0.0 && sea(at(side, out)) > 0.0 {
            return None;
        }
        Some(Spot {
            key: (id, n),
            kind,
            at: p,
            side,
            out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postcards_line_the_island_roads() {
        let mut e = Endless::world(7);
        let (start, _) = e.start().expect("a start");
        let mut seen: std::collections::HashSet<Postcard> = std::collections::HashSet::new();
        let mut count = 0;
        // Look round the start, then a few places across the island.
        let mut probes = vec![start.pos];
        for k in 0..8 {
            let t = k as f64 * 0.8;
            probes.push([
                start.pos[0] + 20_000.0 * t.cos() * (1.0 + k as f64 * 0.5),
                start.pos[1] + 15_000.0 * t.sin(),
            ]);
        }
        for q in probes {
            e.aim(q[0], q[1]);
            let near = e.postcards_near(q[0], q[1], 6000.0);
            count += near.len();
            for s in &near {
                seen.insert(s.kind);
                // Same road, same window, same postcard.
                let again = e.postcards_near(s.at.pos[0], s.at.pos[1], 50.0);
                assert!(again.iter().any(|a| a.key == s.key && a.kind == s.kind));
            }
            for (i, a) in near.iter().enumerate() {
                for b in &near[i + 1..] {
                    assert!(
                        (a.at.pos[0] - b.at.pos[0]).hypot(a.at.pos[1] - b.at.pos[1]) > APART - 1.0
                    );
                }
            }
        }
        eprintln!("{count} postcards, kinds {seen:?}");
        assert!(count >= 10, "only {count} postcards round 9 probes");
        assert!(seen.len() >= 3, "only {seen:?}");
    }
}
