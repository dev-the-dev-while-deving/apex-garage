//! The designed island: one hand-planned world, the same for everyone, about 220 x 160 km, drawn on the continent
//! grid so the rest of the world (rivers, towns, lanes, roads, the sea) is built from it as from any continent.
//!
//! The plan is in design kilometres, x east from the island's west edge and y south from its north edge (as on the
//! map drawn for it); [`Continent::island`] lays it in the middle of the continent's 1000 km square, north up.

use crate::continent::{fbm, City, Continent, Design, Genome, CELL, N};
use crate::endless::Biome;

/// The plan's corner (west, north) on the continent, in km from the continent's corner.
const OX: f64 = 390.0;
const OY_NORTH: f64 = 580.0;

/// What a land of the plan is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    City,
    OldTown,
    Vines,
    Farms,
    Wheat,
    Forest,
    Alpine,
    Tundra,
    Canyon,
    Salt,
    Dunes,
    Marsh,
    Coast,
    Jungle,
    Volcano,
    Hills,
    Beach,
    Birch,
    Terraces,
}

impl Kind {
    /// The game's land for this kind of plan land, `h` metres up.
    fn biome(self, h: f64) -> Biome {
        use Kind::*;
        match self {
            Alpine if h > 1700.0 => Biome::Pass,
            Alpine => Biome::Alpine,
            Tundra => Biome::Tundra,
            Canyon => Biome::Canyon,
            Salt => Biome::SaltFlat,
            Dunes => Biome::Dunes,
            Marsh => Biome::Marsh,
            Jungle | Terraces => Biome::Ghat,
            Volcano => Biome::Volcanic,
            Vines => Biome::Vineyard,
            Forest | Birch => Biome::Forest,
            City | OldTown | Farms | Wheat | Coast | Hills | Beach => Biome::Meadow,
        }
    }
}

/// The island's lands: name, middle (design km), kind. The first two are its cities, the third its old town.
pub const LANDS: [(&str, f64, f64, Kind); 22] = [
    ("Lumen Bay", 36.0, 96.0, Kind::City),
    ("Ironhaven", 176.0, 46.0, Kind::City),
    ("Castelmoor", 66.0, 70.0, Kind::OldTown),
    ("Sunvale", 82.0, 104.0, Kind::Vines),
    ("Greenmarch", 56.0, 128.0, Kind::Farms),
    ("Goldfield", 100.0, 128.0, Kind::Wheat),
    ("Northwood", 40.0, 52.0, Kind::Forest),
    ("Pinewater", 104.0, 52.0, Kind::Forest),
    ("Highspire", 132.0, 36.0, Kind::Alpine),
    ("Frostmark", 98.0, 18.0, Kind::Tundra),
    ("Redmesa", 146.0, 92.0, Kind::Canyon),
    ("Glass Flats", 168.0, 108.0, Kind::Salt),
    ("Duneholm", 136.0, 128.0, Kind::Dunes),
    ("Reedmouth", 116.0, 140.0, Kind::Marsh),
    ("Gull Cliffs", 56.0, 28.0, Kind::Coast),
    ("Verdance", 196.0, 84.0, Kind::Jungle),
    ("Ember Isle", 205.0, 128.0, Kind::Volcano),
    ("Stoneback", 114.0, 80.0, Kind::Hills),
    ("Saltwind Coast", 26.0, 128.0, Kind::Beach),
    ("Ashgrove", 170.0, 18.0, Kind::Birch),
    ("Terrace Hills", 190.0, 62.0, Kind::Terraces),
    ("Lantern Keys", 38.0, 152.0, Kind::Beach),
];

const SEED: u64 = 0x15_1A4D;

/// The drawn map (tools/island), 1 km a cell: width, height (u16), then a land code per cell (the land's index in
/// [`LANDS`], 254 lake, 255 sea), heights in metres (u16), then the towns (count u16; x, y in 10 m units u16; land u8).
static MAP: &[u8] = include_bytes!("../assets/island.bin");

struct Plan {
    w: usize,
    h: usize,
    code: &'static [u8],
    elev: Vec<f32>,
    towns: Vec<(f64, f64, usize)>,
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn plan() -> Plan {
    let (w, h) = (u16_at(MAP, 0) as usize, u16_at(MAP, 2) as usize);
    let code = &MAP[4..4 + w * h];
    let e0 = 4 + w * h;
    let elev = (0..w * h).map(|i| u16_at(MAP, e0 + 2 * i) as f32).collect();
    let t0 = e0 + 2 * w * h;
    let towns = (0..u16_at(MAP, t0) as usize)
        .map(|k| {
            let o = t0 + 2 + 5 * k;
            (
                u16_at(MAP, o) as f64 / 100.0,
                u16_at(MAP, o + 2) as f64 / 100.0,
                MAP[o + 4] as usize,
            )
        })
        .collect();
    Plan {
        w,
        h,
        code,
        elev,
        towns,
    }
}

impl Plan {
    /// The code of the 1 km cell under the design point (sea outside the plan).
    fn code(&self, x: f64, y: f64) -> u8 {
        if x < 0.0 || y < 0.0 || x >= self.w as f64 || y >= self.h as f64 {
            return 255;
        }
        self.code[y as usize * self.w + x as usize]
    }

