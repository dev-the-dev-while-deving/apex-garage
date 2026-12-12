//! Endless mode's cinematic camera and its auto-director: film-style shots (drone follows, low tracking, a hero
//! shot from in front, roadside cameras the car sweeps past, slow pans, crane reveals) that cut by themselves,
//! like a car commercial: to a camera on the outside of a hairpin as one comes up, to a rising reveal at a
//! viewpoint, and into the sun when it sits low. The player keeps driving throughout.
//!
//! Pure logic (no GPU): the world hands in the car, what the road ahead holds and the ground height, and gets
//! back a camera, a film look and whether this frame is a cut.

use apex_render::{Camera, Film};
use apex_spec::endless::{Endless, Feature, RoadPoint, STEP};
use glam::Vec3;

/// The kinds of shot. Fixed shots stand still and turn to watch the car; the rest travel with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shot {
    /// High behind, drifting slowly round the car.
    Drone,
    /// Just above the road beside the rear wheel.
    Low,
    /// Ahead of the car, looking back at it as it comes on.
    Front,
    /// Fixed low on the outside of a bend, the car sweeping through it.
    Roadside { eye: Vec3 },
    /// Fixed well off the road, turning slowly to follow the car past.
    Pan { eye: Vec3 },
    /// Rising and pulling away to show the view.
    Reveal,
    /// Low on the far side of the car from a low sun, looking into it.
    Sun { from: Vec3 },
}

impl Shot {
    pub fn name(&self) -> &'static str {
        match self {
            Shot::Drone => "drone",
            Shot::Low => "low",
            Shot::Front => "front",
            Shot::Roadside { .. } => "roadside",
            Shot::Pan { .. } => "pan",
            Shot::Reveal => "reveal",
            Shot::Sun { .. } => "sun",
        }
    }

    fn fixed(&self) -> bool {
        matches!(self, Shot::Roadside { .. } | Shot::Pan { .. })
    }
}

/// The car the shots watch.
#[derive(Clone, Copy, Debug)]
pub struct Subject {
    pub pos: Vec3,
    /// Flat unit direction it is heading.
    pub fwd: Vec3,
    /// m/s.
    pub speed: f32,
}

/// What lies ahead, found by the world from the road (see `World::cues`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Cues {
    /// A tight bend coming up: the road point at its apex and the flat direction to its outside.
    pub hairpin: Option<(Vec3, Vec3)>,
    /// The road here looks out over the land below (a crest, a ledge, a viewpoint).
    pub viewpoint: bool,
    /// A point on the road about 80 m ahead and its flat direction, for placing pans.
    pub ahead: Option<(Vec3, Vec3)>,
    /// A road point further on the faster the car goes (about four seconds out) and its flat direction, for
    /// placing kerb-side cameras.
    pub kerb: Option<(Vec3, Vec3)>,
    /// Direction to the sun, and how much of a sunset or sunrise it is (0 none, 1 low and in sight).
    pub sun: Vec3,
    pub sunset: f32,
    /// Grade for the biome the car is in.
    pub grade: Grade,
}

/// A region's colour: shadows lifted towards `lift`, highlights multiplied by `gain`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    pub lift: [f32; 3],
    pub gain: [f32; 3],
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            lift: [0.0; 3],
            gain: [1.0; 3],
        }
    }
}

/// Each biome's grade (by index into `apex_spec::Biome::ALL`): a light touch, since the palette snaps after it.
pub fn biome_grade(biome: usize) -> Grade {
    let (lift, gain) = match biome {
        // Meadows: warm, soft greens.
        0 => ([0.03, 0.03, 0.01], [1.04, 1.02, 0.94]),
        // Forest hills: cool, deep shade with green light.
        1 => ([0.0, 0.025, 0.035], [0.95, 1.03, 0.97]),
        // Desert: bleached, hot orange.
        2 => ([0.05, 0.03, 0.0], [1.08, 1.0, 0.86]),
        // Alpine valley: crisp, clean blue.
        3 => ([0.0, 0.015, 0.045], [0.97, 1.01, 1.07]),
        // Ghat road: humid teal shadows, golden light.
        4 => ([0.0, 0.035, 0.03], [1.05, 1.02, 0.9]),
        // Mountain pass: cold and steely.
        5 => ([0.02, 0.025, 0.05], [0.94, 0.98, 1.06]),
        // Canyon: red rock, teal sky (the film look).
        6 => ([0.0, 0.03, 0.045], [1.1, 0.98, 0.88]),
        // Night city: violet shadows, neon-warm highlights.
        7 => ([0.02, 0.0, 0.05], [1.06, 0.97, 1.06]),
        _ => ([0.0; 3], [1.0; 3]),
    };
    Grade { lift, gain }
}

