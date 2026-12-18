//! Landmarks along the endless road, so a long drive has things to spot: farms and barns in the meadows, cabins in
//! the forest, water towers in the desert, chalets in the alpine valleys, temples and chai stalls on the ghats (with
//! the yellow-topped kilometre stones of Indian roads), prayer flags strung across the mountain passes, and old
//! filling stations in the canyons.
//!
//! Everything is placed from the seed and the road chunk, so the same road always has the same landmarks, and baked
//! into the chunk's mesh (no extra draw calls). They are scenery: the physics does not know about them, so they are
//! kept well clear of the road (prayer-flag poles stand beyond the verges, the flags hang high over the road).

use apex_spec::endless::{Biome, Endless, RoadPoint, EDGE, STEP};
use glam::{Mat4, Quat, Vec3};

use crate::mesh::MeshData;
use crate::props::Prop;

/// Shorthand for building a landmark in its own frame: x along the road, y away from it, z up, origin on the ground.
pub(crate) struct Kit<'a> {
    pub m: &'a mut MeshData,
    pub origin: Vec3,
    pub yaw: Quat,
    pub cube: MeshData,
}

impl Kit<'_> {
    fn add(&mut self, mesh: &MeshData, scale: Vec3, at: Vec3, spin: f32, col: [f32; 3]) {
        let t = Mat4::from_scale_rotation_translation(
            scale,
            self.yaw * Quat::from_rotation_z(spin),
            self.origin + self.yaw * at,
        );
        let start = self.m.vertices.len();
        self.m.append(mesh, t);
        for v in &mut self.m.vertices[start..] {
            v.color = [
                v.color[0] * col[0],
                v.color[1] * col[1],
                v.color[2] * col[2],
            ];
        }
    }

    /// A baked prop standing at `at` (in the landmark's frame), turned by `spin`, scaled by `scale`.
    pub fn prop(&mut self, prop: Prop, at: [f32; 3], spin: f32, scale: f32) {
        self.add(
            prop.mesh(),
            Vec3::splat(scale),
            Vec3::from(at),
            spin,
            [1.0; 3],
        );
    }

    /// A box scaled by `scale`, centred at `at` and turned by `rot` (in the landmark's frame).
    pub fn piece(&mut self, scale: Vec3, at: Vec3, rot: Quat, col: [f32; 3]) {
        let t = Mat4::from_scale_rotation_translation(
            scale,
            self.yaw * rot,
            self.origin + self.yaw * at,
        );
        let start = self.m.vertices.len();
        self.m.append(&self.cube, t);
        for v in &mut self.m.vertices[start..] {
            v.color = [
                v.color[0] * col[0],
                v.color[1] * col[1],
                v.color[2] * col[2],
            ];
        }
    }

    /// A box of `size` whose base centre is at `at`.
    pub fn block(&mut self, size: [f32; 3], at: [f32; 3], col: [f32; 3]) {
        let cube = std::mem::take(&mut self.cube);
        let s = Vec3::from(size);
        self.add(&cube, s, Vec3::from(at) + Vec3::Z * s.z * 0.5, 0.0, col);
        self.cube = cube;
    }

    /// A cone or pyramid (`sides` 4) of base `width` and `height`, base centre at `at`.
    pub fn spire(&mut self, sides: u32, width: [f32; 2], height: f32, at: [f32; 3], col: [f32; 3]) {
        let cone = MeshData::cone(sides);
        let spin = if sides == 4 {
            std::f32::consts::FRAC_PI_4
        } else {
            0.0
        };
        let k = std::f32::consts::SQRT_2;
        let (wx, wy) = if sides == 4 {
            (width[0] * k, width[1] * k)
        } else {
            (width[0], width[1])
        };
        self.add(&cone, Vec3::new(wx, wy, height), Vec3::from(at), spin, col);
    }
}

pub(crate) use apex_spec::tunnel::{hash, unit};

pub(crate) const WHITE: [f32; 3] = [0.92, 0.90, 0.85];
pub(crate) const TIMBER: [f32; 3] = [0.45, 0.30, 0.18];
pub(crate) const DARK: [f32; 3] = [0.22, 0.20, 0.20];
pub(crate) const STONE: [f32; 3] = [0.55, 0.53, 0.50];