    /// Height (m) at the design point, between cell middles.
    fn elev(&self, x: f64, y: f64) -> f64 {
        let (fx, fy) = (
            (x - 0.5).clamp(0.0, self.w as f64 - 1.001),
            (y - 0.5).clamp(0.0, self.h as f64 - 1.001),
        );
        let (ix, iy) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - ix as f64, fy - iy as f64);
        let e = |i: usize, j: usize| self.elev[j * self.w + i] as f64;
        let a = e(ix, iy) * (1.0 - tx) + e(ix + 1, iy) * tx;
        let b = e(ix, iy + 1) * (1.0 - tx) + e(ix + 1, iy + 1) * tx;
        a * (1.0 - ty) + b * ty
    }
}

/// A continent cell's middle in design km.
fn design_of(cx: usize, cy: usize) -> (f64, f64) {
    let km = CELL / 1000.0;
    (
        (cx as f64 + 0.5) * km - OX,
        OY_NORTH - (cy as f64 + 0.5) * km,
    )
}

/// A design point (km) on the continent (m).
pub fn to_continent(x: f64, y: f64) -> [f64; 2] {
    [(OX + x) * 1000.0, (OY_NORTH - y) * 1000.0]
}

/// Town names, handed out in the order the map placed its towns.
const TOWNS: [&str; 52] = [
    "Harrowgate",
    "Brightwater",
    "Fenwick",
    "Oakhollow",
    "Marlow",
    "Kestrel",
    "Ravensford",
    "Thornbury",
    "Elmstead",
    "Copperhill",
    "Wrenfield",
    "Dunmore",
    "Ashcombe",
    "Halden",
    "Larkspur",
    "Millbrook",
    "Redcliff",
    "Saltmere",
    "Westerly",
    "Bramblewood",
    "Stillwater",
    "Hollin",
    "Corrin",
    "Pebbleford",
    "Galloway",
    "Sorrel",
    "Tidewell",
    "Embermoor",
    "Quarry End",
    "Bellhaven",
    "Fallow",
    "Juniper",
    "Kingsmead",
    "Lowmarsh",
    "Mossgrove",
    "Northgate",
    "Orchard",
    "Pinecrest",
    "Rookwood",
    "Sandmere",
    "Tamsin",
    "Upwold",
    "Vale End",
    "Windle",
    "Yarrow",
    "Alder Bay",
    "Birchley",
    "Cinder Rock",
    "Driftwood",
    "Easton",
    "Foxley",
    "Greystone",
];