/// Fill in what the endless road holds ahead of distance `s`: the tightest bend in the next 130 m (when the road
/// turns through more than about 30 degrees within 40 m), a view over the land falling away 70 m out on both
/// sides, and a point 80 m on for placing pans.
pub fn road_cues(road: &Endless, s: f64, cues: &mut Cues) {
    let flat = |p: &RoadPoint| {
        (
            Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32),
            Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0),
        )
    };
    cues.ahead = road.at(s + 80.0).map(|p| flat(&p));
    let pts: Vec<RoadPoint> = (0..(130.0 / STEP) as usize)
        .filter_map(|i| road.at(s + 25.0 + i as f64 * STEP))
        .collect();
    let span = (40.0 / STEP) as usize;
    let mut best = (0.0f64, 0usize);
    for (i, w) in pts.windows(span).enumerate() {
        let turn: f64 = w.iter().map(|p| p.curvature * STEP).sum();
        if turn.abs() > best.0.abs() {
            best = (turn, i + span / 2);
        }
    }
    cues.hairpin = None;
    // The road's own switchback hairpins and viewpoints come first; the bend scan and the land check below
    // catch the rest (tight bends and crests the generator doesn't mark).
    let marked = road.features(s + 30.0, s + 120.0);
    let apex = marked
        .iter()
        .find(|f| f.1 == Feature::Hairpin)
        .and_then(|f| road.at(f.0));
    if let Some(p) = apex {
        let (at, dir) = flat(&p);
        let right = Vec3::new(dir.y, -dir.x, 0.0);
        let out = if p.curvature > 0.0 { right } else { -right };
        cues.hairpin = Some((at, out));
    } else if best.0.abs() > HAIRPIN_TURN {
        if let Some(p) = pts.get(best.1) {
            let (at, dir) = flat(p);
            let right = Vec3::new(dir.y, -dir.x, 0.0);
            // Positive curvature turns left, so the outside is on the right.
            let out = if best.0 > 0.0 { right } else { -right };
            cues.hairpin = Some((at, out));
        }
    }
    let view_marked = marked
        .iter()
        .any(|f| f.1 == Feature::Viewpoint && f.0 < s + 90.0);
    cues.viewpoint = view_marked
        || road.at(s + 30.0).is_some_and(|p| {
            let (at, dir) = flat(&p);
            let side = Vec3::new(-dir.y, dir.x, 0.0) * 70.0;
            let low = [
                at + side,
                at - side,
                at + side + dir * 50.0,
                at - side + dir * 50.0,
            ]
            .iter()
            .map(|q| road.height(q.x as f64, q.y as f64) as f32)
            .fold(f32::MAX, f32::min);
            at.z - low > VIEW_DROP
        });
}

/// A bend counts as a hairpin when the road turns through this much (radians, about 30 degrees) within 40 m.
/// Today's road tops out near 40 degrees there; true switchbacks will turn far more and always qualify.
const HAIRPIN_TURN: f64 = 0.5;
/// A viewpoint: the land this far (m) below the road on both sides.
const VIEW_DROP: f32 = 22.0;

/// Shortest and longest a shot is held, s (cues may cut in once the shortest has passed).
const MIN_HOLD: f32 = 2.5;
/// Seconds before the same cue may cut in again.
const VIEW_GAP: f32 = 40.0;
const SUN_GAP: f32 = 45.0;

