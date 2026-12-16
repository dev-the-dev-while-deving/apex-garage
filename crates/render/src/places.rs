//! Places along the endless road, drawn (see [`apex_spec::endless::Place`]): villages and small towns with their
//! people, roadside chai stalls and dhabas, filling stations, optional checkpoint gates, viewpoints with a railing
//! and a sign, and railway level crossings.
//!
//! Like the landmarks, everything is baked into the road chunk's mesh (no extra draw calls) and is scenery: the
//! physics does not know about it, so buildings and people stand clear of the asphalt, and the checkpoint banner
//! hangs high over it. The rails of a level crossing lie flush with the road.

use apex_spec::endless::{Biome, Endless, Feature, Place, RoadPoint, EDGE, ROAD_WIDTH, STEP};
use glam::{Quat, Vec3};

use crate::landmarks::{
    chai_stall, chalet, filling_station, hash, stone_hut, temple, unit, Kit, DARK, STONE, TIMBER,
    WHITE,
};
use crate::mesh::MeshData;

/// The road at `s` (between samples), if generated.
fn road_at(e: &Endless, s: f64) -> Option<RoadPoint> {
    e.at((s / STEP).round() * STEP)
}

/// A frame beside the road at `s`, `away` m out on `side` (or up to 10 m further, where the road bends towards
/// it): +y points away from the road, sitting on the lowest ground under a footprint `half` m across (so nothing
/// floats). `None` where the footprint would touch a road or the ground is far from the road's level.
fn beside<'a>(
    e: &Endless,
    m: &'a mut MeshData,
    s: f64,
    side: f64,
    away: f64,
    half: f64,
) -> Option<Kit<'a>> {
    let p = road_at(e, s)?;
    let left = [-p.dir[1] * side, p.dir[0] * side];
    let corners = [
        (-1.0, -1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (1.0, 1.0),
        (0.0, 0.0),
    ];
    // On the inside of a bend the road may curve towards the spot: step further out until it is clear.
    let (x, y) = [0.0, 5.0, 10.0].into_iter().find_map(|more| {
        let o = away + more;
        let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
        corners
            .iter()
            .all(|(i, j)| {
                e.distance_to_road(x + i * half, y + j * half, EDGE + 1.0)
                    .is_none()
            })
            .then_some((x, y))
    })?;
    let ground = corners
        .iter()
        .map(|(i, j)| e.height(x + i * half, y + j * half))
        .fold(f64::MAX, f64::min);
    if (ground - p.z).abs() > 5.0 {
        return None;
    }
    Some(Kit {
        m,
        origin: Vec3::new(x as f32, y as f32, ground as f32 - 0.25),
        yaw: Quat::from_rotation_z(left[1].atan2(left[0]) as f32 - std::f32::consts::FRAC_PI_2),
        cube: MeshData::unit_box(),
    })
}

/// Places whose spot (or, for villages, any part) lies in road chunk `pts`, baked into `m`.
pub fn places(e: &Endless, pts: &[RoadPoint], tunnels: &[(f64, f64)], m: &mut MeshData) {
    let (Some(a), Some(b)) = (pts.first(), pts.last()) else {
        return;
    };
    let (s0, s1) = (a.s, b.s);
    for p in e.places(s0 - 200.0, s1 + 200.0) {
        // Nothing is built inside a tunnel.
        if crate::tunnel::inside(tunnels, p.s, p.len / 2.0 + 20.0) {
            continue;
        }
        let h = hash(e.seed() ^ 0x91AC, (p.s * 10.0) as u64);
        match p.kind {
            Feature::Village => village(e, &p, s0, s1, h, m),
            _ if p.s < s0 || p.s >= s1 => {}
            Feature::Stall => stall(e, &p, h, m),
            Feature::Fuel => {
                if let Some(mut k) = beside(e, m, p.s, p.side, EDGE + 10.0, 7.0) {
                    apron(&mut k, 16.0, 10.0, 0.0);
                    filling_station(&mut k);
                }
            }
            Feature::Checkpoint => gate(e, &p, m),
            Feature::Viewpoint => viewpoint(e, &p, m),
            Feature::Crossing => crossing(e, &p, m),
            Feature::Hairpin => {}
        }
    }
}

/// A dark gravel or concrete pad for vehicles to pull onto, `w` along the road, `d` deep, `y` its middle's
/// distance from the frame origin away from the road.
fn apron(k: &mut Kit, w: f32, d: f32, y: f32) {
    k.block(
        [w, d, 0.3],
        [0.0, y - d * 0.5 + 1.0, 0.0],
        [0.38, 0.37, 0.36],
    );
}

