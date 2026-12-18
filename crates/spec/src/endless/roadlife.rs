//! Roadside life: small scenes every few hundred metres of the open world's country roads, so no stretch is
//! bare. A lit farmhouse with a car outside, a herd in a field, a camp with a fire, a fruit stall under a lamp, a
//! bus stop with someone waiting, a broken-down car with its hazards on, hay bales and a tractor, a car pulled over
//! at a view, a candle-lit shrine, a wind pump and trough, an ice-fishing hut.
//!
//! Placed like the postcards, from the road's id and distance along it, so the same road always shows the same
//! scenes. Scenery only, standing beyond the verges; none in cities (they are full already).

use super::{hash, Biome, Endless, RoadPoint, EDGE};

/// One scene every this many metres of each road (some windows stay empty).
pub const LIFE_SPACING: f64 = 380.0;
const CHANCE: u64 = 85;

/// What a roadside scene is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Life {
    Farm,
    Herd,
    Camp,
    FruitStall,
    BusStop,
    Breakdown,
    HayField,
    Lookout,
    Shrine,
    WindPump,
    IceHut,
}

impl Life {
    pub const ALL: [Life; 11] = [
        Life::Farm,
        Life::Herd,
        Life::Camp,
        Life::FruitStall,
        Life::BusStop,
        Life::Breakdown,
        Life::HayField,
        Life::Lookout,
        Life::Shrine,
        Life::WindPump,
        Life::IceHut,
    ];

    /// The scenes a kind of land can hold, in the order they turn through along a road.
    fn of(b: Biome) -> &'static [Life] {
        use Life::*;
        match b {
            Biome::Meadow | Biome::Vineyard => &[
                Farm, Herd, FruitStall, HayField, BusStop, Herd, Lookout, Farm, Breakdown,
            ],
            Biome::Marsh => &[Farm, Herd, Lookout, BusStop, Shrine],
            Biome::Forest => &[Camp, Farm, Shrine, Lookout, Breakdown, BusStop],
            Biome::Ghat => &[Shrine, FruitStall, BusStop, Camp, Herd, Lookout],
            Biome::Desert | Biome::Canyon | Biome::Dunes | Biome::SaltFlat => {
                &[WindPump, Camp, Lookout, Breakdown, FruitStall, Herd]
            }
            Biome::Pass | Biome::Alpine | Biome::Tundra => {
                &[IceHut, Herd, Camp, Lookout, Breakdown, Shrine]
            }
            Biome::Volcanic => &[Lookout, Camp, Breakdown],
            Biome::City => &[],
        }
    }

    /// How far beyond the road's edge it stands, m.
    fn out(self) -> f64 {
        match self {
            Life::BusStop | Life::Breakdown => 2.5,
            Life::FruitStall | Life::Shrine => 5.0,
            Life::Lookout => 6.0,
            Life::Farm => 22.0,
            Life::Herd | Life::HayField => 30.0,
            Life::Camp | Life::WindPump | Life::IceHut => 18.0,
        }
    }
}

/// One roadside scene: where, and what.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    pub key: (i64, i64),
    pub kind: Life,
    pub at: RoadPoint,
    /// Which side (1 left, -1 right), and how far from the road's centre its middle stands, m.
    pub side: f64,
    pub out: f64,
}

impl Endless {
    /// The roadside scenes within `r` m of `(x, y)`. Only in the open world.
    pub fn roadlife_near(&self, x: f64, y: f64, r: f64) -> Vec<Scene> {
        let mut found = Vec::new();
        if !self.is_world() {
            return found;
        }
        let mut lines: Vec<(i64, usize, &super::Line)> = Vec::new();
        if let Some(id) = self.main_id() {
            lines.push((id, 0, &self.main.line));
        }
        let first = 1 + self.spurs.len();
        for (i, st) in self.streets.iter().enumerate() {
            lines.push((st.id, first + i, &st.line));
        }
        for (id, own, line) in lines {
            let pts = line.points();
            let (Some(a), Some(b)) = (pts.front(), pts.back()) else {
                continue;
            };
            // Only the windows that can be within reach: the line's samples near the point.
            for n in (a.s / LIFE_SPACING).floor() as i64..=(b.s / LIFE_SPACING).ceil() as i64 {
                let h = hash(self.seed() ^ 0x11FE_5CE1, id, n);
                if h % 100 >= CHANCE {
                    continue;
                }
                let s = n as f64 * LIFE_SPACING
                    + 60.0
                    + ((h >> 8) % 1000) as f64 / 1000.0 * (LIFE_SPACING - 120.0);
                if s < a.s + 80.0 || s > b.s - 80.0 {
                    continue;
                }
                let Some(p) = line.at(s) else { continue };
                if (p.pos[0] - x).hypot(p.pos[1] - y) > r {
                    continue;
                }
                if p.bridge > 0.02 || p.hairpin {
                    continue;
                }
                let pick = Life::of(self.biome(p.pos[0], p.pos[1]));
                if pick.is_empty() {
                    continue;
                }
                let kind =
                    pick[(((h >> 32) % 7) as i64 + n).rem_euclid(pick.len() as i64) as usize];
                let side = if (h >> 20) & 1 == 0 { 1.0 } else { -1.0 };
                let out = EDGE + kind.out();
                let l = [-p.dir[1], p.dir[0]];
                let q = [p.pos[0] + l[0] * side * out, p.pos[1] + l[1] * side * out];
                if self.sea(q[0], q[1]) > 0.0
                    || self
                        .water(q[0], q[1])
                        .is_some_and(|w| w > self.height(q[0], q[1]))
                {
                    continue;
                }
                if self
                    .distance_to_road_except(own, q[0], q[1], out.max(25.0))
                    .is_some()
                {
                    continue;
                }
                found.push(Scene {
                    key: (id, n),
                    kind,
                    at: p,
                    side,
                    out,
                });
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_country_roads_are_lived_in() {
        let mut e = Endless::world(7);
        let (start, _) = e.start().expect("a start");
        let q = [start.pos[0] + 9000.0, start.pos[1] + 4000.0];
        e.aim(q[0], q[1]);
        let near = e.roadlife_near(q[0], q[1], 3000.0);
        let kinds: std::collections::HashSet<Life> = near.iter().map(|s| s.kind).collect();
        eprintln!("{} scenes, kinds {kinds:?}", near.len());
        assert!(near.len() >= 10, "only {}", near.len());
        assert!(kinds.len() >= 4);
        let again = e.roadlife_near(q[0], q[1], 3000.0);
        assert_eq!(near, again);
    }
}