/// Landmarks for road chunk `k` (its samples `pts`), baked into `m`.
pub fn landmarks(e: &Endless, k: u64, pts: &[RoadPoint], m: &mut MeshData, glow: &mut MeshData) {
    if pts.len() < 3 || k == 0 {
        return;
    }
    milestones(e, pts, m);
    let tops = poles(e, pts, m);
    crate::roadside::roadside(e, k, pts, &tops, m);
    let h = hash(e.seed() ^ 0x1A4D, k);
    let mid = pts[pts.len() / 2];
    let biome = e.biome(mid.pos[0], mid.pos[1]);
    // The city builds its own streets.
    if biome == Biome::City {
        return;
    }
    // About half the chunks have something: a hamlet, the land's own landmark, a wind farm or a mast, or (on
    // the passes) prayer flags.
    if unit(h, 0) > 0.5 {
        return;
    }
    if biome == Biome::Pass && unit(h, 1) < 0.4 {
        prayer_flags(e, &mid, m);
        return;
    }
    let roll = unit(h, 4);
    if roll < 0.45 {
        crate::kit::hamlet(e, &mid, h, m, glow);
        return;
    }
    if roll < 0.62 {
        crate::kit::tall_things(e, &mid, h, m, glow);
        return;
    }
    let side = if h & 1 == 0 { 1.0 } else { -1.0 };
    let away = 18.0 + 8.0 * unit(h, 2) as f64;
    let left = [-mid.dir[1] * side, mid.dir[0] * side];
    let (x, y) = (mid.pos[0] + left[0] * away, mid.pos[1] + left[1] * away);
    // Keep the whole footprint clear of the road (it may curve back towards the spot).
    let clear = (-1..=1)
        .flat_map(|i| (-1..=1).map(move |j| (i as f64 * 6.0, j as f64 * 6.0)))
        .all(|(dx, dy)| e.distance_to_road(x + dx, y + dy, EDGE + 4.0).is_none());
    if !clear {
        return;
    }
    // Sit on the lowest corner, so no corner floats.
    let ground = (-1..=1)
        .flat_map(|i| (-1..=1).map(move |j| (i as f64 * 5.0, j as f64 * 5.0)))
        .map(|(dx, dy)| e.height(x + dx, y + dy))
        .fold(f64::MAX, f64::min);
    // Only on ground near the road's level: nothing perched up a slope or sunk in a hollow.
    if (ground - mid.z).abs() > 4.0 {
        return;
    }
    // Face the road: the frame's +y points away from it.
    let yaw = Quat::from_rotation_z((left[1]).atan2(left[0]) as f32 - std::f32::consts::FRAC_PI_2);
    let mut kit = Kit {
        m,
        origin: Vec3::new(x as f32, y as f32, ground as f32 - 0.3),
        yaw,
        cube: MeshData::unit_box(),
    };
    let pick = unit(h, 3);
    match biome {
        Biome::Meadow => barn(&mut kit, pick),
        Biome::Forest => cabin(&mut kit),
        Biome::Desert => water_tower(&mut kit),
        Biome::Alpine => chalet(&mut kit),
        Biome::Ghat if pick < 0.5 => temple(&mut kit),
        Biome::Ghat => chai_stall(&mut kit),
        Biome::Pass => stone_hut(&mut kit),
        Biome::Canyon => filling_station(&mut kit),
        Biome::Dunes => wrecked_bus(&mut kit, pick),
        Biome::SaltFlat => timing_hut(&mut kit),
        Biome::Volcanic => observatory(&mut kit),
        Biome::Tundra => research_station(&mut kit),
        Biome::Marsh => cabin(&mut kit),
        Biome::Vineyard => chalet(&mut kit),
        Biome::City => {}
    }
}

