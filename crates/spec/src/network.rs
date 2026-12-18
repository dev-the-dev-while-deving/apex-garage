//! The drivable road network of the open world: highways and country lanes as smooth centre lines, cut from the
//! plans of a [`Continent`] and its regions.
//!
//! The plans are coarse (highways run through 2 km cells, lanes through a 250 m grid), so each road is traced over
//! its plan the way a driver would steer along it: a point a little way ahead on the plan is chased, with the
//! heading turned no faster than the road's tightest corner allows, and the plan swayed a little from side to side
//! so long runs are not ruler-straight. The result is sampled every [`STEP`] m and starts and ends exactly on the
//! places it joins (city and settlement middles, or a point on a highway). Every road is a pure function of the
//! seed and which road it is, so any copy of the world, in any order, traces the same one.

use std::collections::HashMap;

use crate::continent::{Continent, Ground, CELL};
use crate::endless::{noise1, STEP};
use crate::region::{self, Join, Settlement, REACH};

/// Which road: a continent highway (its index) or the lane of the settlement on a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RoadId {
    Highway(u32),
    Lane(i32, i32),
}

/// One sample of a road's centre line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    /// Position, m from the map's corner.
    pub pos: [f64; 2],
    /// Unit direction of travel.
    pub dir: [f64; 2],
    /// Distance from the road's start, m.
    pub s: f64,
    /// Signed curvature, 1/m (positive turns left).
    pub curvature: f64,
}

/// A traced road.
#[derive(Clone, Debug)]
pub struct Road {
    pub id: RoadId,
    pub pts: Vec<Pt>,
}

/// How a kind of road is traced over its plan.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// How far ahead on the plan the tracer aims, m.
    pub look: f64,
    /// Tightest corner, m of radius.
    pub radius: f64,
    /// How far the plan is swayed to either side, m, and over what length one sway runs, m.
    pub sway: f64,
    pub wave: f64,
}

/// Highways: broad sweepers.
pub const HIGHWAY: Style = Style {
    look: 480.0,
    radius: 300.0,
    sway: 380.0,
    wave: 7000.0,
};
/// Lanes: tighter, wandering bends.
pub const LANE: Style = Style {
    look: 140.0,
    radius: 60.0,
    sway: 30.0,
    wave: 600.0,
};

