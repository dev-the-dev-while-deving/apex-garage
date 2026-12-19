//! One continent per seed: the coarse layer of the open world.
//!
//! A seed first rolls a [`Genome`] (how much sea, how mountainous, how wet, how many cities, building and road-light
//! style). The continent is then built in stages on a [`N`]×[`N`] grid of [`CELL`] m squares, each stage reading only
//! the ones before it: height (ranges along ridges, the whole land ringed by sea), climate (cold to the north and up
//! high, dry in the lee of mountains), rivers (rain run downhill over a depression-filled height map into lakes or the
//! sea), cities (sited by rules: flat, by water, not too high or cold) and highways (planned between cities over the
//! land, avoiding steep ground and never crossing water but at bridges). Everything is a pure function of the seed.
//! The finer layers (towns, villages, lanes, then today's tiles) are cut from this one.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::endless::{noise2, Biome};

/// Cells along each side of the continent's grid.
pub const N: usize = 500;
/// Side of one cell, m.
pub const CELL: f64 = 2000.0;
/// Side of the whole map, m (1,000 km).
pub const SIZE: f64 = N as f64 * CELL;
/// A cell is a river once this much rain (in cells' worth of average rain) drains through it.
pub const RIVER_FLOW: f32 = 90.0;
/// No two cities stand closer than this, cells (50 km).
pub const CITY_SPACING: f64 = 25.0;

/// A seed's dials, rolled before anything else so every world has its own character.
#[derive(Clone, Debug, PartialEq)]
pub struct Genome {
    pub seed: u64,
    /// Share of the map under sea, 0..1.
    pub sea: f64,
    /// How strongly ridges rise into ranges, 0.4..1.4.
    pub mountains: f64,
    /// Height of the highest peaks, m.
    pub peak_m: f64,
    /// How much rain falls, 0.35..1.
    pub wet: f64,
    /// Where the prevailing wind blows from, radians (0 = from the west).
    pub wind: f64,
    /// Shift of the whole climate towards cold (+) or hot (-).
    pub cold: f64,
    /// Size of climate zones: larger means broader belts of the same land.
    pub zone: f64,
    /// How many cities to aim for.
    pub cities: usize,
    pub roof: Roof,
    pub lights: Lights,
}

/// The building style of a world's towns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roof {
    Slate,
    RedTile,
    Copper,
    WhiteStone,
    Timber,
}

/// How a world's roads are lit at night.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lights {
    Sodium,
    WhiteLed,
    Unlit,
    CatsEyes,
}

/// A float in 0..1 from a seed and a salt.
pub(crate) fn roll(seed: u64, salt: u64) -> f64 {
    let mut h = seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^= h >> 33;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

impl Genome {
    pub fn of(seed: u64) -> Self {
        let r = |salt| roll(seed, salt);
        let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
        Genome {
            seed,
            sea: lerp(0.42, 0.62, r(1)),
            mountains: lerp(0.4, 1.4, r(2)),
            peak_m: lerp(1800.0, 4800.0, r(3)),
            wet: lerp(0.35, 1.0, r(4)),
            wind: r(5) * std::f64::consts::TAU,
            cold: lerp(-0.15, 0.15, r(6)),
            zone: lerp(0.7, 1.6, r(7)),
            cities: lerp(40.0, 80.0, r(8)).round() as usize,
            roof: [
                Roof::Slate,
                Roof::RedTile,
                Roof::Copper,
                Roof::WhiteStone,
                Roof::Timber,
            ][(r(9) * 5.0) as usize % 5],
            lights: [
                Lights::Sodium,
                Lights::WhiteLed,
                Lights::Unlit,
                Lights::CatsEyes,
            ][(r(10) * 4.0) as usize % 4],
        }
    }
}

/// What covers one cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Sea,
    Lake,
    Land(Biome),
}

