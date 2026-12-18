//! The region layer of the open world: towns, villages and the lanes that link them, cut from a [`Continent`].
//!
//! Settlements come from a jittered grid of candidate sites ([`SITE`] m apart), each judged on its own by rules
//! (dry, fairly flat, not in a city, nearer a highway or river scores better), so any part of the map can be worked
//! out alone and in any order, with no seams. Each settlement owns one lane, planned on a fine grid ([`FINE`] m) over
//! the land to the nearest highway or a bigger settlement, whichever is closer; steep ground and river crossings
//! cost more, water is closed. Everything is a pure function of the seed and the place.

use std::collections::{BinaryHeap, HashMap};

use crate::continent::{name, roll, Continent, Ground, Low, CELL, SIZE};

/// Spacing of candidate settlement sites, m.
pub const SITE: f64 = 3000.0;
/// Side of a fine-grid square for planning lanes, m.
pub const FINE: f64 = 250.0;
/// No settlement within this of a city's middle, m.
pub const CITY_CLEAR: f64 = 5000.0;
/// A settlement looks this far for a highway or a bigger settlement to join, m.
pub const REACH: f64 = 14_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Size {
    Hamlet = 1,
    Village = 2,
    Town = 3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settlement {
    /// Which candidate site it stands on: (column, row) of the [`SITE`] grid.
    pub site: (i32, i32),
    /// Middle, m from the map's corner.
    pub pos: [f64; 2],
    pub size: Size,
    pub name: String,
}

/// What a lane joins at its far end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    /// A highway, at the middle of one of its cells (the drivable highway is smoothed, so it passes near, not
    /// through, that point).
    Highway,
    /// A city's middle (its index), or another settlement's (its site).
    City(usize),
    Settlement((i32, i32)),
}

/// A lane: the settlement it serves, what it joins, and its path, m from the map's corner, every [`FINE`] m or so.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub from: (i32, i32),
    pub to: Join,
    pub path: Vec<[f64; 2]>,
}

fn slope(c: &Continent, x: f64, y: f64) -> f64 {
    let d = CELL * 0.5;
    let gx = (c.height_at(x + d, y) - c.height_at(x - d, y)) / (2.0 * d);
    let gy = (c.height_at(x, y + d) - c.height_at(x, y - d)) / (2.0 * d);
    (gx * gx + gy * gy).sqrt()
}

/// The settlement on candidate site `(i, j)`, if the rules allow one there.
pub fn settlement(c: &Continent, i: i32, j: i32) -> Option<Settlement> {
    let seed = c.genome.seed ^ 0x005E_771E;
    let h = |k: u64| {
        roll(
            seed,
            ((i as i64 as u64) << 32 ^ (j as u32 as u64))
                .wrapping_mul(31)
                .wrapping_add(k),
        )
    };
    let x = (i as f64 + 0.2 + 0.6 * h(1)) * SITE;
    let y = (j as f64 + 0.2 + 0.6 * h(2)) * SITE;
    if x < 0.0 || y < 0.0 || x >= SIZE || y >= SIZE {
        return None;
    }
    // Dry ground all round, not too steep, clear of cities.
    for (dx, dy) in [
        (0.0, 0.0),
        (600.0, 0.0),
        (-600.0, 0.0),
        (0.0, 600.0),
        (0.0, -600.0),
    ] {
        if !matches!(c.ground_at(x + dx, y + dy), Ground::Land(_)) {
            return None;
        }
    }
    let s = slope(c, x, y);
    if s > 0.09 {
        return None;
    }
    if c.cities.iter().any(|city| {
        let (dx, dy) = (city.pos[0] - x, city.pos[1] - y);
        dx * dx + dy * dy < CITY_CLEAR * CITY_CLEAR
    }) {
        return None;
    }
    let cell = c.cell_at(x, y);
    let road = (c.to_highway[cell] as f64 * CELL / 20_000.0).min(1.0);
    let water = (c.flow[cell] as f64 / crate::continent::RIVER_FLOW as f64).min(1.0);
    let alt = c.height_at(x, y) / c.genome.peak_m;
    let t = c.temp[cell] as f64;
    let score = 0.55 - 0.45 * road + 0.25 * water - 0.8 * alt - 0.7 * (t - 0.55).abs() - 2.0 * s
        + 0.5 * h(3);
    if score < 0.42 {
        return None;
    }
    let size = if score > 0.7 {
        Size::Town
    } else if score > 0.52 {
        Size::Village
    } else {
        Size::Hamlet
    };
    Some(Settlement {
        site: (i, j),
        pos: [x, y],
        size,
        name: name(seed, (i as i64 * 7919 + j as i64) as u64),
    })
}