/// A person: legs, a coloured top, a head. `pick` chooses the clothes.
fn person(k: &mut Kit, at: [f32; 2], pick: f32) {
    const TOPS: [[f32; 3]; 6] = [
        [0.85, 0.25, 0.30],
        [0.95, 0.70, 0.15],
        [0.20, 0.45, 0.75],
        [0.92, 0.92, 0.90],
        [0.35, 0.60, 0.30],
        [0.80, 0.40, 0.70],
    ];
    let top = TOPS[(pick * 6.0) as usize % 6];
    k.block([0.32, 0.22, 0.8], [at[0], at[1], 0.25], [0.22, 0.2, 0.25]);
    k.block([0.42, 0.26, 0.62], [at[0], at[1], 1.05], top);
    k.block([0.22, 0.22, 0.24], [at[0], at[1], 1.67], [0.55, 0.38, 0.28]);
}

/// A cow lying or standing by the road, white or brown.
pub(crate) fn cow(k: &mut Kit, at: [f32; 2], pick: f32) {
    let hide = if pick < 0.5 {
        [0.92, 0.90, 0.86]
    } else {
        [0.50, 0.33, 0.22]
    };
    k.block([1.9, 0.7, 0.75], [at[0], at[1], 0.65], hide);
    for (x, y) in [(-0.7, -0.25), (-0.7, 0.25), (0.7, -0.25), (0.7, 0.25)] {
        k.block([0.14, 0.14, 0.65], [at[0] + x, at[1] + y, 0.0], hide);
    }
    k.block([0.5, 0.4, 0.45], [at[0] + 1.1, at[1], 1.05], hide);
    k.block(
        [0.06, 0.5, 0.06],
        [at[0] + 1.2, at[1], 1.5],
        [0.85, 0.8, 0.7],
    );
}

/// A house in the style of the land: bright flat-roofed houses on the ghats, gabled cottages in the meadows and
/// forests, adobe in the desert and canyons, chalets in the alpine valleys, stone huts on the passes.
fn house(k: &mut Kit, biome: Biome, r: f32, r2: f32) {
    let w = 6.0 + r * 3.0;
    let d = 5.0 + r2 * 1.5;
    match biome {
        Biome::Ghat => {
            const WALLS: [[f32; 3]; 5] = [
                [0.92, 0.55, 0.62],
                [0.45, 0.70, 0.88],
                [0.95, 0.82, 0.30],
                [0.62, 0.85, 0.45],
                [0.94, 0.93, 0.88],
            ];
            let wall = WALLS[(r2 * 5.0) as usize % 5];
            let floors = if r > 0.6 { 2.0 } else { 1.0 };
            k.block([w, d, 3.0 * floors], [0.0, 0.0, 0.0], wall);
            k.block([w + 0.3, d + 0.3, 0.5], [0.0, 0.0, 3.0 * floors], WHITE);
            k.block(
                [1.1, 0.15, 2.1],
                [-w * 0.2, -d * 0.5, 0.0],
                [0.20, 0.35, 0.55],
            );
            // A shop awning on the road side.
            k.block(
                [w * 0.7, 1.8, 0.1],
                [w * 0.1, -d * 0.5 - 0.9, 2.5],
                [0.85, 0.2, 0.15],
            );
        }
        Biome::Desert | Biome::Canyon => {
            let wall = [0.82, 0.62, 0.42];
            k.block([w, d, 3.2], [0.0, 0.0, 0.0], wall);
            k.block([w * 0.5, d * 0.6, 1.4], [w * 0.2, 0.5, 3.2], wall);
            k.block([1.0, 0.15, 2.0], [-w * 0.25, -d * 0.5, 0.0], DARK);
            for x in [-w * 0.45, w * 0.45] {
                k.block([0.25, 0.25, 0.25], [x, -d * 0.5, 2.6], TIMBER);
            }
        }
        Biome::Alpine => chalet(k),
        Biome::Pass => stone_hut(k),
        _ => {
            let walls = if r2 < 0.5 { WHITE } else { [0.85, 0.78, 0.62] };
            k.block([w, d, 3.2], [0.0, 0.0, 0.0], walls);
            let roof = if r < 0.5 {
                [0.62, 0.22, 0.16]
            } else {
                [0.30, 0.28, 0.30]
            };
            k.spire(4, [w + 0.6, d + 0.8], 2.6, [0.0, 0.0, 3.2], roof);
            k.block([1.0, 0.15, 2.0], [0.0, -d * 0.5, 0.0], TIMBER);
            k.block([0.7, 0.7, 2.0], [w * 0.3, 0.5, 4.4], STONE);
        }
    }
}