/// A designed world's own lands (one per cell) and cities, in place of the ones its climate would give.
pub(crate) struct Design {
    pub lands: Vec<Biome>,
    /// Cells that hold lakes (a design draws its own; hollows then only hold rivers).
    pub lakes: Vec<bool>,
    pub cities: Vec<City>,
}

/// A city of the continent.
#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub cell: (usize, usize),
    /// Middle of the city, m from the map's corner.
    pub pos: [f64; 2],
    pub name: String,
    /// 3 for the few largest, 2 for the rest.
    pub size: u8,
}

/// A highway between two cities, as the cells it runs through in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Highway {
    pub a: usize,
    pub b: usize,
    pub cells: Vec<(u16, u16)>,
}

/// The coarse layer of one seed's world.
pub struct Continent {
    pub genome: Genome,
    /// Height of the land above the sea, m (negative under the sea), per cell, row by row.
    pub height: Vec<f32>,
    /// Height with every hollow filled to its spill point, m: water runs downhill over this.
    pub filled: Vec<f32>,
    /// Rain drained through each cell, in cells' worth of average rain.
    pub flow: Vec<f32>,
    /// Where each land cell's water goes next (an index), or `usize::MAX` at the sea.
    pub down: Vec<usize>,
    /// Temperature 0 (frozen) ..1 (hot), and rain 0..1.
    pub temp: Vec<f32>,
    pub rain: Vec<f32>,
    pub ground: Vec<Ground>,
    /// Which landmass each land cell belongs to (0 for water).
    pub mass: Vec<u32>,
    pub cities: Vec<City>,
    pub highways: Vec<Highway>,
    /// Cells from each cell to the nearest highway (capped at 255).
    pub to_highway: Vec<u8>,
}

#[inline]
fn idx(x: usize, y: usize) -> usize {
    y * N + x
}