fn wrap(mut a: f64) -> f64 {
    while a > std::f64::consts::PI {
        a -= std::f64::consts::TAU;
    }
    while a < -std::f64::consts::PI {
        a += std::f64::consts::TAU;
    }
    a
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The plan `path` filled in every 25 m and swayed side to side by up to `st.sway` (none at either end).
fn guide(path: &[[f64; 2]], st: &Style, seed: u64) -> Vec<[f64; 2]> {
    let mut dense: Vec<[f64; 2]> = Vec::new();
    for w in path.windows(2) {
        let n = (dist(w[0], w[1]) / 25.0).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f64 / n as f64;
            dense.push([
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ]);
        }
    }
    dense.extend(path.last().copied());
    if dense.len() < 3 {
        return dense;
    }
    let mut along = vec![0.0; dense.len()];
    for k in 1..dense.len() {
        along[k] = along[k - 1] + dist(dense[k - 1], dense[k]);
    }
    let total = along[dense.len() - 1];
    let ease = (st.wave * 0.5).min(total * 0.3).max(1.0);
    let mut out = dense.clone();
    for k in 1..dense.len() - 1 {
        let (a, b) = (dense[k - 1], dense[k + 1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-9);
        let taper = (along[k] / ease)
            .min((total - along[k]) / ease)
            .clamp(0.0, 1.0);
        let off = st.sway * taper * noise1(seed, along[k] / st.wave);
        out[k] = [dense[k][0] - dy / l * off, dense[k][1] + dx / l * off];
    }
    out
}

/// Trace a road over `guide`, from its first point to exactly its last.
fn trace(id: RoadId, guide: &[[f64; 2]], st: &Style) -> Road {
    let mut pos = guide[0];
    let end = *guide.last().unwrap();
    let mut i = 0usize;
    let aim = |i: &mut usize, pos: [f64; 2]| {
        while *i + 1 < guide.len() && dist(guide[*i], pos) < st.look {
            *i += 1;
        }
        guide[*i]
    };
    let t = aim(&mut i, pos);
    let mut heading = (t[1] - pos[1]).atan2(t[0] - pos[0]);
    let most = STEP / st.radius;
    let length: f64 = guide.windows(2).map(|w| dist(w[0], w[1])).sum();
    let limit = (3.0 * length / STEP) as usize + 2000;
    let mut ps = vec![pos];
    while dist(pos, end) >= STEP && ps.len() < limit {
        // Once the end has fallen behind (it lay inside the tightest turn), stop and ease over onto it instead.
        if i + 1 == guide.len()
            && (end[0] - pos[0]) * heading.cos() + (end[1] - pos[1]) * heading.sin() <= 0.0
        {
            break;
        }
        let t = aim(&mut i, pos);
        let want = (t[1] - pos[1]).atan2(t[0] - pos[0]);
        heading += wrap(want - heading).clamp(-most, most);
        pos = [pos[0] + heading.cos() * STEP, pos[1] + heading.sin() * STEP];
        ps.push(pos);
    }
    // Close the last gap by easing the final stretch over onto the end, over 40 times the gap (at least 120 m).
    let n = ps.len();
    let gap = [end[0] - pos[0], end[1] - pos[1]];
    let tail = (((40.0 * gap[0].hypot(gap[1])).max(120.0) / STEP) as usize)
        .min(n - 1)
        .max(1);
    let start = n - tail;
    for (k, p) in ps.iter_mut().enumerate().skip(start) {
        let u = (k - start + 1) as f64 / tail as f64;
        let w = u * u * (3.0 - 2.0 * u);
        p[0] += gap[0] * w;
        p[1] += gap[1] * w;
    }
    *ps.last_mut().unwrap() = end;
    let heading_at = |k: usize| {
        let (a, b) = (ps[k.saturating_sub(1)], ps[(k + 1).min(n - 1)]);
        (b[1] - a[1]).atan2(b[0] - a[0])
    };
    let pts = (0..n)
        .map(|k| {
            let h = heading_at(k);
            let curvature = if k + 1 < n && k > 0 {
                let (a, b, c) = (ps[k - 1], ps[k], ps[k + 1]);
                let h0 = (b[1] - a[1]).atan2(b[0] - a[0]);
                let h1 = (c[1] - b[1]).atan2(c[0] - b[0]);
                wrap(h1 - h0) / STEP
            } else {
                0.0
            };
            Pt {
                pos: ps[k],
                dir: [h.cos(), h.sin()],
                s: k as f64 * STEP,
                curvature,
            }
        })
        .collect();
    Road { id, pts }
}

fn dry(c: &Continent, p: [f64; 2]) -> bool {
    matches!(c.ground_at(p[0], p[1]), Ground::Land(_))
}

/// Trace over `guide`, and where the road cuts across water the plan only skirts (a corner of a lake taken
/// short), push the plan's points there away from the water and trace again.
fn trace_dry(c: &Continent, id: RoadId, mut guide: Vec<[f64; 2]>, st: &Style) -> Road {
    let mut road = trace(id, &guide, st);
    for _ in 0..8 {
        let wet: Vec<[f64; 2]> = road
            .pts
            .iter()
            .step_by(10)
            .map(|q| q.pos)
            .filter(|&p| !dry(c, p))
            .collect();
        if wet.is_empty() {
            break;
        }
        let near = st.look * 1.5;
        let mut moved = false;
        for g in guide.iter_mut().skip(1).rev().skip(1) {
            if !wet.iter().any(|&w| dist(w, *g) < near) {
                continue;
            }
            // Towards the dry side: the mean of the directions that are dry 300 m out (further, out in the water).
            let (mut ax, mut ay, mut n) = (0.0, 0.0, 0);
            for out in [300.0, 800.0, 1600.0] {
                for a in 0..12 {
                    let t = a as f64 * std::f64::consts::TAU / 12.0;
                    if dry(c, [g[0] + t.cos() * out, g[1] + t.sin() * out]) {
                        ax += t.cos();
                        ay += t.sin();
                        n += 1;
                    }
                }
                if n > 0 {
                    break;
                }
            }
            if n > 0 && n < 12 {
                let l = ax.hypot(ay).max(1e-9);
                let q = [g[0] + ax / l * 200.0, g[1] + ay / l * 200.0];
                if dry(c, q) || !dry(c, *g) {
                    *g = q;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
        road = trace(id, &guide, st);
    }
    road
}

/// Highway `k` of the continent, city to city.
pub fn highway(c: &Continent, k: usize) -> Road {
    let h = &c.highways[k];
    let mut path = vec![c.cities[h.a].pos];
    path.extend(
        h.cells
            .iter()
            .map(|&(x, y)| [(x as f64 + 0.5) * CELL, (y as f64 + 0.5) * CELL]),
    );
    path.push(c.cities[h.b].pos);
    // The first and last cells hold the cities themselves: aim straight from the middle.
    if path.len() > 3 {
        path.remove(1);
        let l = path.len();
        path.remove(l - 2);
    }
    let seed = c.genome.seed ^ 0x416A ^ (k as u64).wrapping_mul(0x9E37_79B9);
    // The cells' middles lie on a grid, so a planned highway runs only square or at 45 degrees: move each middle a
    // little (keeping it on dry land), then average neighbours so the line takes any bearing.
    let l = path.len();
    for (n, p) in path
        .iter_mut()
        .enumerate()
        .take(l.saturating_sub(1))
        .skip(1)
    {
        let r = |salt: u64| crate::continent::roll(seed ^ salt, n as u64) * 2.0 - 1.0;
        let q = [p[0] + 0.3 * CELL * r(1), p[1] + 0.3 * CELL * r(2)];
        if matches!(c.ground_at(q[0], q[1]), Ground::Land(_)) {
            *p = q;
        }
    }
    for _ in 0..2 {
        let old = path.clone();
        for n in 1..l.saturating_sub(1) {
            let q = [
                (old[n - 1][0] + 2.0 * old[n][0] + old[n + 1][0]) / 4.0,
                (old[n - 1][1] + 2.0 * old[n][1] + old[n + 1][1]) / 4.0,
            ];
            if matches!(c.ground_at(q[0], q[1]), Ground::Land(_)) {
                path[n] = q;
            }
        }
    }
    trace_dry(
        c,
        RoadId::Highway(k as u32),
        guide(&path, &HIGHWAY, seed),
        &HIGHWAY,
    )
}

/// The point of `road` nearest `p`, and how far it is.
fn nearest_on(road: &Road, p: [f64; 2]) -> ([f64; 2], f64) {
    road.pts
        .iter()
        .map(|q| (q.pos, dist(q.pos, p)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((p, f64::MAX))
}

/// The lane of settlement `s`, joined exactly onto what it leads to (for a highway, the traced highway: give the
/// highways near it in `highways`). `None` where the settlement has no lane.
pub fn lane(c: &Continent, s: &Settlement, highways: &[&Road]) -> Option<Road> {
    let l = region::lane(c, s)?;
    let mut path = l.path;
    if l.to == Join::Highway {
        let cell_mid = *path.last()?;
        let (snap, d) = highways
            .iter()
            .map(|h| nearest_on(h, cell_mid))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        // Drop the plan's last stretch towards the cell's middle and aim for the highway itself.
        let clear = (d + 250.0).max(500.0);
        while path.len() > 2 && dist(path[path.len() - 1], cell_mid) < clear {
            path.pop();
        }
        path.push(snap);
    }
    // A settlement right by what it joins needs no lane of its own.
    if dist(path[0], *path.last()?) < 2.0 * LANE.look {
        return None;
    }
    let seed = c.genome.seed ^ 0x1A4E ^ ((s.site.0 as u64) << 32 | s.site.1 as u32 as u64);
    Some(trace_dry(
        c,
        RoadId::Lane(s.site.0, s.site.1),
        guide(&path, &LANE, seed),
        &LANE,
    ))
}

/// Whether `road` comes within `r` m of `p`.
fn passes(road: &Road, p: [f64; 2], r: f64) -> bool {
    road.pts
        .iter()
        .step_by(8)
        .any(|q| dist(q.pos, p) < r + 16.0)
}

/// Every road that comes within `r` m of `p` (m from the map's corner): highways first, then lanes.
pub fn roads_near(c: &Continent, p: [f64; 2], r: f64) -> Vec<Road> {
    // Highways that pass near, and those near enough that a lane in reach may join them.
    let wide = r + REACH + CELL;
    let mut highways: Vec<Road> = (0..c.highways.len())
        .filter(|&k| {
            c.highways[k]
                .cells
                .iter()
                .any(|&(x, y)| dist([(x as f64 + 0.5) * CELL, (y as f64 + 0.5) * CELL], p) < wide)
        })
        .map(|k| highway(c, k))
        .collect();
    let mut lanes: HashMap<(i32, i32), Road> = HashMap::new();
    {
        let refs: Vec<&Road> = highways.iter().collect();
        let reach = r + REACH;
        for s in region::settlements_in(c, p[0] - reach, p[1] - reach, p[0] + reach, p[1] + reach) {
            if let Some(l) = lane(c, &s, &refs) {
                if passes(&l, p, r) {
                    lanes.insert(s.site, l);
                }
            }
        }
    }
    highways.retain(|h| passes(h, p, r));
    let mut out = highways;
    let mut ls: Vec<Road> = lanes.into_values().collect();
    ls.sort_by_key(|l| l.id);
    out.extend(ls);
    out
}

/// Broken network rules for `roads`: samples a step apart, no corner tighter than the road's kind allows, no
/// stretch over water longer than a bridge (or, for a highway, a causeway), and every road starting and ending on what it joins.
pub fn rule_breaks(c: &Continent, roads: &[Road]) -> Vec<String> {
    let mut out = Vec::new();
    for road in roads {
        let st = match road.id {
            RoadId::Highway(_) => HIGHWAY,
            RoadId::Lane(..) => LANE,
        };
        let name = format!("{:?}", road.id);
        if road.pts.len() < 2 {
            out.push(format!("{name} has no length"));
            continue;
        }
        let n = road.pts.len();
        for (k, w) in road.pts.windows(2).enumerate() {
            let d = dist(w[0].pos, w[1].pos);
            // The last stretch is eased onto the end and may run a little long or short.
            let _ = k;
            if (d - STEP).abs() > STEP * 0.06 {
                out.push(format!("{name} has a {d:.2} m step at {:.0} m", w[0].s));
                break;
            }
        }
        // Corners: judged over 20 m, so one sample's rounding does not count.
        for w in road.pts.windows(11).step_by(5) {
            let h0 = w[0].dir[1].atan2(w[0].dir[0]);
            let h1 = w[10].dir[1].atan2(w[10].dir[0]);
            let k = wrap(h1 - h0).abs() / (10.0 * STEP);
            if k > 1.15 / st.radius {
                out.push(format!(
                    "{name} turns at {:.0} m radius at {:.0} m",
                    1.0 / k,
                    w[0].s
                ));
                break;
            }
        }
        // Water: the longest run of samples off dry land.
        let (mut run, mut worst) = (0.0f64, 0.0f64);
        for q in road.pts.iter().step_by(10) {
            if matches!(c.ground_at(q.pos[0], q.pos[1]), Ground::Land(_)) {
                run = 0.0;
            } else {
                run += 10.0 * STEP;
                worst = worst.max(run);
            }
        }
        // Highways may cross a strait on a causeway where the land gives them no other way; lanes only bridge.
        let most = match road.id {
            RoadId::Highway(_) => 3000.0,
            RoadId::Lane(..) => 600.0,
        };
        if worst > most {
            out.push(format!("{name} runs {worst:.0} m over water"));
        }
        if let RoadId::Highway(k) = road.id {
            let h = &c.highways[k as usize];
            if dist(road.pts[0].pos, c.cities[h.a].pos) > 1e-6
                || dist(road.pts[n - 1].pos, c.cities[h.b].pos) > 1e-6
            {
                out.push(format!("{name} does not run city to city"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roads_round_home_are_smooth_dry_and_joined() {
        for seed in [1, 3] {
            let c = Continent::new(seed);
            let h = region::home(&c);
            let roads = roads_near(&c, h, 8000.0);
            assert!(
                roads.iter().any(|r| matches!(r.id, RoadId::Highway(_))),
                "seed {seed}: no highway at home"
            );
            assert!(
                roads
                    .iter()
                    .filter(|r| matches!(r.id, RoadId::Lane(..)))
                    .count()
                    >= 3,
                "seed {seed}: too few lanes"
            );
            let breaks = rule_breaks(&c, &roads);
            assert!(breaks.is_empty(), "seed {seed}: {breaks:?}");
        }
    }

    #[test]
    fn a_road_is_the_same_however_it_is_reached() {
        let c = Continent::new(2);
        let h = region::home(&c);
        let a = roads_near(&c, h, 6000.0);
        let b = roads_near(&c, [h[0] + 3000.0, h[1] - 2000.0], 6000.0);
        for ra in &a {
            if let Some(rb) = b.iter().find(|r| r.id == ra.id) {
                assert_eq!(ra.pts, rb.pts, "{:?} differs", ra.id);
            }
        }
    }

    #[test]
    fn lanes_end_on_what_they_join() {
        let c = Continent::new(5);
        let h = region::home(&c);
        let roads = roads_near(&c, h, 8000.0);
        let all: Vec<Road> = (0..c.highways.len()).map(|k| highway(&c, k)).collect();
        let highways: Vec<&Road> = all.iter().collect();
        for r in roads.iter().filter(|r| matches!(r.id, RoadId::Lane(..))) {
            let RoadId::Lane(i, j) = r.id else {
                unreachable!()
            };
            let s = region::settlement(&c, i, j).unwrap();
            assert_eq!(r.pts[0].pos, s.pos);
            let end = r.pts.last().unwrap().pos;
            let l = region::lane(&c, &s).unwrap();
            match l.to {
                Join::Highway => {
                    // On a highway near here, if that highway is among those found.
                    let d = highways
                        .iter()
                        .map(|hw| nearest_on(hw, end).1)
                        .fold(f64::MAX, f64::min);
                    assert!(d < 1e-6, "{:?} ends {d} m off", r.id);
                }
                Join::City(k) => assert_eq!(end, c.cities[k].pos),
                Join::Settlement(site) => {
                    assert_eq!(end, region::settlement(&c, site.0, site.1).unwrap().pos)
                }
            }
        }
    }
}