/// Kilometre stones on the ghats: white, with a rounded yellow top, every kilometre on the left verge.
/// Telegraph poles along country roads, one side, every 40 m or so; none in cities, on bridges or in cuttings.
/// Returns each pole's place along the road, the top of it (where the wires hang) and the way across the road.
fn poles(e: &Endless, pts: &[RoadPoint], m: &mut MeshData) -> Vec<(f64, Vec3, Vec3)> {
    const EVERY: f64 = 40.0;
    let mut tops = Vec::new();
    let tall = Prop::Pole.size().z - 0.5;
    let side = if e.seed() & 8 == 0 { 1.0 } else { -1.0 };
    for p in &pts[..pts.len() - 1] {
        if (p.s / EVERY).fract() * EVERY >= STEP {
            continue;
        }
        if e.biome(p.pos[0], p.pos[1]) == Biome::City {
            continue;
        }
        let left = [-p.dir[1] * side, p.dir[0] * side];
        let o = EDGE + 3.5;
        let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
        if e.water(x, y).is_some() || e.distance_to_road(x, y, EDGE + 1.5).is_some() {
            continue;
        }
        let ground = e.height(x, y);
        if (ground - p.z).abs() > 2.5 {
            continue;
        }
        Prop::Pole.put(
            m,
            Vec3::new(x as f32, y as f32, ground as f32 - 0.2),
            p.dir[1].atan2(p.dir[0]) as f32,
            1.0,
            [0.8; 3],
        );
        tops.push((
            p.s,
            Vec3::new(x as f32, y as f32, ground as f32 - 0.2 + tall),
            Vec3::new(left[0] as f32, left[1] as f32, 0.0),
        ));
    }
    tops
}

fn milestones(e: &Endless, pts: &[RoadPoint], m: &mut MeshData) {
    for p in &pts[..pts.len() - 1] {
        let at_km = (p.s / 1000.0).fract() * 1000.0 < STEP * 0.5;
        if !at_km || p.s < 1.0 || e.biome(p.pos[0], p.pos[1]) != Biome::Ghat {
            continue;
        }
        let left = [-p.dir[1], p.dir[0]];
        let o = EDGE + 1.6;
        let mut kit = Kit {
            m: &mut *m,
            origin: Vec3::new(
                (p.pos[0] + left[0] * o) as f32,
                (p.pos[1] + left[1] * o) as f32,
                e.height(p.pos[0] + left[0] * o, p.pos[1] + left[1] * o) as f32 - 0.1,
            ),
            yaw: Quat::from_rotation_z(p.dir[1].atan2(p.dir[0]) as f32),
            cube: MeshData::unit_box(),
        };
        kit.block([0.25, 0.55, 0.6], [0.0, 0.0, 0.0], WHITE);
        kit.block([0.25, 0.55, 0.25], [0.0, 0.0, 0.6], [0.95, 0.78, 0.12]);
    }
}

fn barn(k: &mut Kit, pick: f32) {
    k.prop(Prop::Barn, [0.0, 1.0, 0.0], 0.0, 1.0);
    // Hay bales, a grain silo or a wind pump beside it.
    if pick < 0.35 {
        for i in 0..3 {
            k.block(
                [1.4, 1.4, 1.2],
                [-8.0 + i as f32 * 1.6, -3.5, 0.0],
                [0.86, 0.74, 0.38],
            );
        }
    } else if pick < 0.75 {
        k.prop(Prop::Silo, [9.5, 2.0, 0.0], pick * 9.0, 1.0);
    } else {
        k.prop(Prop::Windmill, [9.5, 3.0, 0.0], pick * 9.0, 1.0);
    }
}

fn cabin(k: &mut Kit) {
    k.block([7.0, 5.0, 3.2], [0.0, 0.0, 0.0], TIMBER);
    k.spire(4, [7.6, 5.8], 2.4, [0.0, 0.0, 3.2], [0.25, 0.28, 0.22]);
    k.block([0.8, 0.8, 6.0], [2.5, 1.5, 0.0], STONE);
    k.block([1.4, 0.2, 2.2], [-1.5, -2.5, 0.0], DARK);
    k.block([3.0, 1.2, 0.8], [-4.8, -1.8, 0.0], [0.38, 0.26, 0.16]);
}