impl Continent {
    /// The designed island (see the module docs).
    pub fn island() -> Self {
        let p = plan();
        let mut g = Genome::of(SEED);
        g.peak_m = 3800.0;
        g.cities = 60;
        let cells = N * N;
        let at = |i: usize| design_of(i % N, i / N);
        let code: Vec<u8> = (0..cells)
            .map(|i| {
                let (x, y) = at(i);
                p.code(x, y)
            })
            .collect();
        let land: Vec<bool> = code.iter().map(|&c| c != 255).collect();
        // Distance out to sea, in cells, so the sea floor falls away from the coast.
        let mut off = vec![u16::MAX; cells];
        let mut q = std::collections::VecDeque::new();
        for i in 0..cells {
            if land[i] {
                off[i] = 0;
                q.push_back(i);
            }
        }
        while let Some(i) = q.pop_front() {
            let (x, y) = (i % N, i / N);
            for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= N as i32 || ny >= N as i32 {
                    continue;
                }
                let j = ny as usize * N + nx as usize;
                if off[j] == u16::MAX {
                    off[j] = off[i] + 1;
                    q.push_back(j);
                }
            }
        }
        let height: Vec<f32> = (0..cells)
            .map(|i| {
                if !land[i] {
                    return (-30.0 - 18.0 * off[i] as f64).max(-900.0) as f32;
                }
                let (x, y) = at(i);
                // Small rolls so water finds winding ways down the plan's smooth slopes.
                let e = p.elev(x, y);
                let roll = fbm(SEED ^ 0x51, x / 7.0, y / 7.0, 3) * 40.0 * (e / 150.0).min(1.0);
                (e + roll).max(2.0) as f32
            })
            .collect();
        // A land cell takes the plan's land; a lake cell the land around it, so its shore is right.
        let region: Vec<usize> = (0..cells)
            .map(|i| match code[i] {
                c if (c as usize) < LANDS.len() => c as usize,
                _ => {
                    let (x, y) = at(i);
                    land_at(&p, x, y)
                }
            })
            .collect();
        let lands: Vec<Biome> = (0..cells)
            .map(|i| LANDS[region[i]].3.biome(height[i] as f64))
            .collect();
        let lakes: Vec<bool> = code.iter().map(|&c| c == 254).collect();
        let place = |name: String, x: f64, y: f64, size: u8| {
            let pos = to_continent(x, y);
            let cell = ((pos[0] / CELL) as usize, (pos[1] / CELL) as usize);
            let i = cell.1 * N + cell.0;
            (land[i] && !lakes[i]).then_some(City {
                cell,
                pos,
                name,
                size,
            })
        };
        let mut cities: Vec<City> = LANDS[..3]
            .iter()
            .enumerate()
            .filter_map(|(k, l)| place(l.0.to_string(), l.1, l.2, if k < 2 { 3 } else { 2 }))
            .collect();
        for (k, &(x, y, _)) in p.towns.iter().enumerate() {
            if let Some(c) = place(TOWNS[k % TOWNS.len()].to_string(), x, y, 1) {
                cities.push(c);
            }
        }
        // Every land gets a place of its own, so a road reaches it (out on an island too): on its driest, flattest
        // ground near its middle, where the plan put no town.
        for (name, lx, ly, _) in &LANDS[3..] {
            let near = |c: &City| {
                let p = to_continent(*lx, *ly);
                (c.pos[0] - p[0]).hypot(c.pos[1] - p[1]) < 12_000.0
            };
            if cities.iter().any(near) {
                continue;
            }
            let mut best: Option<(f64, City)> = None;
            for dy in -6..=6 {
                for dx in -6..=6 {
                    let (x, y) = (lx + 2.0 * dx as f64, ly + 2.0 * dy as f64);
                    let Some(c) = place(name.to_string(), x, y, 1) else {
                        continue;
                    };
                    let i = c.cell.1 * N + c.cell.0;
                    if code[i] as usize >= LANDS.len() || LANDS[code[i] as usize].0 != *name {
                        continue;
                    }
                    let cost = (dx * dx + dy * dy) as f64 + height[i] as f64 / 150.0;
                    if best.as_ref().is_none_or(|b| cost < b.0) {
                        best = Some((cost, c));
                    }
                }
            }
            if let Some((_, c)) = best {
                cities.push(c);
            }
        }
        Continent::finish(
            g,
            height,
            Some(Design {
                lands,
                lakes,
                cities,
            }),
        )
    }
}

/// The nearest land of the plan to a design point (used under lakes).
fn land_at(p: &Plan, x: f64, y: f64) -> usize {
    for r in 1..12 {
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
        ] {
            let c = p.code(x + (dx * r) as f64, y + (dy * r) as f64);
            if (c as usize) < LANDS.len() {
                return c as usize;
            }
        }
    }
    let mut best = (f64::MAX, 0);
    for (k, l) in LANDS.iter().enumerate() {
        let d = (x - l.1).hypot(y - l.2);
        if d < best.0 {
            best = (d, k);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continent::Ground;

    #[test]
    fn the_island_has_its_lands_cities_and_highways() {
        let c = Continent::island();
        let land = c
            .ground
            .iter()
            .filter(|g| matches!(g, Ground::Land(_)))
            .count();
        let km2 = land as f64 * (CELL / 1000.0).powi(2);
        assert!((14_000.0..32_000.0).contains(&km2), "{km2} km2 of land");
        assert_eq!(c.cities[0].name, "Lumen Bay");
        assert!(c.cities.len() >= 18, "{} places", c.cities.len());
        assert!(
            c.highways.len() >= c.cities.len() - 2,
            "{} highways",
            c.highways.len()
        );
        let roads: Vec<_> = (0..c.highways.len())
            .map(|k| crate::network::highway(&c, k))
            .collect();
        assert_eq!(
            crate::network::rule_breaks(&c, &roads),
            Vec::<String>::new()
        );
        for (name, x, y, kind) in LANDS {
            let p = to_continent(x, y);
            // Every land, islands too, has a place within reach, and a highway to that place.
            let place = c
                .cities
                .iter()
                .position(|k| (k.pos[0] - p[0]).hypot(k.pos[1] - p[1]) < 16_000.0);
            let place = place.unwrap_or_else(|| panic!("no place in {name}"));
            assert!(
                c.highways.iter().any(|h| h.a == place || h.b == place),
                "{name}: no highway to {}",
                c.cities[place].name
            );
            if let Ground::Land(b) = c.ground_at(p[0], p[1]) {
                if kind == Kind::Canyon {
                    assert_eq!(b, Biome::Canyon, "{name}");
                }
            }
        }
    }
}
