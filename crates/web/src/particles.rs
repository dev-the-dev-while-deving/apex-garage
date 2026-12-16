//! Particles: tyre smoke, dust and grass thrown up off the road, spray in the wet, and falling rain.
//!
//! Each particle is a small box drawn with the renderer's dithered fade (light amount 2 + opacity), so a puff
//! thins out in the pixel style without blending. Counts are capped by the player's effects level.

use apex_render::{DrawItem, MeshId};
use glam::{Mat3, Mat4, Quat, Vec3};

/// How many particles the player wants: off, a few, or the full show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effects {
    Off,
    Low,
    High,
}

impl Effects {
    pub fn from_index(i: u32) -> Self {
        match i {
            0 => Effects::Off,
            1 => Effects::Low,
            _ => Effects::High,
        }
    }

    fn cap(self) -> usize {
        match self {
            Effects::Off => 0,
            Effects::Low => 180,
            Effects::High => 700,
        }
    }

    fn rain_drops(self) -> usize {
        match self {
            Effects::Off => 0,
            Effects::Low => 90,
            Effects::High => 260,
        }
    }

    pub fn skid_cap(self) -> usize {
        match self {
            Effects::Off => 0,
            Effects::Low => 220,
            Effects::High => 600,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Puff {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    size: (f32, f32),
    color: [f32; 3],
    opacity: f32,
    /// Share of speed lost per second to the air.
    drag: f32,
    /// Upward acceleration (warm smoke rises; dust and spray fall), m/s².
    lift: f32,
    /// A random turn, so a cloud of boxes doesn't line up into a grid.
    turn: Quat,
}

/// Slide (m/s, past what a gripping tyre does; see [`slide_past_grip`]) above which a tyre marks tarmac, and above
/// which it smokes.
pub const ROAD_SKID_SLIDE: f32 = 1.5;
pub const ROAD_SMOKE_SLIDE: f32 = 6.0;
/// A tyre working at its grip limit already slides over the road at a fraction of the car's speed: its peak slip
/// (about 6 degrees of slip angle or 9% slip ratio for a slick, more for a road tyre). Est.: just past a slick's
/// peak, so marks and smoke mean a real slide (a drift, a lock-up, wheelspin) and not hard cornering.
pub const GRIP_SLIDE_PER_SPEED: f32 = 0.12;

/// How much of a tyre's slide speed (m/s) is past what it does while still gripping at road speed `speed` (m/s).
/// Only on tarmac and kerbs: off the road any slide cuts the surface.
pub fn slide_past_grip(slide: f32, speed: f32, surface: u8) -> f32 {
    if surface >= 2 {
        slide
    } else {
        (slide - GRIP_SLIDE_PER_SPEED * speed.abs()).max(0.0)
    }
}

/// What a tyre is doing this frame, for emitting from it.
#[derive(Clone, Copy, Debug, Default)]
pub struct TyreSource {
    /// Where it meets the ground (world).
    pub contact: Vec3,
    /// How fast it slides over the ground, m/s.
    pub slide: f32,
    /// 0 road, 1 kerb, 2 grass, 3 sand or gravel.
    pub surface: u8,
    pub rear: bool,
    /// Rain water standing under it, 0 (none, or not known) to 1 (a full puddle): every tyre then throws it up.
    pub film: f32,
    /// How deep it ploughs through a river or lake, m: it throws up sheets of water.
    pub wade: f32,
}

pub struct Particles {
    puffs: Vec<Puff>,
    /// Emission owed per source, carried between frames so low rates still emit.
    owed: Vec<f32>,
    rain: Vec<Vec3>,
    rng: u32,
    pub effects: Effects,
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            puffs: Vec::new(),
            owed: Vec::new(),
            rain: Vec::new(),
            rng: 0x9E37_79B9,
            effects: Effects::High,
        }
    }
}

/// Rain falls inside a box this big around the camera, m (half-widths), wrapping as the camera moves.
const RAIN_BOX: Vec3 = Vec3::new(14.0, 14.0, 7.0);
const RAIN_FALL: f32 = 11.0;

impl Particles {
    fn rand(&mut self) -> f32 {
        // xorshift32
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn spread(&mut self, r: f32) -> Vec3 {
        Vec3::new(self.rand() - 0.5, self.rand() - 0.5, self.rand() - 0.5) * 2.0 * r
    }

    pub fn len(&self) -> usize {
        self.puffs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.puffs.is_empty()
    }

    pub fn clear(&mut self) {
        self.puffs.clear();
        self.owed.clear();
    }

    /// Emit from a car's tyres for a frame of `dt` s. `slot` numbers the car (0 the player), `velocity` is the
    /// car's, and `wet` is the water on the road.
    pub fn emit(
        &mut self,
        slot: usize,
        tyres: &[TyreSource; 4],
        velocity: Vec3,
        wet: f32,
        dt: f32,
    ) {
        if self.effects == Effects::Off {
            return;
        }
        let speed = velocity.length();
        let scale = if self.effects == Effects::Low {
            0.4
        } else {
            1.0
        };
        for (k, t) in tyres.iter().enumerate() {
            let key = slot * 4 + k;
            if self.owed.len() <= key {
                self.owed.resize(key + 1, 0.0);
            }
            // (rate per second, kind)
            let (rate, kind) = match t.surface {
                0 | 1 if wet > 0.3 && t.rear && speed > 8.0 => {
                    ((speed - 8.0) * 1.0 * wet, Kind::Spray)
                }
                0 | 1 if t.slide > ROAD_SMOKE_SLIDE && wet < 0.3 => {
                    (((t.slide - ROAD_SMOKE_SLIDE) * 6.0).min(40.0), Kind::Smoke)
                }
                2 | 3 if speed > 2.0 || t.slide > 2.0 => (
                    (speed * 1.2 + t.slide * 3.0).min(40.0),
                    if t.surface == 2 {
                        Kind::Grass
                    } else {
                        Kind::Dust
                    },
                ),
                _ => (0.0, Kind::Smoke),
            };
            // Water beats the rest: a wheel through a river throws sheets of it, one through a puddle a burst
            // of spray off every tyre, not just the rears.
            let (rate, kind) = if t.wade > 0.03 && speed > 1.0 {
                ((speed * t.wade * 30.0).min(60.0), Kind::Splash)
            } else if t.film > 0.05 && speed > 5.0 && t.surface <= 1 {
                (rate.max((speed - 5.0) * 2.5 * t.film), Kind::Spray)
            } else {
                (rate, kind)
            };
            self.owed[key] += rate * scale * dt;
            while self.owed[key] >= 1.0 {
                self.owed[key] -= 1.0;
                if self.puffs.len() >= self.effects.cap() {
                    self.owed[key] = 0.0;
                    break;
                }
                let p = self.make(kind, t.contact, velocity);
                self.puffs.push(p);
            }
        }
    }

    fn make(&mut self, kind: Kind, at: Vec3, car_v: Vec3) -> Puff {
        let turn = Quat::from_euler(
            glam::EulerRot::ZXY,
            self.rand() * std::f32::consts::TAU,
            self.rand() - 0.5,
            self.rand() - 0.5,
        );
        Puff {
            turn,
            ..self.puff(kind, at, car_v)
        }
    }

    fn puff(&mut self, kind: Kind, at: Vec3, car_v: Vec3) -> Puff {
        let jitter = self.spread(0.15);
        let r = self.rand();
        match kind {
            Kind::Smoke => Puff {
                pos: at + Vec3::Z * 0.15 + jitter,
                vel: car_v * 0.25 + Vec3::Z * 0.5 + self.spread(0.6),
                age: 0.0,
                life: 1.4 + r * 0.8,
                size: (0.25, 1.1),
                color: [0.86, 0.86, 0.88],
                opacity: 0.6,
                drag: 1.8,
                lift: 0.35,
                turn: Quat::IDENTITY,
            },
            Kind::Dust => Puff {
                pos: at + Vec3::Z * 0.1 + jitter,
                vel: car_v * 0.15 + Vec3::Z * (1.0 + r) + self.spread(0.8),
                age: 0.0,
                life: 1.0 + r * 0.6,
                size: (0.2, 0.8),
                color: [0.74, 0.62, 0.42],
                opacity: 0.75,
                drag: 1.4,
                lift: -0.6,
                turn: Quat::IDENTITY,
            },
            Kind::Grass => Puff {
                pos: at + Vec3::Z * 0.1 + jitter,
                vel: car_v * 0.2 + Vec3::Z * (1.6 + r * 1.2) + self.spread(1.0),
                age: 0.0,
                life: 0.7 + r * 0.4,
                size: (0.12, 0.35),
                color: [0.36, 0.44, 0.2],
                opacity: 0.95,
                drag: 0.8,
                lift: -7.0,
                turn: Quat::IDENTITY,
            },
            Kind::Spray => Puff {
                pos: at + Vec3::Z * 0.2 + jitter,
                vel: car_v * 0.55 + Vec3::Z * (1.2 + r) + self.spread(1.2),
                age: 0.0,
                life: 0.5 + r * 0.3,
                size: (0.2, 0.75),
                color: [0.78, 0.81, 0.86],
                opacity: 0.45,
                drag: 2.2,
                lift: -1.5,
                turn: Quat::IDENTITY,
            },
            // Water thrown up by a wheel in a river: heavier drops flung up and out, falling back fast.
            Kind::Splash => Puff {
                pos: at + Vec3::Z * 0.15 + jitter,
                vel: car_v * 0.35 + Vec3::Z * (2.2 + r * 2.0) + self.spread(2.0),
                age: 0.0,
                life: 0.6 + r * 0.4,
                size: (0.15, 0.5),
                color: [0.86, 0.9, 0.93],
                opacity: 0.7,
                drag: 1.2,
                lift: -9.0,
                turn: Quat::IDENTITY,
            },
        }
    }

    /// Move everything on by `dt` s, and keep the rain falling around `eye` (`rain` 0 to 1).
    pub fn update(&mut self, dt: f32, eye: Vec3, rain: f32) {
        for p in &mut self.puffs {
            p.age += dt;
            p.vel *= (1.0 - p.drag * dt).max(0.0);
            p.vel.z += p.lift * dt;
            p.pos += p.vel * dt;
        }
        self.puffs.retain(|p| p.age < p.life);
        let want = (self.effects.rain_drops() as f32 * rain.clamp(0.0, 1.0)) as usize;
        while self.rain.len() < want {
            let d = self.spread(1.0) * RAIN_BOX;
            self.rain.push(eye + d);
        }
        self.rain.truncate(want);
        for d in &mut self.rain {
            d.z -= RAIN_FALL * dt;
            // Wrap into the box around the camera, so drops never run out as it moves.
            let rel = *d - eye;
            let wrap = |v: f32, h: f32| (v + h).rem_euclid(2.0 * h) - h;
            *d = eye
                + Vec3::new(
                    wrap(rel.x, RAIN_BOX.x),
                    wrap(rel.y, RAIN_BOX.y),
                    wrap(rel.z, RAIN_BOX.z),
                );
        }
    }

    /// Draw items for every particle and raindrop. `cam_v` is the camera's velocity, which slants the streaks.
    pub fn items(&self, boxes: MeshId, eye: Vec3, cam_v: Vec3, out: &mut Vec<DrawItem>) {
        for p in &self.puffs {
            let t = (p.age / p.life).clamp(0.0, 1.0);
            let size = p.size.0 + (p.size.1 - p.size.0) * t.sqrt();
            // Thin out right in front of the lens, where one puff would fill the screen.
            let near = ((p.pos.distance(eye) - 1.5) / 4.0).clamp(0.0, 1.0);
            let fade = p.opacity * (1.0 - t) * (1.0 - t * 0.3) * near;
            if fade < 0.04 {
                continue;
            }
            out.push(DrawItem {
                mesh: boxes,
                model: Mat4::from_scale_rotation_translation(Vec3::splat(size), p.turn, p.pos),
                color: [p.color[0], p.color[1], p.color[2], 2.0 + fade],
            });
        }
        if self.rain.is_empty() {
            return;
        }
        // Streaks along the rain's motion seen from the moving camera.
        let fall = Vec3::new(0.0, 0.0, -RAIN_FALL) - cam_v * 0.6;
        let rot = Quat::from_rotation_arc(Vec3::Z, -fall.normalize_or(Vec3::NEG_Z));
        for d in &self.rain {
            out.push(DrawItem {
                mesh: boxes,
                model: Mat4::from_scale_rotation_translation(Vec3::new(0.035, 0.035, 0.7), rot, *d),
                color: [0.72, 0.77, 0.86, 2.55],
            });
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Smoke,
    Dust,
    Grass,
    Spray,
    Splash,
}

#[derive(Clone, Copy, Debug)]
struct SkidSeg {
    model: Mat4,
    color: [f32; 4],
}

/// Persistent ring-buffered tyre skid marks and off-road ruts left by sliding tyres.
#[derive(Default)]
pub struct SkidMarks {
    segs: Vec<SkidSeg>,
    cursor: usize,
    prev: Vec<Option<Vec3>>,
}

impl SkidMarks {
    pub fn len(&self) -> usize {
        self.segs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    pub fn clear(&mut self) {
        self.segs.clear();
        self.cursor = 0;
        self.prev.clear();
    }

    /// Resize or clear the ring buffer when the player changes the effects level.
    pub fn set_effects(&mut self, effects: Effects) {
        let cap = effects.skid_cap();
        if cap == 0 {
            self.clear();
            return;
        }
        if self.segs.len() > cap {
            self.segs.truncate(cap);
            self.cursor %= cap;
        }
    }

    /// Lay down ground-hugging dark rubber strips (or earthy off-road ruts) whenever a tyre slides.
    pub fn record(
        &mut self,
        slot: usize,
        tyres: &[TyreSource; 4],
        widths: [f32; 4],
        ground_normal: Vec3,
        wet: f32,
        effects: Effects,
    ) {
        let cap = effects.skid_cap();
        if cap == 0 {
            return;
        }
        if self.segs.len() > cap {
            self.segs.truncate(cap);
            self.cursor %= cap;
        }
        let mut up = ground_normal.normalize_or(Vec3::Z);
        if up.z < 0.0 {
            up = -up;
        }
        let wet = wet.clamp(0.0, 1.0);
        for (k, t) in tyres.iter().enumerate() {
            let key = slot * 4 + k;
            if self.prev.len() <= key {
                self.prev.resize(key + 1, None);
            }
            let min_slide = if t.surface >= 2 { 1.2 } else { ROAD_SKID_SLIDE };
            if t.slide <= min_slide {
                self.prev[key] = None;
                continue;
            }
            let pos = t.contact;
            let Some(prev) = self.prev[key] else {
                self.prev[key] = Some(pos);
                continue;
            };
            let delta = pos - prev;
            let dist = delta.length();
            if dist < 0.25 {
                continue;
            }
            if dist > 4.5 {
                self.prev[key] = Some(pos);
                continue;
            }
            let fwd = (delta - up * delta.dot(up)).normalize_or(delta / dist);
            let left = up.cross(fwd).normalize_or(Vec3::Y);
            let fwd = left.cross(up).normalize_or(fwd);
            let rot = Quat::from_mat3(&Mat3::from_cols(fwd, left, up));
            let mid = (prev + pos) * 0.5 + up * 0.035;
            let width = widths[k].clamp(0.16, 0.44);
            let size = Vec3::new(dist + 0.08, width, 0.012);
            let s = ((t.slide - min_slide) / 5.0).clamp(0.0, 1.0);
            let (col, opacity) = match t.surface {
                2 => ([0.24, 0.18, 0.11], (0.55 + 0.40 * s).clamp(0.35, 0.96)),
                3 => ([0.42, 0.31, 0.19], (0.50 + 0.42 * s).clamp(0.35, 0.96)),
                _ => {
                    let wet_scale = 1.0 - 0.35 * wet;
                    (
                        [0.08, 0.08, 0.09],
                        ((0.50 + 0.48 * s) * wet_scale).clamp(0.28, 0.99),
                    )
                }
            };
            let seg = SkidSeg {
                model: Mat4::from_scale_rotation_translation(size, rot, mid),
                color: [col[0], col[1], col[2], 2.0 + opacity],
            };
            if self.segs.len() < cap {
                self.segs.push(seg);
                self.cursor = self.segs.len() % cap;
            } else {
                self.segs[self.cursor] = seg;
                self.cursor = (self.cursor + 1) % cap;
            }
            self.prev[key] = Some(pos);
        }
    }

    /// Emit all live skid-mark quads as draw items using the shared unit box mesh.
    pub fn items(&self, boxes: MeshId, out: &mut Vec<DrawItem>) {
        for s in &self.segs {
            out.push(DrawItem {
                mesh: boxes,
                model: s.model,
                color: s.color,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tyres(slide: f32, surface: u8) -> [TyreSource; 4] {
        let t = |rear| TyreSource {
            contact: Vec3::ZERO,
            slide,
            surface,
            rear,
            ..Default::default()
        };
        [t(false), t(false), t(true), t(true)]
    }

    fn run(p: &mut Particles, slide: f32, surface: u8, v: f32, wet: f32) {
        for _ in 0..60 {
            p.emit(
                0,
                &tyres(slide, surface),
                Vec3::new(v, 0.0, 0.0),
                wet,
                1.0 / 60.0,
            );
            p.update(1.0 / 60.0, Vec3::ZERO, 0.0);
        }
    }

    #[test]
    fn grip_makes_nothing_sliding_makes_smoke() {
        let mut p = Particles::default();
        run(&mut p, 0.5, 0, 20.0, 0.0);
        assert!(p.is_empty());
        run(&mut p, 12.0, 0, 20.0, 0.0);
        assert!(p.len() > 50, "{} puffs", p.len());
    }

    #[test]
    fn a_puddle_sprays_off_every_tyre_and_a_river_throws_splashes() {
        let mut p = Particles::default();
        let mut t = tyres(0.0, 0);
        for x in t.iter_mut() {
            x.film = 1.0;
        }
        p.emit(0, &t, Vec3::new(25.0, 0.0, 0.0), 0.0, 0.5);
        assert!(p.len() > 30, "puddle spray {}", p.len());
        let mut q = Particles::default();
        t[0].film = 0.0;
        t[0].wade = 0.3;
        q.emit(0, &[t[0]; 4], Vec3::new(8.0, 0.0, 0.0), 0.0, 0.5);
        assert!(q.len() > 30, "splashes {}", q.len());
    }

    #[test]
    fn grass_throws_clumps_and_the_wet_road_throws_spray() {
        let mut p = Particles::default();
        run(&mut p, 0.0, 2, 15.0, 0.0);
        assert!(!p.is_empty());
        let mut q = Particles::default();
        run(&mut q, 0.0, 0, 30.0, 1.0);
        assert!(q.len() > 15, "spray {}", q.len());
        // No smoke off a wet road, however much the tyres slide.
        let mut r = Particles::default();
        run(&mut r, 15.0, 0, 5.0, 1.0);
        assert!(r.is_empty());
    }

    #[test]
    fn counts_are_capped_and_off_means_off() {
        let mut p = Particles {
            effects: Effects::Low,
            ..Default::default()
        };
        for _ in 0..10 {
            run(&mut p, 40.0, 0, 30.0, 0.0);
        }
        assert!(p.len() <= Effects::Low.cap());
        let mut off = Particles {
            effects: Effects::Off,
            ..Default::default()
        };
        run(&mut off, 40.0, 0, 30.0, 0.0);
        off.update(0.1, Vec3::ZERO, 1.0);
        assert!(off.is_empty() && off.rain.is_empty());
    }

    #[test]
    fn rain_stays_around_the_camera() {
        let mut p = Particles::default();
        let mut eye = Vec3::ZERO;
        for _ in 0..600 {
            eye.x += 0.5;
            p.update(1.0 / 60.0, eye, 1.0);
        }
        assert_eq!(p.rain.len(), Effects::High.rain_drops());
        assert!(p
            .rain
            .iter()
            .all(|d| (*d - eye).abs().cmple(RAIN_BOX + 0.01).all()));
        let mut items = Vec::new();
        p.items(MeshId(0), eye, Vec3::new(30.0, 0.0, 0.0), &mut items);
        assert_eq!(items.len(), p.rain.len());
    }

    #[test]
    fn skid_marks_record_and_ring_cap_cleanly() {
        let mut skids = SkidMarks::default();
        let widths = [0.22, 0.22, 0.28, 0.28];
        for step in 0..100 {
            let x = step as f32 * 0.6;
            let t = [
                TyreSource {
                    contact: Vec3::new(x, 0.75, 0.0),
                    slide: 7.0,
                    surface: 0,
                    rear: false,
                    ..Default::default()
                },
                TyreSource {
                    contact: Vec3::new(x, -0.75, 0.0),
                    slide: 7.0,
                    surface: 0,
                    rear: false,
                    ..Default::default()
                },
                TyreSource {
                    contact: Vec3::new(x - 2.4, 0.75, 0.0),
                    slide: 6.0,
                    surface: 2,
                    rear: true,
                    ..Default::default()
                },
                TyreSource {
                    contact: Vec3::new(x - 2.4, -0.75, 0.0),
                    slide: 0.5,
                    surface: 0,
                    rear: true,
                    ..Default::default()
                },
            ];
            skids.record(0, &t, widths, Vec3::Z, 0.0, Effects::Low);
        }
        assert_eq!(skids.len(), Effects::Low.skid_cap());
        let mut items = Vec::new();
        skids.items(MeshId(0), &mut items);
        assert_eq!(items.len(), Effects::Low.skid_cap());
        skids.set_effects(Effects::Off);
        assert!(skids.is_empty());
    }

    #[test]
    fn hard_cornering_on_grip_is_not_a_slide() {
        // An F1 car at 250 km/h on its grip limit (6 degrees of slip): no slide left over, so no marks or smoke.
        let v = 70.0f32;
        assert_eq!(slide_past_grip(v * 0.105, v, 0), 0.0);
        assert_eq!(slide_past_grip(2.0, 20.0, 0), 0.0);
        // A 20 degree drift at 100 km/h marks and smokes; a lock-up at speed certainly does.
        let drift = slide_past_grip(28.0 * 20f32.to_radians().tan(), 28.0, 0);
        assert!(drift > ROAD_SMOKE_SLIDE, "{drift}");
        assert!(slide_past_grip(v, v, 0) > ROAD_SMOKE_SLIDE);
        // Off the road every bit of slide counts.
        assert_eq!(slide_past_grip(2.0, 20.0, 2), 2.0);
    }
}