fn water_tower(k: &mut Kit) {
    k.prop(Prop::WaterTower, [0.0, 2.0, 0.0], 0.0, 1.2);
    k.prop(Prop::WoodenHouse, [-7.0, 0.0, 0.0], 0.0, 1.0);
}

/// A bus abandoned in the sand, half buried and tilted, its paint sun-bleached.
fn wrecked_bus(k: &mut Kit, pick: f32) {
    let paint = if pick < 0.5 {
        [0.62, 0.66, 0.58]
    } else {
        [0.78, 0.55, 0.30]
    };
    k.block([11.0, 2.6, 2.2], [0.0, 0.0, -0.4], paint);
    k.block([11.2, 2.7, 0.25], [0.0, 0.0, 1.8], [0.55, 0.45, 0.35]);
    for x in [-4.0, -2.0, 0.0, 2.0, 4.0] {
        k.block([1.4, 2.8, 0.7], [x, 0.0, 0.8], DARK);
    }
    k.block([3.0, 2.2, 1.0], [7.5, 1.0, 0.0], [0.86, 0.70, 0.46]);
}

/// A speed-record timing hut on the salt: a white cabin, a tall flag mast and a row of distance boards.
fn timing_hut(k: &mut Kit) {
    k.block([5.0, 3.6, 2.6], [0.0, 0.0, 0.0], WHITE);
    k.block([5.6, 4.2, 0.3], [0.0, 0.0, 2.6], [0.75, 0.15, 0.12]);
    k.block([2.2, 0.15, 0.9], [0.0, -1.85, 1.2], DARK);
    k.block([0.18, 0.18, 9.0], [3.6, 0.0, 0.0], [0.7, 0.7, 0.72]);
    k.block([1.8, 0.05, 1.1], [4.5, 0.0, 7.8], [0.95, 0.8, 0.1]);
    for i in 0..4 {
        k.block([0.2, 0.2, 1.6], [-6.0 - i as f32 * 4.0, -1.0, 0.0], DARK);
        k.block([1.6, 0.12, 0.9], [-6.0 - i as f32 * 4.0, -1.0, 1.6], WHITE);
    }
}

/// A volcano observatory: a squat concrete block under a silver dome, a seismograph mast beside it.
fn observatory(k: &mut Kit) {
    k.block([6.0, 6.0, 3.0], [0.0, 0.0, 0.0], [0.55, 0.55, 0.56]);
    k.spire(10, [5.4, 5.4], 2.6, [0.0, 0.0, 3.0], [0.78, 0.80, 0.84]);
    k.block([0.8, 0.2, 1.6], [0.0, -3.05, 0.0], DARK);
    k.block([0.25, 0.25, 11.0], [4.5, 1.5, 0.0], [0.6, 0.6, 0.62]);
    k.block([0.6, 0.6, 0.4], [4.5, 1.5, 11.0], [0.9, 0.2, 0.1]);
}

/// A polar research station: a red box on stilts, a radio mast, a fuel tank.
fn research_station(k: &mut Kit) {
    for (x, y) in [(-3.0, -1.8), (3.0, -1.8), (-3.0, 1.8), (3.0, 1.8)] {
        k.block([0.3, 0.3, 1.6], [x, y, 0.0], DARK);
    }
    k.block([8.0, 4.4, 2.8], [0.0, 0.0, 1.6], [0.78, 0.16, 0.12]);
    k.block([8.2, 4.6, 0.25], [0.0, 0.0, 4.4], WHITE);
    for x in [-2.4, 0.0, 2.4] {
        k.block([1.0, 0.15, 0.8], [x, -2.25, 2.6], [0.85, 0.8, 0.5]);
    }
    k.block([0.2, 0.2, 13.0], [-6.0, 2.0, 0.0], [0.7, 0.7, 0.7]);
    k.block([3.0, 2.0, 2.0], [7.0, 2.5, 0.0], [0.82, 0.82, 0.78]);
}