const NB: [(i32, i32, f32); 8] = [
    (1, 0, 1.0),
    (-1, 0, 1.0),
    (0, 1, 1.0),
    (0, -1, 1.0),
    (1, 1, std::f32::consts::SQRT_2),
    (-1, -1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
];

fn neighbours(i: usize) -> impl Iterator<Item = (usize, f32)> {
    let (x, y) = ((i % N) as i32, (i / N) as i32);
    NB.iter().filter_map(move |&(dx, dy, l)| {
        let (nx, ny) = (x + dx, y + dy);
        (nx >= 0 && ny >= 0 && nx < N as i32 && ny < N as i32)
            .then(|| (idx(nx as usize, ny as usize), l))
    })
}

pub(crate) fn fbm(seed: u64, x: f64, y: f64, octaves: u32) -> f64 {
    let (mut s, mut a, mut f) = (0.0, 0.5, 1.0);
    for o in 0..octaves {
        s += a * noise2(seed.wrapping_add(o as u64 * 7919), x * f, y * f);
        a *= 0.5;
        f *= 2.03;
    }
    s
}

/// Min-heap entry over an f32 key.
#[derive(PartialEq)]
pub(crate) struct Low(pub f32, pub usize);
impl Eq for Low {}
impl PartialOrd for Low {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Low {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

const SYL: [&[&str]; 3] = [
    &[
        "ar", "bel", "cor", "dun", "el", "fen", "gar", "hol", "is", "kel", "lor", "mar", "nor",
        "ost", "pen", "quin", "ros", "sal", "tor", "ul", "ven", "wyn", "bran", "cal", "dra", "esk",
    ],
    &["a", "e", "i", "o", "au", "ae", "", "", ""],
    &[
        "dale", "ford", "mere", "wick", "holm", "stead", "port", "ton", "by", "moor", "haven",
        "ridge", "burg", "field",
    ],
];

/// A city name from the seed's own syllables.
pub(crate) fn name(seed: u64, k: u64) -> String {
    let pick = |part: usize, salt: u64| {
        let l = SYL[part];
        l[(roll(seed ^ 0x4E41_4D45, k * 17 + salt) * l.len() as f64) as usize % l.len()]
    };
    let s = format!("{}{}{}", pick(0, 1), pick(1, 2), pick(2, 3));
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

impl Continent {
    pub fn new(seed: u64) -> Self {
        let g = Genome::of(seed);
        let s = seed;
        let n = N * N;

        // Height: broad hills plus ranges along ridge lines, falling to sea towards the map's edge.
        let mut e = vec![0f64; n];
        for y in 0..N {
            for x in 0..N {
                let (fx, fy) = (x as f64, y as f64);
                let base = fbm(s ^ 0xA1, fx / 120.0, fy / 120.0, 6);
                let rr = 1.0
                    - (fbm(s ^ 0xB2, fx / 70.0, fy / 70.0, 4) * 2.0)
                        .abs()
                        .min(1.0);
                let ridge = rr.powi(3) * 0.55 * g.mountains;
                // An island shape: the land fades into sea towards a ragged ring, never reaching the map's edge.
                let (cx, cy) = (fx / N as f64 * 2.0 - 1.0, fy / N as f64 * 2.0 - 1.0);
                let r = (cx * cx + cy * cy).sqrt();
                let ragged = r + 0.45 * fbm(s ^ 0xC0A5, fx / 110.0, fy / 110.0, 3);
                let m = ((0.95 - ragged) / 0.4).clamp(0.0, 1.0);
                let m = m * m * (3.0 - 2.0 * m);
                // And all of it well inside the map, so no coast runs straight along its edge.
                let far = r.max(cx.abs()).max(cy.abs());
                let m = m * ((0.97 - far) / 0.2).clamp(0.0, 1.0);
                e[idx(x, y)] = (base + ridge) * m - (1.0 - m) * 0.8;
            }
        }
        let mut sorted = e.clone();
        sorted.sort_by(f64::total_cmp);
        let sea_e = sorted[((g.sea * n as f64) as usize).min(n - 1)];
        let top = sorted[n - 1].max(sea_e + 1e-6);
        let height: Vec<f32> = e
            .iter()
            .map(|&v| {
                if v <= sea_e {
                    ((v - sea_e) * 4000.0).max(-4000.0) as f32
                } else {
                    (((v - sea_e) / (top - sea_e)).powf(1.4) * g.peak_m) as f32 + 1.0
                }
            })
            .collect();
        Self::finish(g, height, None)
    }

    /// Everything after the height map: water, climate, rivers, ground, cities and highways. A `design` fixes the
    /// ground's lands and the cities instead of reading them from the climate.
    pub(crate) fn finish(g: Genome, height: Vec<f32>, design: Option<Design>) -> Self {
        let s = g.seed;
        let n = N * N;
        let sea = |i: usize| height[i] <= 0.0;

        // Water: fill every hollow to its spill point (priority flood from the sea), then send each cell's water to
        // its lowest neighbour. A tiny rise per step makes the filled surface always drain.
        let mut filled = vec![f32::INFINITY; n];
        let mut heap = BinaryHeap::new();
        for (i, f) in filled.iter_mut().enumerate() {
            if sea(i) {
                *f = height[i];
                heap.push(Low(height[i], i));
            }
        }
        let mut down = vec![usize::MAX; n];
        let mut order = Vec::with_capacity(n);
        while let Some(Low(h, i)) = heap.pop() {
            if h > filled[i] {
                continue;
            }
            order.push(i);
            for (j, _) in neighbours(i) {
                if filled[j].is_infinite() {
                    filled[j] = height[j].max(h + 0.01);
                    if !sea(j) {
                        down[j] = i;
                    }
                    heap.push(Low(filled[j], j));
                }
            }
        }

        // Climate: colder to the north and up high; rain from noise and the sea, less in the lee of high ground.
        let mut temp = vec![0f32; n];
        let mut rain = vec![0f32; n];
        let (wx, wy) = (g.wind.cos(), g.wind.sin());
        for y in 0..N {
            for x in 0..N {
                let i = idx(x, y);
                let alt = (height[i].max(0.0) as f64 / g.peak_m).min(1.0);
                let t = 0.12 + 0.8 * (y as f64 / N as f64) - g.cold - alt * 0.6
                    + 0.12
                        * fbm(
                            s ^ 0xC3,
                            x as f64 / (90.0 * g.zone),
                            y as f64 / (90.0 * g.zone),
                            3,
                        );
                temp[i] = t.clamp(0.0, 1.0) as f32;
                // Upwind: the highest ground within 120 km takes the rain before it gets here.
                let mut shadow = 0.0f64;
                let mut sea_near = 0.0f64;
                for k in 1..=12 {
                    let (ux, uy) = (
                        x as f64 - wx * k as f64 * 5.0,
                        y as f64 - wy * k as f64 * 5.0,
                    );
                    if ux < 0.0 || uy < 0.0 || ux >= N as f64 || uy >= N as f64 {
                        sea_near = sea_near.max(1.0 - k as f64 / 13.0);
                        break;
                    }
                    let h = height[idx(ux as usize, uy as usize)];
                    if h <= 0.0 {
                        sea_near = sea_near.max(1.0 - k as f64 / 13.0);
                    }
                    shadow = shadow.max((h as f64 - height[i] as f64) / g.peak_m);
                }
                let r = (0.35
                    + 0.65
                        * (fbm(
                            s ^ 0xD4,
                            x as f64 / (80.0 * g.zone),
                            y as f64 / (80.0 * g.zone),
                            3,
                        ) + 0.5))
                    * g.wet
                    + 0.3 * sea_near
                    - 0.9 * shadow.max(0.0);
                rain[i] = r.clamp(0.0, 1.0) as f32;
            }
        }

        // Rivers: rain gathered downhill, highest cells first.
        let mut flow: Vec<f32> = (0..n)
            .map(|i| if sea(i) { 0.0 } else { rain[i] * 2.0 })
            .collect();
        for &i in order.iter().rev() {
            if down[i] != usize::MAX {
                flow[down[i]] += flow[i];
            }
        }

        // Ground: sea, lakes (hollows filled more than a few metres), else a land kind from climate and height.
        let ground: Vec<Ground> = (0..n)
            .map(|i| {
                if sea(i) {
                    return Ground::Sea;
                }
                if let Some(d) = &design {
                    return if d.lakes[i] {
                        Ground::Lake
                    } else {
                        Ground::Land(d.lands[i])
                    };
                }
                // Only deep hollows hold lakes; shallow ones the river runs through.
                if filled[i] - height[i] > (g.peak_m * 0.04) as f32 {
                    return Ground::Lake;
                }
                let (x, y) = ((i % N) as f64, (i / N) as f64);
                let alt = (height[i] as f64 / g.peak_m).min(1.0);
                let (t, r) = (temp[i] as f64, rain[i] as f64);
                let hot = fbm(s ^ 0xE5, x / 40.0, y / 40.0, 2);
                Ground::Land(if alt > 0.55 && hot > 0.32 {
                    Biome::Volcanic
                } else if alt > 0.62 {
                    if t < 0.3 {
                        Biome::Pass
                    } else {
                        Biome::Alpine
                    }
                } else if t < 0.2 {
                    Biome::Tundra
                } else if r < 0.14 && alt < 0.08 {
                    Biome::SaltFlat
                } else if r < 0.2 {
                    if t > 0.6 {
                        Biome::Dunes
                    } else {
                        Biome::Desert
                    }
                } else if r < 0.3 && alt > 0.25 {
                    Biome::Canyon
                } else if r > 0.72 && alt < 0.06 {
                    Biome::Marsh
                } else if r > 0.62 && t > 0.68 && alt > 0.2 {
                    Biome::Ghat
                } else if r < 0.45 && t > 0.55 {
                    Biome::Vineyard
                } else if r > 0.5 {
                    Biome::Forest
                } else {
                    Biome::Meadow
                })
            })
            .collect();
        let dry = |i: usize| matches!(ground[i], Ground::Land(_));

        // Landmasses, so highways only link cities on the same one.
        let mut mass = vec![0u32; n];
        let mut next = 0u32;
        let mut stack = Vec::new();
        for i0 in 0..n {
            if mass[i0] != 0 || !dry(i0) {
                continue;
            }
            next += 1;
            mass[i0] = next;
            stack.push(i0);
            while let Some(i) = stack.pop() {
                for (j, _) in neighbours(i) {
                    if mass[j] == 0 && dry(j) {
                        mass[j] = next;
                        stack.push(j);
                    }
                }
            }
        }

        let slope = |i: usize| {
            neighbours(i)
                .map(|(j, l)| ((height[j] - height[i]).abs() as f64) / (l as f64 * CELL))
                .fold(0.0, f64::max)
        };

        // Cities: flat, by a river or the coast, warm enough and not high; the best sites first, kept apart.
        let mut cand: Vec<(f64, usize)> = (0..n)
            .filter(|&i| dry(i) && slope(i) < 0.06)
            .filter(|&i| {
                let (x, y) = (i % N, i / N);
                x > 3 && y > 3 && x < N - 4 && y < N - 4
            })
            .map(|i| {
                let (x, y) = ((i % N) as f64, (i / N) as f64);
                let coast = neighbours(i).any(|(j, _)| sea(j)) as u8 as f64;
                let river = ((flow[i] / RIVER_FLOW) as f64).min(3.0) / 3.0;
                let alt = height[i] as f64 / g.peak_m;
                let t = temp[i] as f64;
                let score = 1.0 + 0.8 * river + 0.6 * coast
                    - 1.6 * alt
                    - 1.2 * (t - 0.55).abs()
                    - slope(i) * 4.0
                    + 0.35 * roll(s ^ 0xF6, i as u64)
                    + 0.1 * fbm(s ^ 0x17, x / 30.0, y / 30.0, 1);
                (score, i)
            })
            .collect();
        cand.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut cities: Vec<City> = Vec::new();
        if let Some(d) = &design {
            cities = d.cities.clone();
            cand.clear();
        }
        for (_, i) in cand {
            let (x, y) = (i % N, i / N);
            if cities.iter().all(|c| {
                let (dx, dy) = (c.cell.0 as f64 - x as f64, c.cell.1 as f64 - y as f64);
                (dx * dx + dy * dy).sqrt() >= CITY_SPACING
            }) {
                let k = cities.len() as u64;
                cities.push(City {
                    cell: (x, y),
                    pos: [(x as f64 + 0.5) * CELL, (y as f64 + 0.5) * CELL],
                    name: name(s, k),
                    size: if k < 4 { 3 } else { 2 },
                });
                if cities.len() >= g.cities {
                    break;
                }
            }
        }

        // Highways: a spanning tree over each landmass's cities, plus a link to each city's next nearest for loops,
        // each planned over the land (steep ground costs, rivers cost a bridge, lakes and sea are closed).
        let mut links: Vec<(usize, usize)> = Vec::new();
        let d = |a: &City, b: &City| {
            let (dx, dy) = (a.pos[0] - b.pos[0], a.pos[1] - b.pos[1]);
            (dx * dx + dy * dy).sqrt()
        };
        // A designed world is one country: its islands join the mainland over causeways, so all its cities link up.
        let cross = design.is_some();
        let cmass = |c: &City| {
            if cross {
                1
            } else {
                mass[idx(c.cell.0, c.cell.1)]
            }
        };
        let mut inside = vec![false; cities.len()];
        for start in 0..cities.len() {
            if inside[start] {
                continue;
            }
            inside[start] = true;
            let mut tree = vec![start];
            loop {
                let mut best: Option<(f64, usize, usize)> = None;
                for &a in &tree {
                    for b in 0..cities.len() {
                        if inside[b] || cmass(&cities[b]) != cmass(&cities[a]) {
                            continue;
                        }
                        let l = d(&cities[a], &cities[b]);
                        if best.is_none_or(|(bl, _, _)| l < bl) {
                            best = Some((l, a, b));
                        }
                    }
                }
                let Some((_, a, b)) = best else { break };
                inside[b] = true;
                tree.push(b);
                links.push((a, b));
            }
        }
        for a in 0..cities.len() {
            let mut near: Vec<(f64, usize)> = (0..cities.len())
                // Loops stay on their own land: one causeway out to an island is enough.
                .filter(|&b| {
                    let real = |c: &City| mass[idx(c.cell.0, c.cell.1)];
                    b != a && real(&cities[b]) == real(&cities[a])
                })
                .map(|b| (d(&cities[a], &cities[b]), b))
                .filter(|&(l, _)| l < 180_000.0)
                .collect();
            near.sort_by(|x, y| x.0.total_cmp(&y.0));
            for &(_, b) in near.iter().take(2) {
                if !links
                    .iter()
                    .any(|&(p, q)| (p, q) == (a, b) || (p, q) == (b, a))
                {
                    links.push((a, b));
                }
            }
        }
        let cost = |i: usize| -> f32 {
            match ground[i] {
                Ground::Land(_) => {
                    let bridge = if flow[i] > RIVER_FLOW { 3.0 } else { 0.0 };
                    1.0 + (slope(i) as f32 * 30.0).powi(2) + bridge
                }
                // Shallow sea: a causeway, dear enough that the planner takes the shortest crossing it can.
                Ground::Sea if cross && height[i] > -260.0 => 40.0,
                _ => f32::INFINITY,
            }
        };
        let costs: Vec<f32> = (0..n).map(cost).collect();
        let mut highways = Vec::new();
        let mut dist = vec![f32::INFINITY; n];
        let mut prev = vec![usize::MAX; n];
        let mut touched = Vec::new();
        for (a, b) in links {
            let (from, to) = (cities[a].cell, cities[b].cell);
            if let Some(cells) = astar(
                &costs,
                idx(from.0, from.1),
                idx(to.0, to.1),
                &mut dist,
                &mut prev,
                &mut touched,
            ) {
                highways.push(Highway {
                    a,
                    b,
                    cells: cells
                        .iter()
                        .map(|&i| ((i % N) as u16, (i / N) as u16))
                        .collect(),
                });
            }
        }

        // How far every cell is from a highway, for siting towns and lanes.
        let mut to_highway = vec![u8::MAX; n];
        let mut queue = std::collections::VecDeque::new();
        for h in &highways {
            for &(x, y) in &h.cells {
                let i = idx(x as usize, y as usize);
                if to_highway[i] != 0 {
                    to_highway[i] = 0;
                    queue.push_back(i);
                }
            }
        }
        while let Some(i) = queue.pop_front() {
            let d = to_highway[i];
            if d == u8::MAX - 1 {
                continue;
            }
            for (j, _) in neighbours(i) {
                if to_highway[j] == u8::MAX {
                    to_highway[j] = d + 1;
                    queue.push_back(j);
                }
            }
        }

        Continent {
            genome: g,
            height,
            filled,
            flow,
            down,
            temp,
            rain,
            ground,
            mass,
            cities,
            highways,
            to_highway,
        }
    }

    /// The cell under a point (m from the map's corner), clamped to the map.
    pub fn cell_at(&self, x: f64, y: f64) -> usize {
        let cx = ((x / CELL) as isize).clamp(0, N as isize - 1) as usize;
        let cy = ((y / CELL) as isize).clamp(0, N as isize - 1) as usize;
        idx(cx, cy)
    }

    /// What covers the ground at a point.
    pub fn ground_at(&self, x: f64, y: f64) -> Ground {
        // The coast follows the smooth height, not the cells' edges.
        let g = self.ground[self.cell_at(x, y)];
        let h = self.height_at(x, y);
        match g {
            Ground::Sea if h > 0.0 => self.ground[self.nearest_land(x, y)],
            Ground::Land(_) if h <= 0.0 => Ground::Sea,
            _ => g,
        }
    }

    /// The land cell nearest a point, or its own cell if no land is next to it.
    fn nearest_land(&self, x: f64, y: f64) -> usize {
        let i = self.cell_at(x, y);
        neighbours(i)
            .filter(|&(j, _)| matches!(self.ground[j], Ground::Land(_)))
            .min_by(|a, b| {
                let d = |j: usize| {
                    let (cx, cy) = (((j % N) as f64 + 0.5) * CELL, ((j / N) as f64 + 0.5) * CELL);
                    (cx - x).hypot(cy - y)
                };
                d(a.0).total_cmp(&d(b.0))
            })
            .map_or(i, |(j, _)| j)
    }

    /// Height of the coarse land at a point, m, smoothly between cell middles.
    pub fn height_at(&self, x: f64, y: f64) -> f64 {
        let (fx, fy) = (
            (x / CELL - 0.5).clamp(0.0, N as f64 - 1.001),
            (y / CELL - 0.5).clamp(0.0, N as f64 - 1.001),
        );
        let (ix, iy) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - ix as f64, fy - iy as f64);
        let h = |x: usize, y: usize| self.height[idx(x, y)] as f64;
        let a = h(ix, iy) + (h(ix + 1, iy) - h(ix, iy)) * tx;
        let b = h(ix, iy + 1) + (h(ix + 1, iy + 1) - h(ix, iy + 1)) * tx;
        a + (b - a) * ty
    }

    pub fn at(&self, x: usize, y: usize) -> Ground {
        self.ground[idx(x, y)]
    }

    /// Whether the cell carries a river.
    pub fn river(&self, i: usize) -> bool {
        matches!(self.ground[i], Ground::Land(_)) && self.flow[i] > RIVER_FLOW
    }
}

/// Cheapest path from `a` to `b` over `costs` (infinite = closed), reusing scratch buffers.
fn astar(
    costs: &[f32],
    a: usize,
    b: usize,
    dist: &mut [f32],
    prev: &mut [usize],
    touched: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    for &i in touched.iter() {
        dist[i] = f32::INFINITY;
        prev[i] = usize::MAX;
    }
    touched.clear();
    let (bx, by) = ((b % N) as f32, (b / N) as f32);
    let h = |i: usize| {
        let (x, y) = ((i % N) as f32, (i / N) as f32);
        ((x - bx).powi(2) + (y - by).powi(2)).sqrt()
    };
    let mut open = BinaryHeap::new();
    dist[a] = 0.0;
    touched.push(a);
    open.push(Low(h(a), a));
    while let Some(Low(f, i)) = open.pop() {
        if i == b {
            let mut out = vec![b];
            let mut k = b;
            while prev[k] != usize::MAX {
                k = prev[k];
                out.push(k);
            }
            out.reverse();
            return Some(out);
        }
        if f > dist[i] + h(i) + 1e-3 {
            continue;
        }
        for (j, l) in neighbours(i) {
            let c = costs[j];
            if !c.is_finite() {
                continue;
            }
            // Squeezing diagonally past a closed cell crosses the smooth coast there: only where there is no
            // other way.
            let squeeze = if l > 1.0
                && (!costs[idx(j % N, i / N)].is_finite() || !costs[idx(i % N, j / N)].is_finite())
            {
                20.0
            } else {
                1.0
            };
            let nd = dist[i] + squeeze * l * (costs[i] + c) * 0.5;
            if nd < dist[j] {
                if dist[j].is_infinite() {
                    touched.push(j);
                }
                dist[j] = nd;
                prev[j] = i;
                open.push(Low(nd + h(j), j));
            }
        }
    }
    None
}

/// Broken world rules for one continent: the seed farm runs these over many seeds.
pub fn rule_breaks(c: &Continent) -> Vec<String> {
    let mut out = Vec::new();
    let n = N * N;
    // The map's edge is sea all round.
    for k in 0..N {
        for (x, y) in [(k, 0), (k, N - 1), (0, k), (N - 1, k)] {
            if c.at(x, y) != Ground::Sea {
                out.push(format!("edge cell ({x},{y}) is not sea"));
                return out;
            }
        }
    }
    let sea = c.ground.iter().filter(|g| **g == Ground::Sea).count() as f64 / n as f64;
    if (sea - c.genome.sea).abs() > 0.03 {
        out.push(format!(
            "sea share {sea:.3} far from the genome's {:.3}",
            c.genome.sea
        ));
    }
    if c.cities.len() * 2 < c.genome.cities {
        out.push(format!(
            "only {} of {} cities found room",
            c.cities.len(),
            c.genome.cities
        ));
    }
    for city in &c.cities {
        if !matches!(c.at(city.cell.0, city.cell.1), Ground::Land(_)) {
            out.push(format!("{} stands in water", city.name));
        }
    }
    for h in &c.highways {
        if let Some(&(x, y)) = h
            .cells
            .iter()
            .find(|&&(x, y)| !matches!(c.at(x as usize, y as usize), Ground::Land(_)))
        {
            out.push(format!(
                "highway {}-{} crosses water at ({x},{y})",
                c.cities[h.a].name, c.cities[h.b].name
            ));
        }
        if h.cells.windows(2).any(|w| {
            (w[0].0 as i32 - w[1].0 as i32).abs() > 1 || (w[0].1 as i32 - w[1].1 as i32).abs() > 1
        }) {
            out.push("highway has a gap".into());
        }
    }
    // Every city reaches every other on its landmass by highway.
    let mut group: Vec<usize> = (0..c.cities.len()).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for h in &c.highways {
        let (ra, rb) = (root(&mut group, h.a), root(&mut group, h.b));
        group[ra] = rb;
    }
    for a in 0..c.cities.len() {
        for b in a + 1..c.cities.len() {
            let (ca, cb) = (c.cities[a].cell, c.cities[b].cell);
            if c.mass[ca.1 * N + ca.0] == c.mass[cb.1 * N + cb.0]
                && root(&mut group, a) != root(&mut group, b)
            {
                out.push(format!(
                    "{} can't reach {} by highway",
                    c.cities[a].name, c.cities[b].name
                ));
            }
        }
    }
    // Rivers end in the sea: every land cell drains, step by step, down to it.
    for i in (0..n).step_by(97) {
        if matches!(c.ground[i], Ground::Sea) {
            continue;
        }
        let (mut k, mut steps) = (i, 0);
        while c.down[k] != usize::MAX && steps < n {
            k = c.down[k];
            steps += 1;
        }
        if c.ground[k] != Ground::Sea && c.height[k] > 0.0 {
            out.push(format!("water at cell {i} never reaches the sea"));
            break;
        }
    }
    let kinds: std::collections::HashSet<_> = c
        .ground
        .iter()
        .filter_map(|g| match g {
            Ground::Land(b) => Some(*b as u8),
            _ => None,
        })
        .collect();
    if kinds.len() < 6 {
        out.push(format!("only {} kinds of land", kinds.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continents_keep_the_world_rules() {
        for seed in 1..=3 {
            let c = Continent::new(seed);
            let breaks = rule_breaks(&c);
            assert!(breaks.is_empty(), "seed {seed}: {breaks:?}");
            assert!(
                c.cities.len() >= 30,
                "seed {seed}: {} cities",
                c.cities.len()
            );
            assert!(!c.highways.is_empty());
        }
    }

    #[test]
    fn seeds_give_different_worlds() {
        let (a, b) = (Continent::new(11), Continent::new(12));
        assert_ne!(a.genome, b.genome);
        let same = a
            .ground
            .iter()
            .zip(&b.ground)
            .filter(|(x, y)| x == y)
            .count();
        assert!(same < N * N * 3 / 4, "{same} cells alike");
        assert_eq!(
            Continent::new(11).cities,
            a.cities,
            "a seed always gives the same world"
        );
    }
}