/// Every settlement whose site lies within `[x0, x1) × [y0, y1)` m.
pub fn settlements_in(c: &Continent, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Settlement> {
    let (i0, j0) = ((x0 / SITE).floor() as i32, (y0 / SITE).floor() as i32);
    let (i1, j1) = ((x1 / SITE).ceil() as i32, (y1 / SITE).ceil() as i32);
    let mut out = Vec::new();
    for j in j0..j1 {
        for i in i0..i1 {
            if let Some(s) = settlement(c, i, j) {
                if s.pos[0] >= x0 && s.pos[0] < x1 && s.pos[1] >= y0 && s.pos[1] < y1 {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// Lanes run from a settlement to the nearest one of higher rank: bigger, or as big and nearer a highway. So lanes
/// join up into branching trees that lead out to the highways, as real country roads do.
fn rank(c: &Continent, s: &Settlement) -> (Size, std::cmp::Reverse<u8>, (i32, i32)) {
    (
        s.size,
        std::cmp::Reverse(c.to_highway[c.cell_at(s.pos[0], s.pos[1])]),
        s.site,
    )
}

/// Where settlement `s`'s lane goes: the nearest highway cell or bigger settlement within [`REACH`].
fn lane_target(c: &Continent, s: &Settlement) -> Option<([f64; 2], Join)> {
    let mut best: Option<(f64, [f64; 2], Join)> = None;
    let mut take = |p: [f64; 2], j: Join| {
        let d = (p[0] - s.pos[0]).hypot(p[1] - s.pos[1]);
        if d <= REACH && best.is_none_or(|(b, _, _)| d < b) {
            best = Some((d, p, j));
        }
    };
    let r = (REACH / CELL).ceil() as i64;
    let (cx, cy) = ((s.pos[0] / CELL) as i64, (s.pos[1] / CELL) as i64);
    if (c.to_highway[c.cell_at(s.pos[0], s.pos[1])] as f64) * CELL <= REACH {
        for h in &c.highways {
            for &(x, y) in &h.cells {
                if (x as i64 - cx).abs() <= r && (y as i64 - cy).abs() <= r {
                    take(
                        [(x as f64 + 0.5) * CELL, (y as f64 + 0.5) * CELL],
                        Join::Highway,
                    );
                }
            }
        }
    }
    for (k, city) in c.cities.iter().enumerate() {
        take(city.pos, Join::City(k));
    }
    for o in settlements_in(
        c,
        s.pos[0] - REACH,
        s.pos[1] - REACH,
        s.pos[0] + REACH,
        s.pos[1] + REACH,
    ) {
        if rank(c, &o) > rank(c, s) {
            take(o.pos, Join::Settlement(o.site));
        }
    }
    best.map(|(_, p, j)| (p, j))
}

/// The lane from settlement `s`, planned over the land; `None` if it has nowhere to go or no dry way there.
pub fn lane(c: &Continent, s: &Settlement) -> Option<Lane> {
    let (to, join) = lane_target(c, s)?;
    let margin = 3000.0;
    let (x0, y0) = (s.pos[0].min(to[0]) - margin, s.pos[1].min(to[1]) - margin);
    let w = (((s.pos[0].max(to[0]) + margin - x0) / FINE).ceil() as usize).max(2);
    let hgt = (((s.pos[1].max(to[1]) + margin - y0) / FINE).ceil() as usize).max(2);
    let at = |i: usize| {
        (
            x0 + ((i % w) as f64 + 0.5) * FINE,
            y0 + ((i / w) as f64 + 0.5) * FINE,
        )
    };
    let cost: Vec<f32> = (0..w * hgt)
        .map(|i| {
            let (x, y) = at(i);
            if !matches!(c.ground_at(x, y), Ground::Land(_)) {
                return f32::INFINITY;
            }
            let bridge = if c.river(c.cell_at(x, y)) { 2.0 } else { 0.0 };
            // A little lumpiness so lanes wander over the land instead of running ruler-straight.
            let lump = 0.6
                * (crate::endless::noise2(c.genome.seed ^ 0x1A4E, x / 900.0, y / 900.0) as f32
                    + 1.0);
            1.0 + lump + (slope(c, x, y) as f32 * 25.0).powi(2) + bridge
        })
        .collect();
    let cell = |p: [f64; 2]| {
        let (i, j) = (((p[0] - x0) / FINE) as usize, ((p[1] - y0) / FINE) as usize);
        j.min(hgt - 1) * w + i.min(w - 1)
    };
    let (a, b) = (cell(s.pos), cell(to));
    if !cost[a].is_finite() || !cost[b].is_finite() {
        return None;
    }
    let (bx, by) = ((b % w) as f32, (b / w) as f32);
    let heur = |i: usize| (((i % w) as f32 - bx).powi(2) + ((i / w) as f32 - by).powi(2)).sqrt();
    let mut dist: HashMap<usize, f32> = HashMap::new();
    let mut prev: HashMap<usize, usize> = HashMap::new();
    let mut open = BinaryHeap::new();
    dist.insert(a, 0.0);
    open.push(Low(heur(a), a));
    while let Some(Low(f, i)) = open.pop() {
        let di = dist[&i];
        if i == b {
            let (bx0, by0) = at(b);
            let mut out = vec![to, [bx0, by0]];
            let mut k = b;
            while let Some(&p) = prev.get(&k) {
                k = p;
                let (x, y) = at(k);
                out.push([x, y]);
            }
            out.push(s.pos);
            out.reverse();
            return Some(Lane {
                from: s.site,
                to: join,
                path: out,
            });
        }
        if f > di + heur(i) + 1e-3 {
            continue;
        }
        let (x, y) = ((i % w) as i64, (i / w) as i64);
        for (dx, dy, l) in [
            (1, 0, 1.0f32),
            (-1, 0, 1.0),
            (0, 1, 1.0),
            (0, -1, 1.0),
            (1, 1, std::f32::consts::SQRT_2),
            (-1, -1, std::f32::consts::SQRT_2),
            (1, -1, std::f32::consts::SQRT_2),
            (-1, 1, std::f32::consts::SQRT_2),
        ] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as i64 || ny >= hgt as i64 {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            if !cost[j].is_finite() {
                continue;
            }
            let nd = di + l * (cost[i] + cost[j]) * 0.5;
            if dist.get(&j).is_none_or(|&d| nd < d) {
                dist.insert(j, nd);
                prev.insert(j, i);
                open.push(Low(nd + heur(j), j));
            }
        }
    }
    None
}

/// Broken region rules for the square `[x0, x0 + side)²`: settlements on dry land and apart, lanes on dry land with
/// no jumps, and most settlements joined to the road network.
pub fn rule_breaks(c: &Continent, x0: f64, y0: f64, side: f64) -> Vec<String> {
    let mut out = Vec::new();
    let ss = settlements_in(c, x0, y0, x0 + side, y0 + side);
    let mut joined = 0;
    for s in &ss {
        if !matches!(c.ground_at(s.pos[0], s.pos[1]), Ground::Land(_)) {
            out.push(format!("{} stands in water", s.name));
        }
        if let Some(l) = lane(c, s) {
            joined += 1;
            if let Some(p) = l
                .path
                .iter()
                .find(|p| !matches!(c.ground_at(p[0], p[1]), Ground::Land(_)))
            {
                out.push(format!(
                    "lane from {} runs through water at {:.0},{:.0}",
                    s.name, p[0], p[1]
                ));
            }
            if l.path
                .windows(2)
                .any(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1]) > FINE * 1.5)
            {
                out.push(format!("lane from {} has a gap", s.name));
            }
        }
    }
    for (k, a) in ss.iter().enumerate() {
        for b in &ss[k + 1..] {
            if (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]) < SITE * 0.4 {
                out.push(format!("{} and {} stand too close", a.name, b.name));
            }
        }
    }
    if !ss.is_empty() && joined * 10 < ss.len() * 8 {
        out.push(format!(
            "only {joined} of {} settlements have a lane",
            ss.len()
        ));
    }
    out
}

/// A square of the map around the first city: where a drive starts.
pub fn home(c: &Continent) -> [f64; 2] {
    c.cities
        .first()
        .map_or([SIZE / 2.0, SIZE / 2.0], |city| city.pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_keep_the_rules_round_the_first_city() {
        for seed in 1..=2 {
            let c = Continent::new(seed);
            let h = home(&c);
            let breaks = rule_breaks(&c, h[0] - 25_000.0, h[1] - 25_000.0, 50_000.0);
            assert!(breaks.is_empty(), "seed {seed}: {breaks:?}");
            let ss = settlements_in(
                &c,
                h[0] - 25_000.0,
                h[1] - 25_000.0,
                h[0] + 25_000.0,
                h[1] + 25_000.0,
            );
            assert!(ss.len() >= 15, "seed {seed}: {} settlements", ss.len());
        }
    }

    #[test]
    fn a_settlement_is_the_same_however_it_is_reached() {
        let c = Continent::new(4);
        let h = home(&c);
        let all = settlements_in(
            &c,
            h[0] - 20_000.0,
            h[1] - 20_000.0,
            h[0] + 20_000.0,
            h[1] + 20_000.0,
        );
        for s in &all {
            assert_eq!(settlement(&c, s.site.0, s.site.1).as_ref(), Some(s));
        }
    }
}