pub(crate) fn chalet(k: &mut Kit) {
    k.block([8.0, 6.0, 2.6], [0.0, 0.0, 0.0], WHITE);
    k.block([8.0, 6.0, 2.4], [0.0, 0.0, 2.6], TIMBER);
    k.block([8.8, 0.8, 0.25], [0.0, -3.3, 2.6], [0.35, 0.22, 0.14]);
    k.spire(4, [9.2, 7.4], 3.6, [0.0, 0.0, 5.0], [0.30, 0.18, 0.12]);
    for x in [-2.5, 0.0, 2.5] {
        k.block([1.0, 0.15, 1.0], [x, -3.0, 1.0], [0.25, 0.35, 0.50]);
    }
}

/// A small hill temple: a white stepped plinth, a saffron spire with a flag, a bell arch at the steps.
pub(crate) fn temple(k: &mut Kit) {
    let saffron = [0.93, 0.52, 0.14];
    k.block([8.0, 8.0, 1.0], [0.0, 0.0, 0.0], WHITE);
    k.block([6.0, 6.0, 1.0], [0.0, 0.0, 1.0], WHITE);
    k.block([4.2, 4.2, 3.4], [0.0, 0.5, 2.0], [0.90, 0.84, 0.72]);
    k.block([1.4, 0.2, 2.2], [0.0, -1.62, 2.0], DARK);
    k.spire(8, [4.0, 4.0], 6.5, [0.0, 0.5, 5.4], saffron);
    k.block([0.08, 0.08, 2.4], [0.0, 0.5, 11.6], DARK);
    k.block([1.2, 0.05, 0.7], [0.6, 0.5, 13.3], [0.96, 0.45, 0.10]);
    // Bell arch at the foot of the steps.
    for x in [-1.4, 1.4] {
        k.block([0.3, 0.3, 3.0], [x, -5.0, 0.0], [0.80, 0.22, 0.16]);
    }
    k.block([3.2, 0.4, 0.4], [0.0, -5.0, 3.0], [0.80, 0.22, 0.16]);
    k.block([0.4, 0.4, 0.5], [0.0, -5.0, 2.4], [0.80, 0.66, 0.20]);
}

/// A roadside chai stall: a hut with a blue tarpaulin awning, a bench, a kettle on the counter and a sign.
pub(crate) fn chai_stall(k: &mut Kit) {
    let blue = [0.18, 0.38, 0.72];
    k.block([4.0, 3.0, 2.4], [0.0, 1.0, 0.0], [0.70, 0.52, 0.30]);
    for x in [-1.9, 1.9] {
        k.block([0.12, 0.12, 2.6], [x, -2.4, 0.0], TIMBER);
    }
    k.block([4.4, 3.0, 0.12], [0.0, -1.0, 2.6], blue);
    k.block([3.2, 0.8, 1.0], [0.0, -0.8, 0.0], [0.55, 0.40, 0.25]);
    k.block([0.35, 0.35, 0.4], [0.8, -0.8, 1.0], [0.70, 0.70, 0.72]);
    k.block([2.6, 0.5, 0.45], [0.0, -3.4, 0.0], TIMBER);
    k.block([2.6, 0.12, 0.9], [0.0, -0.45, 2.75], [0.95, 0.80, 0.16]);
}

pub(crate) fn stone_hut(k: &mut Kit) {
    k.block([5.5, 4.5, 2.4], [0.0, 0.0, 0.0], STONE);
    k.block([6.0, 5.0, 0.4], [0.0, 0.0, 2.4], [0.35, 0.33, 0.32]);
    k.block([1.0, 0.2, 1.8], [1.2, -2.25, 0.0], DARK);
    // A cairn.
    for (i, s) in [1.6f32, 1.2, 0.8, 0.5].iter().enumerate() {
        k.block(
            [*s, *s, 0.5],
            [-5.0, -1.0, i as f32 * 0.5],
            [0.60, 0.58, 0.56],
        );
    }
}