/// The part of a village in this chunk: houses on both sides every 20 m or so, people at their doors, a temple or
/// a well, a cow or two, and a gateway sign at each end.
fn village(e: &Endless, p: &Place, s0: f64, s1: f64, h: u64, m: &mut MeshData) {
    let start = p.s - p.len / 2.0;
    let biome = road_at(e, p.s).map_or(Biome::Meadow, |q| e.biome(q.pos[0], q.pos[1]));
    let mut i = 0u64;
    let mut s = start;
    while s <= start + p.len {
        if s >= s0 && s < s1 {
            let r = unit(h, i * 7);
            let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 } * p.side;
            let away = EDGE + 9.0 + r as f64 * 4.0;
            if let Some(mut k) = beside(e, m, s, side, away, 5.0) {
                if i == 5 && biome == Biome::Ghat {
                    temple(&mut k);
                } else {
                    house(&mut k, biome, r, unit(h, i * 7 + 1));
                }
                // People at the door, towards the road.
                for j in 0..(unit(h, i * 7 + 2) * 3.0) as u64 {
                    let x = -3.0 + j as f32 * 2.2 + unit(h, i * 7 + 3 + j);
                    person(
                        &mut k,
                        [x, -4.6 - unit(h, i * 7 + 4 + j) * 1.5],
                        unit(h, i * 7 + 5 + j),
                    );
                }
            }
            if i % 4 == 2 {
                if let Some(mut k) = beside(e, m, s + 8.0, -side, EDGE + 4.0, 2.0) {
                    cow(&mut k, [0.0, 0.0], unit(h, i * 7 + 6));
                }
            }
        }
        // Gateway signs at the ends.
        if (s == start || s + 20.0 > start + p.len) && s >= s0 && s < s1 {
            if let Some(mut k) = beside(e, m, s, -p.side, EDGE + 2.2, 0.6) {
                k.block([0.12, 0.12, 2.4], [-0.9, 0.0, 0.0], DARK);
                k.block([0.12, 0.12, 2.4], [0.9, 0.0, 0.0], DARK);
                k.block([2.2, 0.1, 0.8], [0.0, -0.05, 2.0], [0.95, 0.80, 0.16]);
            }
        }
        s += 20.0;
        i += 1;
    }
}

/// A chai stall on ghats and passes, a dhaba (a long low roadside eatery with charpai cots out front) elsewhere,
/// with a pull-in apron and a few people.
fn stall(e: &Endless, p: &Place, h: u64, m: &mut MeshData) {
    let biome = road_at(e, p.s).map_or(Biome::Meadow, |q| e.biome(q.pos[0], q.pos[1]));
    let Some(mut k) = beside(e, m, p.s, p.side, EDGE + 8.0, 6.0) else {
        return;
    };
    apron(&mut k, 18.0, 6.5, -1.0);
    if matches!(biome, Biome::Ghat | Biome::Pass) {
        chai_stall(&mut k);
    } else {
        // Dhaba: building, tin roof, sign, cots.
        k.block([10.0, 4.5, 3.0], [0.0, 2.5, 0.0], [0.90, 0.80, 0.55]);
        k.block([10.6, 6.5, 0.15], [0.0, 1.5, 3.0], [0.55, 0.57, 0.60]);
        for x in [-5.0, 5.0] {
            k.block([0.15, 0.15, 3.0], [x, -1.6, 0.0], TIMBER);
        }
        k.block([4.0, 0.15, 1.0], [0.0, -1.8, 3.2], [0.85, 0.20, 0.15]);
        for x in [-3.5, 0.0, 3.5] {
            k.block([1.9, 0.9, 0.5], [x, -3.6, 0.0], [0.70, 0.55, 0.30]);
        }
        k.block([0.8, 0.8, 1.6], [4.6, 1.0, 0.0], [0.30, 0.30, 0.32]);
    }
    for j in 0..3 {
        person(
            &mut k,
            [-2.5 + j as f32 * 2.0, -3.2 - unit(h, j)],
            unit(h, 10 + j),
        );
    }
}