/// The auto-director: picks shots, holds them, cuts.
pub struct Director {
    pub shot: Shot,
    /// Seconds into the shot, and how long it will be held without a cue.
    age: f32,
    hold: f32,
    /// Why the last cut happened (for the HUD and tests): "start", "hairpin", "viewpoint", "sunset", "next",
    /// "kerb", or (kerb mode, nothing placeable ahead) "no kerb" / "kerb behind".
    pub reason: &'static str,
    /// Cuts so far: the page watches this to know when one happened.
    pub cuts: u32,
    rng: u32,
    last: [&'static str; 2],
    since_view: f32,
    since_sun: f32,
    /// The camera as it eases (travelling shots) and the film look as it eases.
    camera: Camera,
    film: Film,
    fresh: bool,
    /// Where the car was last frame: travelling shots move with it before easing, so easing only smooths the
    /// turns (easing world positions would leave the camera trailing by speed / rate).
    anchor: Vec3,
    /// Kerb-side only (Dev, 2026-12-12): every shot is a low camera on the kerb ahead that the car sweeps past.
    pub kerb_only: bool,
    /// Which side of the road the next kerb camera stands on.
    kerb_side: f32,
}

/// How far out from the road's edge a kerb camera stands, m, and how high.
const KERB_OUT: f32 = 1.3;
const KERB_UP: f32 = 0.85;

impl Director {
    pub fn new(seed: u32) -> Self {
        Self {
            shot: Shot::Drone,
            age: 0.0,
            hold: 6.0,
            reason: "start",
            cuts: 0,
            rng: seed | 1,
            last: ["", "drone"],
            since_view: VIEW_GAP,
            since_sun: SUN_GAP,
            camera: Camera::default(),
            film: Film::OFF,
            fresh: true,
            anchor: Vec3::ZERO,
            kerb_only: false,
            kerb_side: 1.0,
        }
    }

    /// The director the game uses: kerb-side shots only.
    pub fn kerb(seed: u32) -> Self {
        Self {
            kerb_only: true,
            // Cut to the first kerb camera on the first frame.
            hold: 0.0,
            ..Self::new(seed)
        }
    }