pub(crate) fn filling_station(k: &mut Kit) {
    let red = [0.78, 0.20, 0.16];
    for (x, y) in [(-3.0, -2.5), (3.0, -2.5), (-3.0, 1.5), (3.0, 1.5)] {
        k.block([0.3, 0.3, 4.2], [x, y, 0.0], WHITE);
    }
    k.block([8.0, 5.6, 0.6], [0.0, -0.5, 4.2], red);
    k.block([7.6, 0.1, 0.4], [0.0, -3.35, 4.3], WHITE);
    for x in [-1.4, 1.4] {
        k.block([0.7, 0.5, 1.6], [x, -0.5, 0.0], [0.90, 0.86, 0.30]);
    }
    k.block([6.0, 4.0, 3.0], [0.0, 5.0, 0.0], [0.86, 0.78, 0.62]);
    k.block([0.3, 0.3, 7.0], [-6.0, -3.0, 0.0], DARK);
    k.block([2.0, 0.2, 1.4], [-6.0, -3.0, 7.0], red);
}

/// Prayer flags strung high across the road between two poles beyond the verges.
fn prayer_flags(e: &Endless, p: &RoadPoint, m: &mut MeshData) {
    const COLS: [[f32; 3]; 5] = [
        [0.20, 0.40, 0.85],
        [0.95, 0.95, 0.95],
        [0.85, 0.20, 0.18],
        [0.20, 0.65, 0.30],
        [0.95, 0.80, 0.15],
    ];
    let left = Vec3::new(-p.dir[1] as f32, p.dir[0] as f32, 0.0);
    let o = (EDGE + 2.5) as f32;
    let base = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, 0.0);
    let ground = |v: Vec3| e.height(v.x as f64, v.y as f64) as f32;
    let (a, b) = (base + left * o, base - left * o);
    let top = (p.z as f32).max(ground(a)).max(ground(b)) + 7.0;
    let cube = MeshData::unit_box();
    let mut put = |t: Mat4, col: [f32; 3]| {
        let start = m.vertices.len();
        m.append(&cube, t);
        for v in &mut m.vertices[start..] {
            v.color = [
                v.color[0] * col[0],
                v.color[1] * col[1],
                v.color[2] * col[2],
            ];
        }
    };
    for end in [a, b] {
        let g = ground(end);
        let h = top + 0.5 - g;
        put(
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.18, 0.18, h),
                Quat::IDENTITY,
                end.with_z(g + h * 0.5),
            ),
            TIMBER,
        );
    }
    let yaw = Quat::from_rotation_z(p.dir[1].atan2(p.dir[0]) as f32);
    let n = ((2.0 * o) / 0.75) as usize;
    for i in 1..n {
        let t = i as f32 / n as f32;
        let sag = 1.2 * 4.0 * t * (1.0 - t);
        let at = a.lerp(b, t).with_z(top - sag - 0.35);
        put(
            Mat4::from_scale_rotation_translation(Vec3::new(0.04, 0.5, 0.6), yaw, at),
            COLS[i % COLS.len()],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::endless::chunk_points;

    #[test]
    fn landmarks_turn_up_in_every_biome_and_stay_off_the_road() {
        // A few worlds between them pass every kind of land.
        let mut seen = std::collections::HashSet::new();
        for seed in [2024u64, 7, 11, 31] {
            if seen.len() == Biome::ALL.len() - 1 {
                break;
            }
            let mut e = Endless::new(seed);
            e.ensure(100_000.0);
            for k in 1..(98_000.0 / (STEP * 64.0)) as u64 {
                let Some(pts) = chunk_points(&e, k) else {
                    continue;
                };
                let mut m = MeshData::default();
                landmarks(&e, k, &pts, &mut m, &mut MeshData::default());
                if m.vertices.is_empty() {
                    continue;
                }
                seen.insert(e.biome(pts[32].pos[0], pts[32].pos[1]) as u8);
                // Nothing low over the asphalt: any vertex above the road surface must be high (flags) or off it.
                for v in &m.vertices {
                    let [x, y, z] = v.pos;
                    if let Some((_, road)) =
                        e.road_near(x as f64, y as f64, apex_spec::endless::ROAD_WIDTH / 2.0)
                    {
                        assert!(
                            (z as f64) < road + 0.05 || (z as f64) > road + 4.5,
                            "landmark at {:.2} m over the road in chunk {k}",
                            z as f64 - road
                        );
                    }
                }
            }
        }
        // Every biome but the city, which builds its own streets.
        assert_eq!(seen.len(), Biome::ALL.len() - 1, "landmarks in {seen:?}");
    }
}