/// A checkpoint gate: two posts beyond the verges and a chequered banner high across the road.
fn gate(e: &Endless, p: &Place, m: &mut MeshData) {
    let Some(q) = road_at(e, p.s) else {
        return;
    };
    let mut k = Kit {
        m,
        origin: Vec3::new(q.pos[0] as f32, q.pos[1] as f32, q.z as f32),
        yaw: Quat::from_rotation_z(q.dir[1].atan2(q.dir[0]) as f32),
        cube: MeshData::unit_box(),
    };
    let o = (EDGE + 1.4) as f32;
    for y in [-o, o] {
        k.block([0.4, 0.4, 6.4], [0.0, y, -1.0], [0.85, 0.2, 0.15]);
    }
    let n = 14;
    for i in 0..n {
        let y = -o + (i as f32 + 0.5) * (2.0 * o / n as f32);
        let col = if i % 2 == 0 { WHITE } else { DARK };
        k.block([0.15, 2.0 * o / n as f32, 0.5], [0.0, y, 5.0], col);
        let col = if i % 2 == 0 { DARK } else { WHITE };
        k.block([0.15, 2.0 * o / n as f32, 0.5], [0.0, y, 5.5], col);
    }
}

/// A viewpoint: a lay-by on the drop side, a railing along it, a sign board and a bench.
fn viewpoint(e: &Endless, p: &Place, m: &mut MeshData) {
    let Some(q) = road_at(e, p.s) else {
        return;
    };
    let left = [-q.dir[1] * p.side, q.dir[0] * p.side];
    let mut k = Kit {
        m,
        origin: Vec3::new(
            (q.pos[0] + left[0] * (EDGE + 0.5)) as f32,
            (q.pos[1] + left[1] * (EDGE + 0.5)) as f32,
            q.z as f32 - 0.28,
        ),
        yaw: Quat::from_rotation_z(left[1].atan2(left[0]) as f32 - std::f32::consts::FRAC_PI_2),
        cube: MeshData::unit_box(),
    };
    // The lay-by pad, level with the road, and the railing at its far edge.
    k.block([24.0, 5.0, 0.3], [0.0, 2.5, 0.0], [0.33, 0.33, 0.35]);
    for i in 0..9 {
        k.block([0.12, 0.12, 1.1], [-12.0 + i as f32 * 3.0, 5.0, 0.3], WHITE);
    }
    k.block([24.0, 0.1, 0.1], [0.0, 5.0, 1.3], WHITE);
    k.block([24.0, 0.1, 0.1], [0.0, 5.0, 0.8], WHITE);
    // A sign: a brown board on two posts at one end, a bench at the other.
    for x in [10.0, 12.0] {
        k.block([0.12, 0.12, 2.4], [x, 4.0, 0.3], DARK);
    }
    k.block([2.4, 0.1, 1.0], [11.0, 3.95, 2.1], [0.45, 0.28, 0.14]);
    k.block([1.4, 0.08, 0.3], [11.0, 3.88, 2.4], WHITE);
    k.block([2.0, 0.5, 0.45], [-8.0, 4.0, 0.3], TIMBER);
}

/// A level crossing: two rails on sleepers running across the road and out into the land, a white X sign and a
/// raised barrier boom on each side.
fn crossing(e: &Endless, p: &Place, m: &mut MeshData) {
    let Some(q) = road_at(e, p.s) else {
        return;
    };
    let across = Vec3::new(-q.dir[1] as f32, q.dir[0] as f32, 0.0);
    let along = Vec3::new(q.dir[0] as f32, q.dir[1] as f32, 0.0);
    let centre = Vec3::new(q.pos[0] as f32, q.pos[1] as f32, 0.0);
    let ground = |v: Vec3| e.height(v.x as f64, v.y as f64) as f32;
    let yaw = Quat::from_rotation_z(across.y.atan2(across.x));
    let rail = [0.55, 0.52, 0.50];
    let half_road = (ROAD_WIDTH / 2.0) as f32;
    // Sleepers and rails every 1.2 m out to 60 m each way, flush on the road.
    for i in -50..=50 {
        let t = i as f32 * 1.2;
        let at = centre + across * t;
        let on_road = t.abs() <= half_road + 1.5;
        let z = if on_road {
            q.z as f32 + 0.0
        } else {
            ground(at)
        };
        if !on_road {
            m.push_box(Vec3::new(0.5, 2.6, 0.12), yaw, at.with_z(z + 0.02), TIMBER);
        }
        for g in [-0.72f32, 0.72] {
            let r = at + along * g;
            // On the road the rails lie flush with it where they are (it climbs or falls under them).
            let (h, lift, z) = if on_road {
                (0.04, 0.0, ground(r))
            } else {
                (0.14, 0.12, z)
            };
            m.push_box(Vec3::new(1.25, 0.1, h), yaw, r.with_z(z + lift), rail);
        }
    }
    // Signs and barrier booms (raised) on both sides.
    for s in [-1.0f32, 1.0] {
        let base = centre + across * (s * ((EDGE as f32) + 2.0)) - along * (s * 4.0);
        let z = ground(base);
        m.push_box(
            Vec3::new(0.15, 0.15, 3.0),
            Quat::IDENTITY,
            base.with_z(z + 1.5),
            WHITE,
        );
        for a in [0.6f32, -0.6] {
            m.push_box(
                Vec3::new(0.08, 1.4, 0.2),
                Quat::from_rotation_z(across.y.atan2(across.x)) * Quat::from_rotation_x(a),
                base.with_z(z + 2.7) + along * 0.1,
                [0.85, 0.15, 0.12],
            );
        }
        let boom = base + along * (s * 1.5);
        m.push_box(
            Vec3::new(0.5, 0.5, 1.2),
            Quat::IDENTITY,
            boom.with_z(z + 0.6),
            STONE,
        );
        m.push_box(
            Vec3::new(0.15, 0.15, 5.0),
            Quat::IDENTITY,
            boom.with_z(z + 3.7),
            [0.92, 0.25, 0.2],
        );
    }
}