    fn rand(&mut self) -> f32 {
        // xorshift32: plenty for picking shots.
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn cut(&mut self, shot: Shot, reason: &'static str, hold: f32) {
        self.last = [self.last[1], shot.name()];
        self.shot = shot;
        self.age = 0.0;
        self.hold = hold;
        self.reason = reason;
        self.cuts += 1;
        self.fresh = true;
    }

    /// The next ordinary shot: never the same kind as either of the last two.
    fn next_shot(&mut self, car: &Subject, cues: &Cues) {
        if self.kerb_only {
            if let Some((p, dir)) = cues.kerb.or(cues.ahead) {
                if (p - car.pos).dot(car.fwd) > 25.0 {
                    // Alternate sides, with an odd repeat so it doesn't feel mechanical.
                    if self.rand() < 0.75 {
                        self.kerb_side = -self.kerb_side;
                    }
                    let out = Vec3::new(-dir.y, dir.x, 0.0) * self.kerb_side;
                    let half = apex_spec::endless::ROAD_WIDTH as f32 / 2.0;
                    let eye = p + out * (half + KERB_OUT) + Vec3::Z * KERB_UP;
                    self.cut(Shot::Roadside { eye }, "kerb", 30.0);
                    return;
                }
            }
            // Nothing placeable ahead yet (the cues are a moment old): a low shot beside the car until there is.
            let why = if cues.kerb.is_none() {
                "no kerb"
            } else {
                "kerb behind"
            };
            self.cut(Shot::Low, why, 1.0);
            return;
        }
        loop {
            let r = self.rand();
            let (shot, hold) = if r < 0.28 {
                (Shot::Drone, 7.0)
            } else if r < 0.5 {
                (Shot::Low, 4.5)
            } else if r < 0.7 {
                (Shot::Front, 4.0)
            } else {
                match cues.ahead {
                    Some((p, dir))
                        if (p - car.pos).dot(car.fwd) > 40.0 && (p - car.pos).length() < 120.0 =>
                    {
                        let side = if self.rand() < 0.5 { 1.0 } else { -1.0 };
                        let out = Vec3::new(-dir.y, dir.x, 0.0) * side;
                        (
                            Shot::Pan {
                                eye: p + out * 22.0 + Vec3::Z * 4.0,
                            },
                            7.0,
                        )
                    }
                    _ => (Shot::Drone, 7.0),
                }
            };
            if !self.last.contains(&shot.name()) {
                let extra = self.rand() * 2.0;
                self.cut(shot, "next", hold + extra);
                return;
            }
        }
    }

    /// Run the director for a frame of `dt` s. `ground` gives the land's height at a point. Returns the camera,
    /// the film look, and whether this frame is a cut (snap, no motion blur).
    pub fn update(
        &mut self,
        dt: f32,
        car: &Subject,
        cues: &Cues,
        ground: &dyn Fn(Vec3) -> f32,
    ) -> (Camera, Film, bool) {
        self.age += dt;
        self.since_view += dt;
        self.since_sun += dt;
        let settled = self.age >= MIN_HOLD;

        // Cues first: a hairpin coming up, then the view, then a low sun.
        if let (Some((apex, out)), true) = (cues.hairpin, settled) {
            // By straight-line distance: on a switchback the apex can sit off to the side, not dead ahead.
            let ahead = (apex - car.pos).length();
            if !matches!(self.shot, Shot::Roadside { .. }) && ahead > 30.0 && ahead < 120.0 {
                let eye = apex + out * 11.0 + Vec3::Z * 1.3;
                self.cut(Shot::Roadside { eye }, "hairpin", 9.0);
            }
        }
        if settled
            && !self.kerb_only
            && cues.viewpoint
            && self.since_view > VIEW_GAP
            && !self.shot.fixed()
        {
            self.since_view = 0.0;
            self.cut(Shot::Reveal, "viewpoint", 7.5);
        }
        if settled
            && !self.kerb_only
            && cues.sunset > 0.5
            && self.since_sun > SUN_GAP
            && !self.shot.fixed()
        {
            self.since_sun = 0.0;
            let flat = Vec3::new(cues.sun.x, cues.sun.y, 0.0).normalize_or(Vec3::X);
            self.cut(Shot::Sun { from: flat }, "sunset", 7.0);
        }

        // A fixed camera is done once the car has gone well past it (or has stopped coming).
        let done = match self.shot {
            Shot::Roadside { eye } | Shot::Pan { eye } => {
                let past = (car.pos - eye).dot(car.fwd);
                let far = if self.kerb_only { 420.0 } else { 160.0 };
                past > 25.0 || (car.pos - eye).length() > far
            }
            _ => false,
        };
        if done || self.age > self.hold {
            self.next_shot(car, cues);
        }

        let (side, fwd) = (Vec3::new(-car.fwd.y, car.fwd.x, 0.0), car.fwd);
        let look = car.pos + Vec3::Z * 0.7;
        let t = self.age;
        let (mut target, ease) = match self.shot {
            Shot::Drone => {
                // Swings slowly from one rear quarter to the other.
                let a = 0.55 * (t * 0.18 + 0.7).sin();
                let back = fwd * a.cos() + side * a.sin();
                (
                    Camera {
                        eye: car.pos - back * 17.0 + Vec3::Z * 8.0,
                        target: look + fwd * 4.0,
                        ..Default::default()
                    },
                    2.5,
                )
            }
            Shot::Low => (
                Camera {
                    eye: car.pos - fwd * (4.2 - 0.25 * t) + side * 2.9 + Vec3::Z * 0.4,
                    target: look + fwd * 5.0,
                    near: 0.1,
                    ..Default::default()
                },
                9.0,
            ),
            Shot::Front => (
                Camera {
                    eye: car.pos + fwd * (11.0 - 0.6 * t) + side * 2.2 + Vec3::Z * 0.9,
                    target: look,
                    near: 0.1,
                    fov_scale: 0.75,
                    ..Default::default()
                },
                6.0,
            ),
            Shot::Roadside { eye } | Shot::Pan { eye } => {
                // Zoom in while the car is far, out as it passes.
                let dist = (look - eye).length();
                // Kerb cameras stand far ahead at speed: a longer lens keeps the car big enough on its way in.
                let tightest = if self.kerb_only { 0.2 } else { 0.35 };
                let zoom = if matches!(self.shot, Shot::Pan { .. }) {
                    28.0
                } else {
                    22.0
                };
                (
                    Camera {
                        eye,
                        target: look,
                        near: 0.1,
                        fov_scale: (zoom / dist.max(1.0)).clamp(tightest, 1.0),
                        ..Default::default()
                    },
                    0.0,
                )
            }
            Shot::Reveal => {
                // Starts close beside the car, then climbs and drops back while looking out ahead.
                let k = (t / 7.5).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                (
                    Camera {
                        eye: car.pos - fwd * (6.0 + 22.0 * k)
                            + side * (5.0 + 14.0 * k)
                            + Vec3::Z * (2.0 + 26.0 * k),
                        target: look + fwd * (5.0 + 45.0 * k),
                        ..Default::default()
                    },
                    3.0,
                )
            }
            Shot::Sun { from } => {
                // On the car's far side from the sun, low, so the sun sits just above it in the frame.
                let away = -from;
                let round = Vec3::new(-away.y, away.x, 0.0);
                (
                    Camera {
                        eye: car.pos + away * 13.0 + round * (2.5 - 0.4 * t) + Vec3::Z * 1.0,
                        target: look + from * 6.0 + Vec3::Z * 1.6,
                        near: 0.1,
                        fov_scale: 0.85,
                        ..Default::default()
                    },
                    4.0,
                )
            }
        };
        // Never under the ground, and the car not hidden behind a hill (lift the camera over it).
        target.eye.z = target.eye.z.max(ground(target.eye) + 0.35);
        for i in 1..6 {
            let f = i as f32 / 6.0;
            let p = target.eye.lerp(look, f);
            let under = ground(p) + 0.5 - p.z;
            if under > 0.0 {
                target.eye.z += under / (1.0 - f);
            }
        }

        let cut = self.fresh;
        let moved = car.pos - self.anchor;
        self.anchor = car.pos;
        if moved.length_squared() < 400.0 {
            self.camera.eye += moved;
            self.camera.target += moved;
        }
        if cut || ease == 0.0 {
            self.camera = target;
        } else {
            let k = 1.0 - (-dt * ease).exp();
            self.camera.eye = self.camera.eye.lerp(target.eye, k);
            self.camera.target = self.camera.target.lerp(target.target, k);
            self.camera.near = target.near;
            self.camera.fov_scale += (target.fov_scale - self.camera.fov_scale) * k;
        }
        self.fresh = false;

        // The film look for this shot: shallow focus on the car, blur where the camera swings or tracks fast.
        let focus = (self.camera.eye - look).length();
        let (dof, blur) = match self.shot {
            Shot::Drone | Shot::Reveal => (0.35, 0.5),
            Shot::Low => (0.7, 1.0),
            Shot::Front => (0.8, 0.6),
            Shot::Roadside { .. } => (0.75, 0.9),
            Shot::Pan { .. } => (0.5, 0.9),
            Shot::Sun { .. } => (0.7, 0.6),
        };
        let warm = cues.sunset.clamp(0.0, 1.0);
        let want = Film {
            lift: [
                cues.grade.lift[0] + 0.03 * warm,
                cues.grade.lift[1] + 0.01 * warm,
                cues.grade.lift[2],
            ],
            gain: [
                cues.grade.gain[0] * (1.0 + 0.06 * warm),
                cues.grade.gain[1],
                cues.grade.gain[2] * (1.0 - 0.08 * warm),
            ],
            flare: 1.0,
            focus,
            dof,
            blur,
        };
        if cut && self.cuts <= 1 {
            self.film = want;
        } else {
            self.film.ease(&want, 1.0 - (-dt * 1.5).exp());
            // Focus follows the car at once (eased focus would leave it soft after a cut).
            self.film.focus = focus;
        }
        (self.camera, self.film, cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(_: Vec3) -> f32 {
        0.0
    }

    fn drive(d: &mut Director, car: &mut Subject, cues: &Cues, secs: f32) -> Vec<(Camera, bool)> {
        let mut out = Vec::new();
        let dt = 1.0 / 60.0;
        for _ in 0..(secs / dt) as usize {
            car.pos += car.fwd * car.speed * dt;
            let (c, _, cut) = d.update(dt, car, cues, &flat);
            out.push((c, cut));
        }
        out
    }

    fn car() -> Subject {
        Subject {
            pos: Vec3::ZERO,
            fwd: Vec3::X,
            speed: 25.0,
        }
    }

    #[test]
    fn shots_change_by_themselves_and_never_repeat_back_to_back() {
        let mut d = Director::new(7);
        let mut c = car();
        let cues = Cues {
            ahead: Some((Vec3::new(80.0, 0.0, 0.0), Vec3::X)),
            ..Default::default()
        };
        let mut names = vec![d.shot.name()];
        for _ in 0..20 {
            let before = d.cuts;
            drive(&mut d, &mut c, &cues, 1.0);
            if d.cuts != before {
                names.push(d.shot.name());
            }
            // Fixed shots get re-placed as the road moves on.
        }
        assert!(names.len() >= 3, "only {names:?}");
        for w in names.windows(2) {
            assert_ne!(w[0], w[1], "{names:?}");
        }
    }

    #[test]
    fn kerb_mode_only_uses_kerb_cameras_beside_the_road() {
        let mut d = Director::kerb(4);
        let mut c = car();
        let mut sides = Vec::new();
        for _ in 0..40 {
            let p = c.pos + Vec3::X * 100.0;
            let cues = Cues {
                kerb: Some((p, Vec3::X)),
                viewpoint: true,
                sunset: 1.0,
                sun: Vec3::new(1.0, 0.0, 0.1),
                ..Default::default()
            };
            drive(&mut d, &mut c, &cues, 0.5);
            match d.shot {
                Shot::Roadside { eye } => {
                    // Just off the road's edge, low.
                    assert!((eye.y.abs() - 5.8).abs() < 0.01, "{eye}");
                    assert!(eye.z < 1.0);
                    sides.push(eye.y.signum());
                }
                Shot::Low => {}
                s => panic!("{s:?}"),
            }
        }
        assert!(
            sides.contains(&1.0) && sides.contains(&-1.0),
            "both kerbs get used"
        );
        assert!(
            d.cuts >= 4,
            "a cut each time the car passes (5 s at 25 m/s): {}",
            d.cuts
        );
    }

    #[test]
    fn a_hairpin_ahead_cuts_to_a_roadside_camera_on_its_outside() {
        let mut d = Director::new(3);
        let mut c = car();
        drive(&mut d, &mut c, &Cues::default(), 3.0);
        let apex = c.pos + Vec3::new(70.0, 0.0, 0.0);
        let cues = Cues {
            hairpin: Some((apex, Vec3::new(0.0, -1.0, 0.0))),
            ..Default::default()
        };
        let frames = drive(&mut d, &mut c, &cues, 0.1);
        assert_eq!(d.reason, "hairpin");
        let Shot::Roadside { eye } = d.shot else {
            panic!("{:?}", d.shot)
        };
        assert!(eye.y < -10.0 && eye.z > 1.0);
        assert!(frames.iter().any(|f| f.1), "the switch is a cut");
        // It holds until the car has gone past, then moves on.
        drive(&mut d, &mut c, &Cues::default(), 5.0);
        assert!(!matches!(d.shot, Shot::Roadside { .. }));
    }

    #[test]
    fn viewpoints_and_low_suns_get_their_shots_but_not_every_frame() {
        let mut d = Director::new(11);
        let mut c = car();
        drive(&mut d, &mut c, &Cues::default(), 3.0);
        let view = Cues {
            viewpoint: true,
            ..Default::default()
        };
        drive(&mut d, &mut c, &view, 0.2);
        assert_eq!(d.shot.name(), "reveal");
        let cuts = d.cuts;
        drive(&mut d, &mut c, &view, 6.0);
        assert_eq!(d.cuts, cuts, "no second reveal straight away");
        let sun = Cues {
            sun: Vec3::new(0.0, 1.0, 0.1).normalize(),
            sunset: 1.0,
            ..Default::default()
        };
        drive(&mut d, &mut c, &sun, 3.0);
        assert_eq!(d.shot.name(), "sun");
        assert_eq!(d.reason, "sunset");
    }

    #[test]
    fn the_camera_stays_above_ground_and_sees_over_a_hill() {
        let mut d = Director::new(5);
        let c = car();
        // A ridge 10 m high between x = -20 and -5, behind the car where the drone flies.
        let hill = |p: Vec3| if p.x > -20.0 && p.x < -5.0 { 10.0 } else { 0.0 };
        let cues = Cues::default();
        let (cam, _, _) = d.update(1.0 / 60.0, &c, &cues, &hill);
        assert!(cam.eye.z > hill(cam.eye));
        for i in 1..6 {
            let p = cam.eye.lerp(c.pos + Vec3::Z * 0.7, i as f32 / 6.0);
            assert!(p.z >= hill(p), "sight line under the hill at {p}");
        }
    }

    #[test]
    fn kerb_cameras_follow_each_other_along_a_real_road() {
        let mut road = Endless::new(2024);
        let mut d = Director::kerb(1);
        let (dt, speed) = (1.0 / 60.0, 22.0);
        let mut s = 200.0;
        let mut cues = Cues::default();
        let mut shots = Vec::new();
        for i in 0..(60.0 / dt) as usize {
            road.ensure(s + 600.0);
            let p = road.at(s).unwrap();
            let car = Subject {
                pos: Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32),
                fwd: Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0),
                speed,
            };
            if i % 15 == 0 {
                cues = Cues::default();
                road_cues(&road, s, &mut cues);
                cues.kerb = road.at(s + 88.0).map(|q| {
                    (
                        Vec3::new(q.pos[0] as f32, q.pos[1] as f32, q.z as f32),
                        Vec3::new(q.dir[0] as f32, q.dir[1] as f32, 0.0),
                    )
                });
            }
            let before = d.cuts;
            d.update(dt, &car, &cues, &|_| -1000.0);
            if d.cuts != before {
                shots.push(format!("{}:{}", d.shot.name(), d.reason));
            }
            s += speed as f64 * dt as f64;
        }
        let low = shots.iter().filter(|n| n.starts_with("low")).count();
        assert!(low * 4 <= shots.len(), "mostly kerb shots: {shots:?}");
    }

    #[test]
    fn the_road_gives_hairpins_and_viewpoints_in_the_twisty_hills() {
        // Drive the first 20 km of a road and count the cues (all biomes come by in that distance).
        let mut road = Endless::new(42);
        let (mut hairpins, mut views, mut outside_ok) = (0, 0, true);
        let mut s = 0.0;
        while s < 20_000.0 {
            road.ensure(s + 400.0);
            let mut cues = Cues::default();
            road_cues(&road, s, &mut cues);
            if let Some((apex, out)) = cues.hairpin {
                hairpins += 1;
                // The camera side is away from the turn: stepping out from the apex leaves the road's bend.
                let at = road.locate(apex.x as f64, apex.y as f64, 5.0).unwrap();
                let p = road.at(at).unwrap();
                let left = Vec3::new(-p.dir[1] as f32, p.dir[0] as f32, 0.0);
                outside_ok &=
                    (out.dot(left) > 0.0) == (p.curvature < 0.0) || p.curvature.abs() < 1e-3;
            }
            views += cues.viewpoint as u32;
            assert!(cues.ahead.is_some());
            s += 50.0;
            road.trim(s - 500.0);
        }
        assert!(hairpins > 10, "{hairpins} hairpin cues");
        assert!(hairpins < 300, "{hairpins}: nearly every bend is a hairpin");
        assert!(views > 2, "{views} viewpoint cues");
        assert!(outside_ok);
    }

    #[test]
    fn the_roads_own_hairpins_cue_a_roadside_camera_at_their_apex() {
        let mut road = Endless::new(7);
        let mut s = 0.0;
        let mut checked = 0;
        while s < 40_000.0 && checked < 3 {
            road.ensure(s + 400.0);
            let marked: Vec<f64> = road
                .features(s + 30.0, s + 120.0)
                .into_iter()
                .filter(|f| f.1 == Feature::Hairpin)
                .map(|f| f.0)
                .collect();
            if let Some(&apex_s) = marked.first() {
                let mut cues = Cues::default();
                road_cues(&road, s, &mut cues);
                let (apex, out) = cues.hairpin.expect("a marked hairpin is a cue");
                let p = road.at(apex_s).unwrap();
                assert!(
                    (apex - Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32)).length()
                        < 0.01
                );
                // The camera goes on the outside: away from the way the road turns.
                let left = Vec3::new(-p.dir[1] as f32, p.dir[0] as f32, 0.0);
                assert_eq!(out.dot(left) > 0.0, p.curvature < 0.0);
                checked += 1;
                s = apex_s + 50.0;
            } else {
                s += 50.0;
            }
            road.trim(s - 600.0);
        }
        assert!(checked >= 1, "no marked hairpins in 40 km");
    }

    #[test]
    fn travelling_shots_keep_up_with_a_fast_car() {
        let mut d = Director::new(2);
        let mut c = car();
        c.speed = 60.0;
        let frames = drive(&mut d, &mut c, &Cues::default(), 2.0);
        let (cam, _) = frames.last().unwrap();
        // The drone sits about 17 m off however fast the car goes (not trailing further and further).
        let gap = (cam.eye - c.pos).length();
        assert!(gap < 22.0, "camera {gap:.1} m from the car");
    }

    #[test]
    fn film_focus_is_on_the_car_and_the_grade_follows_the_biome() {
        let mut d = Director::new(9);
        let c = car();
        let cues = Cues {
            grade: biome_grade(2),
            ..Default::default()
        };
        let (cam, film, _) = d.update(1.0 / 60.0, &c, &cues, &flat);
        assert!((film.focus - (cam.eye - (c.pos + Vec3::Z * 0.7)).length()).abs() < 1e-3);
        assert_eq!(film.gain, biome_grade(2).gain);
        assert!(film.dof > 0.0 && film.blur > 0.0 && film.flare > 0.0);
    }
}