/// The colour of a region's sign panel at a fork, lit from within.
pub fn region_colour(b: Biome) -> [f32; 3] {
    match b {
        Biome::Meadow => [0.55, 0.95, 0.45],
        Biome::Forest => [0.25, 0.8, 0.4],
        Biome::Desert => [1.0, 0.78, 0.4],
        Biome::Alpine => [0.5, 0.8, 1.0],
        Biome::Ghat => [0.3, 1.0, 0.6],
        Biome::Pass => [0.92, 0.95, 1.0],
        Biome::Canyon => [1.0, 0.45, 0.25],
        Biome::Dunes => [1.0, 0.7, 0.35],
        Biome::SaltFlat => [0.9, 0.95, 1.0],
        Biome::Volcanic => [1.0, 0.3, 0.1],
        Biome::Tundra => [0.6, 0.85, 1.0],
        Biome::Marsh => [0.45, 0.9, 0.75],
        Biome::Vineyard => [0.85, 0.4, 0.75],
        Biome::City => [1.0, 0.35, 0.9],
    }
}

/// How far before a junction's split its sign gantry stands, m.
const GANTRY_BEFORE: f64 = 140.0;

/// A junction's sign gantry across the road: posts and a beam (lit mesh), and two glowing panels in the colours of the
/// regions on offer, the left one over the left lane with an arrow up and left, the right one likewise (glow mesh).
pub fn fork_gantry(e: &Endless, pts: &[RoadPoint], lit: &mut MeshData, glow: &mut MeshData) {
    let (Some(a), Some(b)) = (pts.first(), pts.last()) else {
        return;
    };
    // The gantry stands a little before the split, so both lanes are still side by side under it.
    let Some(f) = e
        .spurs()
        .map(|sp| sp.1)
        .find(|j| j.s - GANTRY_BEFORE >= a.s && j.s - GANTRY_BEFORE <= b.s)
    else {
        return;
    };
    let Some(q) = pts.iter().min_by(|p, r| {
        (p.s - (f.s - GANTRY_BEFORE))
            .abs()
            .total_cmp(&(r.s - (f.s - GANTRY_BEFORE)).abs())
    }) else {
        return;
    };
    let origin = Vec3::new(q.pos[0] as f32, q.pos[1] as f32, q.z as f32);
    let yaw = Quat::from_rotation_z(q.dir[1].atan2(q.dir[0]) as f32);
    let o = (EDGE + 1.2) as f32;
    let mut k = Kit {
        m: lit,
        origin,
        yaw,
        cube: MeshData::unit_box(),
    };
    for y in [-o, o] {
        k.block([0.45, 0.45, 7.2], [0.0, y, -1.0], DARK);
    }
    k.block([0.6, 2.0 * o + 0.4, 0.5], [0.0, 0.0, 6.2], DARK);
    let mut g = Kit {
        m: glow,
        origin,
        yaw,
        cube: MeshData::unit_box(),
    };
    let half = (ROAD_WIDTH / 4.0) as f32;
    for (side, b) in [(1.0f32, f.left), (-1.0, f.right)] {
        let c = region_colour(b);
        let dim = [c[0] * 0.35, c[1] * 0.35, c[2] * 0.35];
        let y = side * half;
        g.block([0.2, 3.6, 2.2], [-0.4, y, 4.0], dim);
        // The arrow: a shaft and a head pointing up, over its lane.
        g.block([0.12, 0.35, 1.0], [-0.55, y, 3.9], c);
        g.spire(4, [0.12, 1.1], 0.7, [-0.55, y, 4.9], c);
    }
}
