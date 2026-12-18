//! The browser side of the game: draws the world into a `<canvas>` with the pixel renderer.
//!
//! The physics runs separately in a Web Worker (`apex-web-sim`) and posts its state each tick; the page
//! passes the newest state to [`Game::set_state`] and calls [`Game::frame`] once per animation frame.

mod cinema;
pub mod flow;
mod particles;

pub use particles::{slide_past_grip, Effects, Particles, SkidMarks, TyreSource};

use apex_render::Film;
use apex_render::{
    atmosphere, car_items, car_items_open, cockpit_items, driver_eye, racing_line_mesh,
    scenery_items, track_mesh, Atmosphere, Camera, CarDims, CarLook, CarMeshes, CarPose,
    Conditions, DrawItem, EndlessScene, Lamp, Livery, LiveryGpu, MeshId, Renderer, Scene,
    StyleDials, Weather, WheelPose, MAX_LIVERIES, PRESETS,
};
use glam::{Mat4, Quat, Vec3};
use wasm_bindgen::prelude::*;

const F1_2025: &str = include_str!("../../../vehicles/f1-2025.json");
const TEST_LOOP: &str = include_str!("../../../tracks/test-loop.json");
/// Cap cached rival car mesh sets so online lobbies cannot grow GPU memory without bound.
const MAX_OTHER_MESHES: usize = 16;

/// Camera views the player can cycle through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Chase,
    Far,
    Bonnet,
    /// From the driver's seat.
    Cockpit,
}

impl View {
    fn from_index(i: u32) -> Self {
        match i % 4 {
            1 => View::Far,
            2 => View::Bonnet,
            3 => View::Cockpit,
            _ => View::Chase,
        }
    }
}

/// Another player's car as they built it: its shape (with the upgrades that show) and their livery.
#[derive(Clone, Copy, Debug)]
pub struct OtherCar {
    pub dims: CarDims,
    pub meshes: CarMeshes,
    /// Their livery (`None`: plain paint).
    pub livery: Option<Livery>,
}

/// Motion estimated from pose updates for rival cars and the best-lap ghost: velocity for spray,
/// front/rear wheel spin, front steer angle from yaw rate, and deceleration-driven brake lights.
#[derive(Clone, Copy, Debug, Default)]
struct RemoteMotion {
    last_pos: Vec3,
    last_rot: Quat,
    vel: Vec3,
    fwd_speed: f32,
    spin_f: f32,
    spin_r: f32,
    steer: f32,
    braking: f32,
    dt_acc: f32,
    ready: bool,
}

impl RemoteMotion {
    fn update(&mut self, pos: Vec3, rot: Quat, d: &CarDims, dt: f32) {
        if !self.ready || (pos - self.last_pos).length_squared() > 2500.0 {
            self.last_pos = pos;
            self.last_rot = rot;
            self.vel = Vec3::ZERO;
            self.fwd_speed = 0.0;
            self.steer = 0.0;
            self.braking = 0.0;
            self.dt_acc = 0.0;
            self.ready = true;
            return;
        }
        self.dt_acc += dt;
        if pos != self.last_pos || rot != self.last_rot {
            let step_dt = self.dt_acc.max(1e-3);
            let dp = pos - self.last_pos;
            let v = dp / step_dt;
            if v.length() < 120.0 {
                let fwd = rot * Vec3::X;
                let dist_fwd = dp.dot(fwd);
                let new_fwd_speed = dist_fwd / step_dt;
                let decel = (self.fwd_speed - new_fwd_speed) / step_dt;
                let brake_target = if new_fwd_speed > 3.0 && decel > 3.5 {
                    ((decel - 3.5) / 6.0).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.braking += (brake_target - self.braking) * (1.0 - (-step_dt * 10.0).exp());
                self.vel = v;
                self.fwd_speed = new_fwd_speed;
                self.spin_f = (self.spin_f + dist_fwd / d.front_tyre_radius.max(0.1))
                    .rem_euclid(std::f32::consts::TAU);
                self.spin_r = (self.spin_r + dist_fwd / d.rear_tyre_radius.max(0.1))
                    .rem_euclid(std::f32::consts::TAU);
                // Estimate yaw change between consecutive orientations and map to front steer angle.
                let prev_fwd = self.last_rot * Vec3::X;
                let yaw_delta = prev_fwd.x * fwd.y - prev_fwd.y * fwd.x;
                let yaw_cos = prev_fwd.x * fwd.x + prev_fwd.y * fwd.y;
                let yaw_rate = yaw_delta.atan2(yaw_cos) / step_dt;
                let raw_steer = if new_fwd_speed.abs() > 1.0 {
                    (d.wheelbase * yaw_rate / new_fwd_speed.abs())
                        .atan()
                        .clamp(-0.55, 0.55)
                } else {
                    0.0
                };
                self.steer += (raw_steer - self.steer) * (1.0 - (-step_dt * 12.0).exp());
            } else {
                self.vel = Vec3::ZERO;
                self.fwd_speed = 0.0;
                self.steer = 0.0;
                self.braking = 0.0;
            }
            self.last_pos = pos;
            self.last_rot = rot;
            self.dt_acc = 0.0;
        } else if self.dt_acc > 0.25 {
            let decay = (-dt * 6.0).exp();
            self.steer *= decay;
            self.braking *= decay;
            self.fwd_speed *= decay;
            self.vel *= decay;
        }
    }
}

/// The renderer plus what it draws, independent of the browser so it can be tested natively.
pub struct World {
    /// Open water near the car: where it was last looked for, and whether any lay within reach (see `stir_water`).
    water_near: (Vec3, bool),
    /// What the car stirs up in the water this frame (see [`apex_render::waves`]).
    wakes: Vec<apex_render::waves::Wake>,
    /// Draw the sun/moon shadow map (the frame-rate governor turns it off on slow devices before it coarsens
    /// the pixels).
    pub shadows: bool,
    pub track: MeshId,
    /// The track's ground heights, for laying the racing line and the cars' shadows on hills.
    pub terrain: apex_spec::Terrain,
    pub scenery: Vec<DrawItem>,
    pub dims: CarDims,
    pub meshes: CarMeshes,
    pub look: CarLook,
    pub pose: CarPose,
    /// The best-lap ghost's body position and rotation, when one is replaying.
    pub ghost: Option<(Vec3, Quat)>,
    pub ghost_look: CarLook,
    ghost_motion: RemoteMotion,
    /// Other players' cars in an online race: position, rotation and paint. Drawn with this car's shape.
    pub others: Vec<(Vec3, Quat, [f32; 3])>,
    /// The other cars' own shapes and liveries, by their place in `others` (`None`: drawn with this car's).
    pub other_cars: Vec<Option<OtherCar>>,
    /// Bodies built for other cars, kept so a car that comes back doesn't build its meshes again.
    other_meshes: Vec<(CarDims, CarMeshes)>,
    /// The racing line painted on the track, and whether to draw it.
    pub racing_line: Option<MeshId>,
    pub show_racing_line: bool,
    pub camera: Camera,
    pub view: View,
    camera_ready: bool,
    /// Endless mode's generated world, drawn instead of the track while it is set.
    /// Streetlight posts along the circuit (drawn and lit by night looks).
    street_lamps: Vec<apex_render::StreetLamp>,
    pub endless: Option<EndlessScene>,
    /// Endless mode's flow meter, and what it reported since the page last asked.
    pub flow: flow::Flow,
    flow_events: Vec<flow::Event>,
    /// Whether the endless world still needs its first full build.
    endless_fresh: bool,
    /// The garage's turntable, drawn instead of everything else while it is set.
    pub showroom: Option<Showroom>,
    /// The canvas's width over its height and the look's field of view, from the last frame.
    pub aspect: f32,
    pub fov_deg: f32,
    /// Camera effects the player chose, and what the car is doing that drives them.
    pub fx: CameraFx,
    motion: Motion,
    /// The player's livery, if any (the paint is in `look`).
    pub livery: Option<Livery>,
    /// Time of day and weather, and what they make the renderer draw this frame.
    pub conditions: Conditions,
    pub atmosphere: Atmosphere,
    pub particles: Particles,
    /// Persistent ring-buffered tyre skid marks and off-road ruts.
    pub skids: SkidMarks,
    /// Accumulated elapsed render time (seconds), driving drifting clouds and subtle animation.
    pub time_s: f32,
    /// Endless mode's road traffic, drawn while the endless road is.
    pub traffic: Option<apex_render::traffic::TrafficView>,
    /// The player's tyres: how fast each slides (m/s) and the ground under it (see the physics state).
    slide: [f32; 4],
    surface: [u8; 4],
    /// Other cars' estimated velocity, wheel spin, steer angle, and braking state.
    others_motion: Vec<RemoteMotion>,
    last_eye: Vec3,
    camera_velocity: Vec3,
    /// Who the camera watches and how, for replays, spectating and photos (`Rig::Driver` is the normal views).
    pub rig: Rig,
    /// Hide the player's own car (spectating a race you are not in).
    pub player_hidden: bool,
    /// Trackside camera positions for the TV rig, and the one in use.
    pub tv_spots: Vec<Vec3>,
    tv_spot: Option<usize>,
    /// Endless mode's cinematic camera and auto-director, while it is on.
    pub cinema: Option<cinema::Director>,
    /// The film look it wants this frame, and whether the frame is a cut.
    pub film: (Film, bool),
    /// What the director knows of the road ahead, refreshed a few times a second (the land is costly to sample).
    cues: cinema::Cues,
    cues_age: f32,
    /// Direction to the sun as the last frame lit it.
    pub sun: Vec3,
}

/// The camera's job.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rig {
    /// The player's chosen view of their own car.
    Driver,
    /// A chase view of car `car` (0 the player's, then the others in order).
    Follow { car: usize, far: bool },
    /// Trackside cameras watching car `car`, cutting to the next camera as it passes.
    Tv { car: usize },
    /// Circling car `car`: angle round it and above it (radians), distance (m).
    Orbit {
        car: usize,
        yaw: f32,
        pitch: f32,
        dist: f32,
    },
}

/// The trackside camera for a car at `car`: the nearest spot, kept while the car is still close to it (so the
/// picture doesn't flick between two spots), and `None` when there are none.
pub fn pick_tv_spot(spots: &[Vec3], car: Vec3, current: Option<usize>) -> Option<usize> {
    let d = |i: usize| (spots[i] - car).truncate().length();
    let nearest = (0..spots.len()).min_by(|&a, &b| d(a).total_cmp(&d(b)))?;
    match current {
        Some(c) if c < spots.len() && d(c) < 70.0 => Some(c),
        _ => Some(nearest),
    }
}

/// Camera effects: shake from the road and kerbs, and the field of view widening with speed and acceleration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraFx {
    /// 0 (still) to 1 (full).
    pub shake: f32,
    /// 0 (off) to 1 (full).
    pub fov_kick: f32,
}

impl Default for CameraFx {
    fn default() -> Self {
        Self {
            shake: 0.6,
            fov_kick: 0.6,
        }
    }
}

/// What the car is doing, from the physics state: speed m/s, accelerations in g (forward, left, bumps), road
/// texture (front suspension speed, m/s), and the time the shake runs on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Motion {
    speed: f32,
    long: f32,
    lat: f32,
    bump: f32,
    road: f32,
    t: f32,
    /// Smoothed versions for the field of view and head movement.
    long_s: f32,
    lat_s: f32,
    kick: f32,
    /// The gear last frame, and a jolt that rings down after each change.
    gear: f32,
    shift: f32,
    /// Where the followed car was last frame: the eased camera moves with it first, so easing only smooths turns
    /// and bumps. Easing world positions instead left the camera trailing by speed / rate, about 8 m extra at
    /// 200 km/h, so the car shrank and the world seemed to crawl the faster you went.
    anchor: Vec3,
    /// Speed blur at the edges of the view, eased (0 to 1; see [`World::speed_blur`]).
    blur: f32,
}

/// Glowing head and tail lamps for a simple body at `p`, `q`.
fn lamp_items(d: &CarDims, p: Vec3, q: Quat, boxes: MeshId, out: &mut Vec<DrawItem>) {
    let front = d.cg_to_front + (d.length - d.wheelbase) * 0.53 - 0.03;
    let rear = front - d.length + 0.06;
    let z = 0.55 - d.cg_height;
    let body = Mat4::from_rotation_translation(q, p);
    let mut lamp = |at: Vec3, size: Vec3, color: [f32; 3]| {
        out.push(DrawItem {
            mesh: boxes,
            model: body * Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at),
            color: [color[0], color[1], color[2], 0.0],
        });
    };
    let formula = d.style == apex_spec::BodyStyle::Formula;
    if formula {
        lamp(
            Vec3::new(rear, 0.0, z + 0.1),
            Vec3::new(0.06, 0.12, 0.08),
            [1.0, 0.15, 0.12],
        );
        return;
    }
    for side in [-1.0, 1.0] {
        lamp(
            Vec3::new(front, side * d.width * 0.34, z),
            Vec3::new(0.08, 0.24, 0.09),
            [1.0, 0.96, 0.82],
        );
        lamp(
            Vec3::new(rear, side * d.width * 0.36, z + 0.1),
            Vec3::new(0.06, 0.26, 0.08),
            [1.0, 0.14, 0.1],
        );
    }
}

/// Smooth noise in about -1..1: sums of sines at unrelated frequencies (cheap, and never repeats visibly).
fn wobble(t: f32, seed: f32) -> f32 {
    ((t * 13.7 + seed).sin() * 0.5
        + (t * 23.1 + seed * 2.3).sin() * 0.3
        + (t * 41.3 + seed * 4.1).sin() * 0.2)
        .clamp(-1.0, 1.0)
}

/// A car on a turntable in the garage: its own body (the car being looked at, not the one being driven),
/// turned by dragging and slowly by itself, framed into a box on the screen.
pub struct Showroom {
    pub dims: CarDims,
    pub meshes: CarMeshes,
    pub yaw: f32,
    pub pitch: f32,
    /// Seconds since the player last turned it; it spins by itself after a pause.
    pub idle: f32,
    /// Where the car should appear: centre x, centre y, width and height as shares of the screen (y down).
    pub frame: [f32; 4],
    /// The close-up the camera is in: the point it looks at (car frame, m) and how close it is (1 = whole
    /// car), easing towards `focus_to`.
    pub focus: (Vec3, f32),
    pub focus_to: (Vec3, f32),
    /// The view angle the camera is swinging to (yaw, pitch), when it was set by a close-up.
    pub view_to: Option<(f32, f32)>,
    /// A close-up is held: the car does not spin by itself.
    pub held: bool,
    /// The part in close-up ("" for the whole car).
    pub part: String,
    /// How far the engine lid has opened, 0 to 1 (eased when drawn), and how far the engine upgrade's parts have
    /// dropped into place.
    pub lid: f32,
    pub fit: f32,
}

/// Where each part sits on a car and the angle to see it from: (point, yaw, pitch, closeness).
/// Points are in the car's frame (x forward from the centre of gravity, z up, the ground at -cg_height).
fn part_view(
    d: &CarDims,
    bay: Option<&apex_render::engines::Bay>,
    part: &str,
) -> Option<(Vec3, f32, f32, f32)> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let g = -d.cg_height;
    let front = d.cg_to_front;
    let rear = front - d.wheelbase;
    let nose = front + (d.length - d.wheelbase) * 0.5;
    let tail = nose - d.length;
    let side = d.width * 0.5;
    let wheel = Vec3::new(front, side, g + d.tyre_radius);
    let mid_engine = d.detailed == Some(apex_render::bodies::Detailed::FlatSix);
    if let (Some(b), "engine") = (bay, part) {
        // Look down into the bay from the side the lid opens away from.
        let at = b.place.transform_point3(Vec3::new(0.0, 0.0, 0.2));
        return Some(if b.lid.front_lifts {
            (at, 0.6, 0.68, 0.78)
        } else {
            (at, PI - 0.6, 0.75, 0.8)
        });
    }
    Some(match part {
        "engine" if mid_engine => (
            Vec3::new(rear + 0.55, 0.0, g + d.height * 0.75),
            PI - 0.6,
            0.45,
            0.72,
        ),
        "engine" => (
            Vec3::new(front - 0.3, 0.0, g + d.height * 0.62),
            0.6,
            0.42,
            0.72,
        ),
        "bonnet" => (
            Vec3::new(front - 0.2, 0.0, g + d.height * 0.65),
            0.4,
            0.5,
            0.6,
        ),
        "tyres" | "wheels" | "brakes" => (wheel, 1.2, 0.1, 0.42),
        "arches" => (wheel + Vec3::Z * 0.1, 0.95, 0.18, 0.5),
        "suspension" => (wheel - Vec3::Z * 0.05, FRAC_PI_2 - 0.15, 0.04, 0.45),
        "splitter" => (Vec3::new(nose - 0.1, 0.0, g + 0.18), 0.35, 0.12, 0.5),
        "wing" => (
            Vec3::new(tail + 0.4, 0.0, g + d.height * 0.95),
            PI - 0.6,
            0.3,
            0.62,
        ),
        "roof" => (
            Vec3::new(rear + 0.3, 0.0, g + d.height),
            PI - 0.45,
            0.55,
            0.6,
        ),
        "diffuser" => (Vec3::new(tail + 0.1, 0.0, g + 0.25), PI - 0.3, 0.1, 0.55),
        "exhaust" => (Vec3::new(tail + 0.1, 0.0, g + 0.3), PI - 0.45, 0.14, 0.55),
        "skirts" => (
            Vec3::new((front + rear) * 0.5, side, g + 0.2),
            FRAC_PI_2,
            0.14,
            0.72,
        ),
        _ => return None,
    })
}

impl Showroom {
    /// The point the camera looks at when it shows the whole car.
    fn whole(d: &CarDims) -> Vec3 {
        Vec3::new(
            d.cg_to_front - d.wheelbase / 2.0,
            0.0,
            d.height * 0.42 - d.cg_height,
        )
    }

    /// Move the camera in on a part (see [`part_view`]); an unknown part or "" goes back to the whole car.
    pub fn focus_part(&mut self, part: &str) {
        self.part = part.to_string();
        match part_view(
            &self.dims,
            self.meshes.engine.as_ref().map(|e| &e.bay),
            part,
        ) {
            Some((point, yaw, pitch, close)) => {
                self.focus_to = (point, close);
                // Swing the short way round to the part's angle.
                let turn = (yaw - self.yaw).rem_euclid(std::f32::consts::TAU);
                let turn = if turn > std::f32::consts::PI {
                    turn - std::f32::consts::TAU
                } else {
                    turn
                };
                self.view_to = Some((self.yaw + turn, pitch));
                self.held = true;
            }
            None => {
                self.focus_to = (Self::whole(&self.dims), 1.0);
                self.view_to = None;
                self.held = false;
                self.idle = 0.0;
            }
        }
    }

    fn camera(&self, aspect: f32, fov_deg: f32) -> Camera {
        let d = &self.dims;
        // The point looked at eases from the whole car's middle to the part (see `update_showroom`).
        let (centre, close) = self.focus;
        let tan = (fov_deg.to_radians() / 2.0).tan();
        let [cx, cy, bw, bh] = self.frame;
        let reach = d.length.max(2.5) * 0.5;
        let dist =
            (reach / (bw.max(0.05) * tan * aspect)).max(reach * 0.7 / (bh.max(0.05) * tan)) * close;
        let dir = Vec3::new(
            self.pitch.cos() * self.yaw.cos(),
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
        );
        let right = (-dir).cross(Vec3::Z).normalize_or(Vec3::Y);
        let up = right.cross(-dir);
        // Aim off the car so it lands in its box rather than the middle of the screen (the eye stays put, so
        // it never dips under the floor).
        let shift =
            right * ((cx - 0.5) * 2.0 * dist * tan * aspect) + up * ((0.5 - cy) * 2.0 * dist * tan);
        Camera {
            eye: centre + dir * dist,
            target: centre - shift,
            near: 0.2,
            far: 200.0,
            fov_scale: 1.0,
        }
    }
}

impl World {
    pub fn new(renderer: &mut Renderer, device: &wgpu::Device) -> Result<Self, String> {
        let spec = apex_spec::parse_vehicle(F1_2025).map_err(|e| e.to_string())?;
        let track = apex_spec::parse_track(TEST_LOOP).map_err(|e| e.to_string())?;
        let dims = CarDims::from_spec(&spec).ok_or("vehicle has no body or tyres")?;
        let meshes = CarMeshes::new(renderer, device, &dims);
        let track_id = renderer.add_mesh(device, &track_mesh(&track));
        let scenery = scenery_items(&track, renderer.box_mesh(), renderer.cone_mesh());
        let start = track.centreline(2.0)[0];
        let heading = start.dir[1].atan2(start.dir[0]) as f32;
        let position = Vec3::new(start.pos[0] as f32, start.pos[1] as f32, dims.cg_height);
        let pose = CarPose {
            position,
            rotation: Quat::from_rotation_z(heading),
            wheels: rest_wheels(&dims),
            ground_z: 0.0,
        };
        Ok(Self {
            track: track_id,
            terrain: apex_spec::Terrain::new(&track),
            scenery,
            dims,
            meshes,
            ghost: None,
            ghost_look: CarLook {
                paint: [0.55, 0.85, 1.0],
                ghost: true,
                ..Default::default()
            },
            ghost_motion: RemoteMotion::default(),
            look: CarLook::default(),
            others: Vec::new(),
            other_cars: Vec::new(),
            other_meshes: Vec::new(),
            racing_line: None,
            show_racing_line: false,
            pose,
            camera: Camera::default(),
            view: View::Chase,
            camera_ready: false,
            endless: None,
            flow: flow::Flow::default(),
            flow_events: Vec::new(),
            endless_fresh: false,
            street_lamps: apex_render::street::track_lamps(&track),
            showroom: None,
            aspect: 16.0 / 9.0,
            fov_deg: 55.0,
            fx: CameraFx::default(),
            motion: Motion::default(),
            livery: None,
            conditions: Conditions::default(),
            atmosphere: Atmosphere::default(),
            particles: Particles::default(),
            skids: SkidMarks::default(),
            time_s: 0.0,
            shadows: true,
            traffic: None,
            slide: [0.0; 4],
            surface: [0; 4],
            others_motion: Vec::new(),
            last_eye: Vec3::ZERO,
            rig: Rig::Driver,
            player_hidden: false,
            tv_spots: Vec::new(),
            tv_spot: None,
            camera_velocity: Vec3::ZERO,
            water_near: (Vec3::splat(f32::MAX), false),
            wakes: Vec::new(),
            cinema: None,
            film: (Film::OFF, false),
            cues: cinema::Cues::default(),
            cues_age: 0.0,
            sun: Vec3::Z,
        })
    }

    /// True if any active car, showroom turntable, or rival cache still references `body`.
    fn car_meshes_in_use(&self, body: MeshId) -> bool {
        self.meshes.body == body
            || self
                .showroom
                .as_ref()
                .is_some_and(|s| s.meshes.body == body)
            || self
                .other_cars
                .iter()
                .any(|c| c.is_some_and(|c| c.meshes.body == body))
            || self.other_meshes.iter().any(|(_, m)| m.body == body)
    }

    /// Free `meshes` on the GPU when nothing in `World` still references it.
    fn free_car_meshes(&self, renderer: &mut Renderer, meshes: CarMeshes) {
        if !self.car_meshes_in_use(meshes.body) {
            meshes.remove(renderer);
        }
    }

    /// Use a different vehicle (after the garage fits parts): rebuilds the body for its dimensions.
    pub fn set_vehicle(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        spec: &apex_spec::Vehicle,
    ) -> Result<(), String> {
        let dims = CarDims::from_spec(spec).ok_or("vehicle has no body or tyres")?;
        if dims != self.dims {
            let old_dims = self.dims;
            let old_meshes = self.meshes;
            self.dims = dims;
            self.meshes = CarMeshes::new(renderer, device, &dims);
            self.pose.wheels = rest_wheels(&dims);
            if self
                .other_cars
                .iter()
                .any(|c| c.is_some_and(|c| c.meshes.body == old_meshes.body))
                && !self
                    .other_meshes
                    .iter()
                    .any(|(_, m)| m.body == old_meshes.body)
            {
                self.other_meshes.push((old_dims, old_meshes));
            } else {
                self.free_car_meshes(renderer, old_meshes);
            }
        }
        Ok(())
    }

    /// Draw the car in place `slot` of `others` as `spec` with `livery` (`None` spec: like the player's car).
    pub fn set_other_car(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        slot: usize,
        spec: Option<&apex_spec::Vehicle>,
        livery: Option<Livery>,
    ) -> Result<(), String> {
        let car = match spec {
            None => None,
            Some(spec) => {
                let dims = CarDims::from_spec(spec).ok_or("vehicle has no body or tyres")?;
                let meshes = if dims == self.dims {
                    self.meshes
                } else if let Some(&(_, m)) = self.other_meshes.iter().find(|(d, _)| *d == dims) {
                    m
                } else {
                    while self.other_meshes.len() >= MAX_OTHER_MESHES {
                        let evict = self.other_meshes.iter().position(|(_, m)| {
                            m.body != self.meshes.body
                                && !self
                                    .showroom
                                    .as_ref()
                                    .is_some_and(|s| s.meshes.body == m.body)
                                && !self
                                    .other_cars
                                    .iter()
                                    .any(|c| c.is_some_and(|c| c.meshes.body == m.body))
                        });
                        let Some(idx) = evict else {
                            break;
                        };
                        let (_, old) = self.other_meshes.remove(idx);
                        self.free_car_meshes(renderer, old);
                    }
                    let m = CarMeshes::new(renderer, device, &dims);
                    self.other_meshes.push((dims, m));
                    m
                };
                Some(OtherCar {
                    dims,
                    meshes,
                    livery,
                })
            }
        };
        if self.other_cars.len() <= slot {
            self.other_cars.resize(slot + 1, None);
        }
        self.other_cars[slot] = car;
        Ok(())
    }

    /// The shape car `j` of `others` is drawn with.
    fn other_dims(&self, j: usize) -> (&CarDims, &CarMeshes) {
        match self.other_cars.get(j) {
            Some(Some(c)) => (&c.dims, &c.meshes),
            _ => (&self.dims, &self.meshes),
        }
    }

    /// Lay out a different track (from the editor or a shared link): rebuilds the ground and scenery.
    pub fn set_track(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        track: &apex_spec::Track,
    ) {
        renderer.replace_mesh(device, self.track, &track_mesh(track));
        self.scenery = scenery_items(track, renderer.box_mesh(), renderer.cone_mesh());
        self.street_lamps = apex_render::street::track_lamps(track);
        self.terrain = apex_spec::Terrain::new(track);
        self.skids.clear();
        self.camera_ready = false;
    }

    /// Paint the racing line from `[x, y, speed, phase, ...]` (see `apex-web-sim`'s `SimCore::racing_line`).
    pub fn set_racing_line(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        points: &[f32],
    ) {
        let ter = &self.terrain;
        let mesh = racing_line_mesh(points, |x, y| ter.height(x as f64, y as f64) as f32);
        match self.racing_line {
            Some(id) => renderer.replace_mesh(device, id, &mesh),
            None => self.racing_line = Some(renderer.add_mesh(device, &mesh)),
        }
    }

    /// Take the car's pose from the physics state array (see `apex-web-sim`'s `Session::state`).
    pub fn set_state(&mut self, s: &[f32]) {
        if s.len() < 27 {
            return;
        }
        self.pose.position = Vec3::new(s[0], s[1], s[2]);
        let (gz, gn) = self.ground_height_normal(self.pose.position);
        self.pose.ground_z = gz;
        self.look.ground_normal = Some(gn);
        self.pose.rotation = Quat::from_xyzw(s[3], s[4], s[5], s[6]).normalize();
        for (i, w) in self.pose.wheels.iter_mut().enumerate() {
            let o = 7 + i * 5;
            *w = WheelPose {
                centre: Vec3::new(s[o], s[o + 1], s[o + 2]),
                spin: s[o + 3],
                steer: s[o + 4],
            };
        }
        if s.len() >= 45 {
            self.look.braking = s[44].clamp(0.0, 1.0);
        }
        if s.len() >= 55 {
            let m = &mut self.motion;
            m.speed = s[27].abs() / 3.6;
            m.road = s[51];
            m.lat = s[52];
            m.long = s[53];
            m.bump = s[54];
            // A gear change nudges the view (not into or out of neutral, nor a restart's jump back to first).
            let gear = s[29];
            if gear > 0.0 && m.gear > 0.0 && gear != m.gear && (gear - m.gear).abs() <= 2.0 {
                m.shift = 1.0;
            }
            m.gear = gear;
        }
        if s.len() >= 64 {
            for i in 0..4 {
                self.slide[i] = s[56 + i];
                self.surface[i] = s[60 + i] as u8;
            }
        }
    }

    /// Emit and move particles, record persistent tyre skid marks, and update remote wheel motion for `dt` s.
    /// Move the flow meter on (Endless mode only) and let the city's lights answer it.
    pub fn update_flow(&mut self, dt: f32) {
        let (Some(e), Some(t)) = (self.endless.as_mut(), self.traffic.as_ref()) else {
            return;
        };
        let f = self.pose.rotation * Vec3::X;
        let fwd = Vec3::new(f.x, f.y, 0.0).normalize_or(Vec3::X);
        let cars: Vec<(Vec3, f32)> = t.vehicles().collect();
        let off_road = self.surface.iter().filter(|&&s| s >= 2).count() >= 2;
        let events = self.flow.update(
            dt,
            self.pose.position,
            fwd,
            self.motion.speed,
            &cars,
            off_road,
        );
        self.flow_events.extend(events);
        if self.flow_events.len() > 16 {
            self.flow_events.drain(..self.flow_events.len() - 16);
        }
        // City lights and tunnel strips burn at night and dim (never quite out) by day; in flow they burn brighter.
        e.glow = (0.3 + 0.7 * self.atmosphere.lamps) * (1.0 + 0.7 * self.flow.level);
    }

    /// Look for open water round the car (every 10 m driven: 9 probes out to 24 m) and, where the wheels plough
    /// through it, stir up wakes for the wave square. Endless mode only.
    fn stir_water(&mut self, tyres: &mut [TyreSource; 4], speed: f32) {
        self.wakes.clear();
        let Some(e) = self.endless.as_ref() else {
            self.water_near.1 = false;
            return;
        };
        let p = self.pose.position;
        if (p - self.water_near.0).length_squared() > 100.0 {
            let near = (-1..=1).any(|i| {
                (-1..=1).any(|j| {
                    let q = (p.x as f64 + i as f64 * 24.0, p.y as f64 + j as f64 * 24.0);
                    e.road.water(q.0, q.1).is_some()
                })
            });
            self.water_near = (p, near);
        }
        if !self.water_near.1 {
            return;
        }
        let fwd = self.pose.rotation * Vec3::X;
        for t in tyres.iter_mut() {
            let Some(level) = e.road.water(t.contact.x as f64, t.contact.y as f64) else {
                continue;
            };
            let depth = (level as f32 - t.contact.z).clamp(0.0, 1.0);
            t.wade = depth;
            if depth > 0.02 {
                // A wheel pushes the water aside at about its speed through it, over its depth.
                let push = (speed.abs() * depth * 0.6).min(3.0);
                self.wakes.push(apex_render::waves::Wake {
                    x: t.contact.x,
                    y: t.contact.y,
                    radius: 0.55,
                    push,
                });
            }
        }
        // The nose shoves a bow wave once the water is up to the body.
        let nose = p + fwd * (self.dims.cg_to_front + 0.3);
        if let Some(level) = e.road.water(nose.x as f64, nose.y as f64) {
            let depth = (level as f32 - (p.z - 0.15)).clamp(0.0, 1.0);
            if depth > 0.05 {
                self.wakes.push(apex_render::waves::Wake {
                    x: nose.x,
                    y: nose.y,
                    radius: 1.1,
                    push: (speed.abs() * depth * 0.8).min(4.0),
                });
            }
        }
    }

    pub fn update_particles(&mut self, dt: f32) {
        if self.showroom.is_some() || dt <= 0.0 {
            return;
        }
        let d = self.dims;
        let wet = self.atmosphere.wet;
        let rot = self.pose.rotation;
        let (fwd, up) = (rot * Vec3::X, rot * Vec3::Z);
        let speed = self.motion.speed;
        let mut tyres = [TyreSource::default(); 4];
        for (i, t) in tyres.iter_mut().enumerate() {
            let (radius, _) = d.wheel_dims(i);
            let centre = self.pose.position + rot * self.pose.wheels[i].centre;
            *t = TyreSource {
                contact: centre - up * radius,
                // Only sliding past grip leaves marks and smoke, so they show in a drift, not in hard cornering.
                slide: slide_past_grip(self.slide[i], speed, self.surface[i]),
                surface: self.surface[i],
                rear: i >= 2,
                // Rain standing under the tyre: puddles fill first (the physics reads the same ones).
                film: if wet > 0.3 {
                    let at = centre - up * radius;
                    let pool = apex_spec::puddles::pool(at.x as f64, at.y as f64) as f32;
                    ((wet * pool - 0.5) / 0.5).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                wade: 0.0,
            };
        }
        self.stir_water(&mut tyres, speed);
        self.particles.emit(0, &tyres, fwd * speed, wet, dt);
        let widths = [
            d.front_tyre_width,
            d.front_tyre_width,
            d.rear_tyre_width,
            d.rear_tyre_width,
        ];
        self.skids.record(
            0,
            &tyres,
            widths,
            self.look.ground_normal.unwrap_or(Vec3::Z),
            wet,
            self.particles.effects,
        );
        // Ghost wheel spin/steer animation.
        if let Some((gp, gq)) = self.ghost {
            self.ghost_motion.update(gp, gq, &d, dt);
        } else {
            self.ghost_motion.ready = false;
        }
        // Other cars: wheel spin/steer, braking detection, and spray in the wet.
        self.others_motion
            .resize(self.others.len(), RemoteMotion::default());
        for (j, &(p, q, _)) in self.others.iter().enumerate() {
            let od = match self.other_cars.get(j) {
                Some(Some(c)) => c.dims,
                _ => d,
            };
            let m = &mut self.others_motion[j];
            m.update(p, q, &od, dt);
            if wet <= 0.0 {
                continue;
            }
            let rear_x = od.cg_to_front - od.wheelbase;
            let half = (od.width - od.rear_tyre_width) / 2.0;
            let wheel = |side: f32| {
                q * Vec3::new(rear_x, side * half, od.rear_tyre_radius - od.cg_height) + p
                    - q * Vec3::Z * od.rear_tyre_radius
            };
            let t = |side, rear| TyreSource {
                contact: wheel(side),
                slide: 0.0,
                surface: 0,
                rear,
                film: 0.0,
                wade: 0.0,
            };
            let tyres = [t(1.0, false), t(-1.0, false), t(1.0, true), t(-1.0, true)];
            self.particles.emit(j + 1, &tyres, m.vel, wet, dt);
        }
        let eye = self.camera.eye;
        let v = (eye - self.last_eye) / dt;
        self.camera_velocity = if v.length() < 150.0 { v } else { Vec3::ZERO };
        self.last_eye = eye;
        self.particles.update(dt, eye, self.atmosphere.rain);
    }

    /// Slot 0 is the player's livery; the rest are the other cars', one each from their paint.
    fn liveries(&self) -> Vec<LiveryGpu> {
        let d = &self.dims;
        let mut out = vec![self.livery.unwrap_or_default().gpu(d)];
        for (j, &(_, _, paint)) in self.others.iter().take(MAX_LIVERIES - 1).enumerate() {
            let (dims, _) = self.other_dims(j);
            // A player's own car wears their livery (plain paint if they chose none); a car we know nothing about
            // gets a rival's stripes and number, so cars in the same paint can still be told apart.
            let livery = match self.other_cars.get(j) {
                Some(Some(c)) => c.livery.unwrap_or_default(),
                _ => Livery::for_rival(j, paint),
            };
            out.push(livery.gpu(dims));
        }
        out
    }

    /// Dual left/right headlights for the player plus up to 2 nearby rival headlights at dusk/night.
    fn lamps(&self) -> (Option<Lamp>, Vec<Lamp>) {
        if !self.atmosphere.headlights || self.atmosphere.lamps <= 0.0 {
            return (None, Vec::new());
        }
        let mut primary = None;
        let mut extra = Vec::with_capacity(3);
        if !self.player_hidden {
            let d = &self.dims;
            let rot = self.pose.rotation;
            let front = d.cg_to_front + (d.length - d.wheelbase) * 0.5;
            let height = 0.60 - d.cg_height;
            let lat = d.width * 0.34;
            let strength = self.atmosphere.lamps * 0.78;
            primary = Some(Lamp {
                position: self.pose.position + rot * Vec3::new(front, lat, height),
                direction: (rot * Vec3::new(1.0, 0.025, -0.07)).normalize(),
                strength,
            });
            extra.push(Lamp {
                position: self.pose.position + rot * Vec3::new(front, -lat, height),
                direction: (rot * Vec3::new(1.0, -0.025, -0.07)).normalize(),
                strength,
            });
        }
        // Add headlights for up to 2 closest rivals within 95 m of the camera.
        let eye = self.camera.eye;
        let mut nearby: Vec<(f32, usize)> = self
            .others
            .iter()
            .enumerate()
            .map(|(j, &(p, _, _))| (p.distance_squared(eye), j))
            .filter(|&(d2, _)| d2 < 95.0 * 95.0)
            .collect();
        nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, j) in nearby.into_iter().take(2) {
            let (p, q, _) = self.others[j];
            let (od, _) = self.other_dims(j);
            let front = od.cg_to_front + (od.length - od.wheelbase) * 0.5;
            let height = 0.60 - od.cg_height;
            let lamp = Lamp {
                position: p + q * Vec3::new(front, 0.0, height),
                direction: (q * Vec3::new(1.0, 0.0, -0.07)).normalize(),
                strength: self.atmosphere.lamps * 0.75,
            };
            if primary.is_none() {
                primary = Some(lamp);
            } else {
                extra.push(lamp);
            }
        }
        (primary, extra)
    }

    /// World-space red tail/brake light bounce positions on the asphalt behind braking (or night-time) cars.
    fn brake_glows(&self) -> Vec<([f32; 3], f32)> {
        let mut glows = Vec::with_capacity(4);
        let night_tail = if self.atmosphere.headlights {
            0.22 * self.atmosphere.lamps
        } else {
            0.0
        };
        let rear_pos = |d: &CarDims, p: Vec3, q: Quat| {
            let rear_x = d.cg_to_front + (d.length - d.wheelbase) * 0.53 - d.length - 0.32;
            p + q * Vec3::new(rear_x, 0.0, 0.42 - d.cg_height)
        };
        if !self.player_hidden {
            let strength = self.look.braking.clamp(0.0, 1.0).max(night_tail);
            if strength > 0.05 {
                glows.push((
                    rear_pos(&self.dims, self.pose.position, self.pose.rotation).to_array(),
                    strength,
                ));
            }
        }
        let eye = self.camera.eye;
        let mut rivals: Vec<(f32, usize, f32)> = self
            .others
            .iter()
            .enumerate()
            .filter_map(|(j, &(p, _, _))| {
                let d2 = p.distance_squared(eye);
                if d2 > 80.0 * 80.0 {
                    return None;
                }
                let b = self.others_motion.get(j).map_or(0.0, |m| m.braking);
                let strength = b.max(night_tail);
                (strength > 0.05).then_some((d2, j, strength))
            })
            .collect();
        rivals.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, j, strength) in rivals.into_iter().take(4 - glows.len()) {
            let (p, q, _) = self.others[j];
            let (od, _) = self.other_dims(j);
            glows.push((rear_pos(od, p, q).to_array(), strength));
        }
        glows
    }

    fn ground_height_normal(&self, p: Vec3) -> (f32, Vec3) {
        if let Some(e) = &self.endless {
            let (z, n) = e.road.height_normal(p.x as f64, p.y as f64);
            return (
                z as f32,
                Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32).normalize_or(Vec3::Z),
            );
        }
        let (z, n) = self
            .terrain
            .height_normal_at(p.x as f64, p.y as f64, p.z as f64 + 0.5);
        (
            z as f32,
            Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32).normalize_or(Vec3::Z),
        )
    }

    fn ground_z(&self, p: Vec3) -> f32 {
        self.ground_height_normal(p).0
    }

    /// Where car `car` is: 0 is the player's, then the others in order (the player's when out of range).
    fn car_at(&self, car: usize) -> (Vec3, Quat) {
        match car.checked_sub(1).and_then(|i| self.others.get(i)) {
            Some(&(p, q, _)) => (p, q),
            None => (self.pose.position, self.pose.rotation),
        }
    }

    /// The camera the rig wants this frame (`None` for the driver's own views).
    fn rig_camera(&mut self) -> Option<Camera> {
        match self.rig {
            Rig::Driver => None,
            Rig::Follow { car, far } => {
                let (pos, rot) = self.car_at(car);
                let fwd = rot * Vec3::X;
                let flat = Vec3::new(fwd.x, fwd.y, 0.0).normalize_or(Vec3::X);
                Some(if far {
                    Camera::chase(pos, flat, 13.0, 5.0)
                } else {
                    Camera::chase(pos, flat, 7.5, 2.6)
                })
            }
            Rig::Tv { car } => {
                let (pos, _) = self.car_at(car);
                let spot = pick_tv_spot(&self.tv_spots, pos, self.tv_spot);
                if spot != self.tv_spot {
                    // A cut, not a pan.
                    self.camera_ready = false;
                    self.tv_spot = spot;
                }
                let eye = match spot {
                    Some(i) => self.tv_spots[i],
                    None => pos + Vec3::new(-12.0, 8.0, 4.0),
                };
                // Zoom in on a distant car, out as it passes close.
                let dist = (pos - eye).length();
                Some(Camera {
                    eye,
                    target: pos + Vec3::Z * 0.6,
                    fov_scale: (14.0 / dist.max(1.0)).clamp(0.3, 1.0),
                    ..Default::default()
                })
            }
            Rig::Orbit {
                car,
                yaw,
                pitch,
                dist,
            } => {
                let (pos, _) = self.car_at(car);
                let target = pos + Vec3::Z * 0.6;
                let (sy, cy) = yaw.sin_cos();
                let (sp, cp) = pitch.clamp(-0.05, 1.45).sin_cos();
                let mut eye = target + Vec3::new(cy * cp, sy * cp, sp) * dist.clamp(2.0, 60.0);
                // Never below the ground.
                eye.z = eye.z.max(self.ground_z(eye) + 0.25);
                Some(Camera {
                    eye,
                    target,
                    near: 0.1,
                    ..Default::default()
                })
            }
        }
    }

    fn target_camera(&self) -> Camera {
        let fwd = self.pose.rotation * Vec3::X;
        let flat = Vec3::new(fwd.x, fwd.y, 0.0).normalize_or(Vec3::X);
        let pos = self.pose.position;
        // The camera stretches back as speed builds (up to about 3.5 m at 250 km/h) and a little more while the
        // car is pulling hard, and sits a little lower, so more of the ground rushing past is in view. A chosen
        // amount: the old easing let it fall back by speed / rate, which grew without limit.
        let low = (self.motion.speed / 70.0).clamp(0.0, 1.0);
        let pull = 3.5 * low.powf(1.5) + 1.2 * self.motion.long_s.clamp(0.0, 1.0);
        match self.view {
            View::Chase => Camera::chase(pos, flat, 7.5 + pull, 2.6 - 0.45 * low),
            View::Far => Camera::chase(pos, flat, 13.0 + 1.4 * pull, 5.0 - 0.8 * low),
            View::Bonnet => {
                let up = self.pose.rotation * Vec3::Z;
                let eye = pos + fwd * 0.2 + up * (1.05 - self.dims.cg_height + 0.25);
                Camera {
                    eye,
                    target: eye + fwd * 20.0 - up * 0.8,
                    near: 0.1,
                    ..Default::default()
                }
            }
            View::Cockpit => {
                // The driver's eyes: behind the middle of the wheelbase, on the left, at head height. The head leans
                // against the g-forces a little, and the view follows the car's pitch and roll only partly, as a
                // driver's neck keeps the horizon steadier than the body.
                let d = &self.dims;
                let r = self.pose.rotation;
                let (left, up) = (r * Vec3::Y, r * Vec3::Z);
                let m = &self.motion;
                let seat = driver_eye(d);
                let lean = -fwd * (m.long_s * 0.05) - left * (m.lat_s * 0.06);
                let eye = pos + fwd * seat.x + left * seat.y + up * seat.z + lean;
                let level = (fwd * 0.4 + flat * 0.6).normalize_or(flat);
                Camera {
                    eye,
                    target: eye + level * 20.0 - Vec3::Z * 1.2,
                    near: 0.05,
                    ..Default::default()
                }
            }
        }
    }

    /// Shake and the field of view from what the car is doing, for a frame of `dt` seconds.
    fn camera_fx(&mut self, dt: f32) -> (Vec3, f32) {
        let fx = self.fx;
        let m = &mut self.motion;
        m.t += dt;
        let k = 1.0 - (-dt * 4.0).exp();
        m.long_s += (m.long.clamp(-1.5, 1.5) - m.long_s) * k;
        m.lat_s += (m.lat.clamp(-1.5, 1.5) - m.lat_s) * k;
        // Wider with speed, a stretch that keeps growing up to the F1's top end (at full strength up to 30% at
        // 250 km/h and 45% at 320 km/h; 18% and 27% at the default), and a kick under hard acceleration. It starts
        // early, so even town speeds open the view a little.
        let fast = (m.speed / 70.0).clamp(0.0, 1.0);
        let top = ((m.speed - 70.0) / 19.0).clamp(0.0, 1.0);
        let kick_target = 0.3 * fast.powf(1.4)
            + 0.15 * top * top * (3.0 - 2.0 * top)
            + 0.06 * m.long_s.clamp(0.0, 1.0);
        m.kick += (kick_target - m.kick) * (1.0 - (-dt * 2.5).exp());
        let inside = matches!(self.view, View::Bonnet | View::Cockpit);
        let fov = 1.0 + fx.fov_kick * m.kick * if inside { 0.6 } else { 1.0 };
        // Shake: a buzz that grows with speed and road texture, and jolts from bumps and kerbs.
        let texture =
            (0.004 * fast * fast + 0.01 * m.road.min(0.5)) * if inside { 1.5 } else { 1.0 };
        let jolt = 0.02 * m.bump.abs().min(2.0);
        // A fine judder while the tyres slide on tarmac: the grip limit felt through the seat.
        let scrub = (0..4)
            .filter(|&i| self.surface[i] < 2)
            .map(|i| ((self.slide[i] - 1.0) / 6.0).clamp(0.0, 1.0))
            .fold(0.0f32, f32::max);
        let amp = fx.shake * (texture + jolt);
        let t = m.t;
        let mut shake = Vec3::new(wobble(t, 0.0), wobble(t, 1.7), wobble(t, 3.1)) * amp;
        shake += Vec3::new(
            wobble(t * 2.6, 5.3),
            wobble(t * 2.6, 7.9),
            wobble(t * 2.6, 9.4),
        ) * (fx.shake * 0.012 * scrub);
        // A gear change: a short dip of the view, as the drive lets go and bites again.
        m.shift *= (-dt * 9.0).exp();
        shake.z -= fx.shake * 0.1 * m.shift * (1.0 - m.shift);
        (shake, fov)
    }

    /// How much the sides of the view blur with speed this frame (0 = none, 1 = full).
    pub fn speed_blur(&self) -> f32 {
        self.motion.blur
    }

    /// Switch to Endless mode's world generated from `seed` (`None` goes back to the track),
    /// freeing the previous endless world's uploaded tile and road-chunk GPU buffers.
    pub fn set_endless(&mut self, renderer: &mut Renderer, seed: Option<u64>) {
        if let Some(old) = self.endless.take() {
            let mut old_items = Vec::new();
            old.items(&mut old_items);
            for item in old_items {
                if item.mesh != self.track
                    && item.mesh != renderer.box_mesh()
                    && item.mesh != renderer.wheel_mesh()
                    && item.mesh != renderer.cone_mesh()
                {
                    renderer.remove_mesh(item.mesh);
                }
            }
        }
        self.endless = seed.map(|seed| {
            // The open world: the seed's continent, its roads loaded round the car.
            let mut scene = EndlessScene::world(seed);
            // Junctions wait for the driver: the page calls `choose_fork` once the car is on a leg.
            scene.road.set_auto(false);
            scene
        });
        self.flow.reset();
        self.flow_events.clear();
        self.cinema = None;
        self.endless_fresh = true;
        self.skids.clear();
        self.camera_ready = false;
    }

    /// Build the endless world around the car: everything in view the first time, then as many land tiles as fit
    /// in a few milliseconds of the frame (at least one, at most a dozen).
    pub fn update_endless(&mut self, renderer: &mut Renderer, device: &wgpu::Device) {
        let car = self.pose.position;
        if let Some(e) = &mut self.endless {
            let (budget, ms) = if self.endless_fresh {
                (1000, f64::MAX)
            } else {
                (12, TILE_MS)
            };
            let start = now_ms();
            // The first build is done here in full, whoever builds the rest (the loading screen covers it).
            let remote = e.is_remote();
            if self.endless_fresh && remote {
                e.set_remote(false);
            }
            e.update_within(renderer, device, car, budget, &mut || now_ms() - start < ms);
            if self.endless_fresh && remote {
                e.set_remote(true);
            }
            self.endless_fresh = false;
        }
    }

    /// Move the camera towards its view for a frame of `dt` seconds.
    pub fn update_camera(&mut self, dt: f32) {
        let (shake, fov) = self.camera_fx(dt);
        // Speed blur at the sides of the view: only from the player's own driving views, from about 120 km/h, at
        // full strength by about 300 km/h. Eased, so it swells and fades with the speed rather than snapping.
        let blur_target = if matches!(self.rig, Rig::Driver) {
            let s = ((self.motion.speed - 33.0) / 50.0).clamp(0.0, 1.0);
            self.fx.fov_kick.min(1.0) / 0.6 * s * s * (3.0 - 2.0 * s)
        } else {
            0.0
        };
        self.motion.blur += (blur_target.min(1.0) - self.motion.blur) * (1.0 - (-dt * 3.0).exp());
        if self.cinematic_camera(dt) {
            self.motion.blur = 0.0;
            return;
        }
        // Carry the eased camera along with the car it follows (see `Motion::anchor`).
        let anchor = match self.rig {
            Rig::Follow { car, .. } => self.car_at(car).0,
            _ => self.pose.position,
        };
        let moved = anchor - self.motion.anchor;
        self.motion.anchor = anchor;
        if self.camera_ready && moved.length_squared() < 400.0 {
            self.camera.eye += moved;
            self.camera.target += moved;
        }
        if let Some(target) = self.rig_camera() {
            // Replays, spectating and photos: no shake; the TV and orbit cameras are placed, not eased.
            let snap = !self.camera_ready || !matches!(self.rig, Rig::Follow { .. });
            if snap {
                self.camera = target;
                self.camera_ready = true;
            } else {
                let k_eye = 1.0 - (-dt * 7.0).exp();
                let k_target = 1.0 - (-dt * 12.0).exp();
                self.camera.eye = self.camera.eye.lerp(target.eye, k_eye);
                self.camera.target = self.camera.target.lerp(target.target, k_target);
                self.camera.near = target.near;
                self.camera.fov_scale = target.fov_scale;
            }
            return;
        }
        let mut target = self.target_camera();
        target.fov_scale = fov;
        if !self.camera_ready || matches!(self.view, View::Bonnet | View::Cockpit) {
            self.camera = target;
            self.camera.eye += shake;
            self.camera.target += shake * 2.0;
            self.camera_ready = true;
            return;
        }
        // Frame-rate independent easing.
        let k_eye = 1.0 - (-dt * 7.0).exp();
        let k_target = 1.0 - (-dt * 12.0).exp();
        self.camera.eye = self.camera.eye.lerp(target.eye, k_eye);
        self.camera.target = self.camera.target.lerp(target.target, k_target);
        self.camera.near = target.near;
        self.camera.fov_scale = target.fov_scale;
        // Shake rides on top of the eased camera (eased, it would smear away).
        self.camera.eye += shake;
        self.camera.target += shake * 1.5;
    }

    /// Endless mode's cinematic shots, when they are on and the player is driving: the director places the
    /// camera and asks for the film look. False when the normal cameras are in charge.
    fn cinematic_camera(&mut self, dt: f32) -> bool {
        if self.endless.is_none() || self.rig != Rig::Driver || self.cinema.is_none() {
            self.film = (Film::OFF, false);
            return false;
        }
        self.cues_age -= dt;
        if self.cues_age <= 0.0 {
            self.cues_age = 0.25;
            self.cues = self.cues();
        }
        let fwd = self.pose.rotation * Vec3::X;
        let car = cinema::Subject {
            pos: self.pose.position,
            fwd: Vec3::new(fwd.x, fwd.y, 0.0).normalize_or(Vec3::X),
            speed: self.motion.speed,
        };
        let cues = self.cues;
        let Some(e) = self.endless.as_ref() else {
            return false;
        };
        let ground = |p: Vec3| e.height(p.x, p.y);
        let Some(director) = self.cinema.as_mut() else {
            return false;
        };
        let (camera, film, cut) = director.update(dt, &car, &cues, &ground);
        self.camera = camera;
        self.film = (film, cut || !self.camera_ready);
        self.camera_ready = true;
        true
    }

    /// What the road ahead holds, for the director: the tightest bend in the next 130 m (if it is tight), a
    /// view over the land below, a point to place a pan from, the sun and the region's grade.
    fn cues(&self) -> cinema::Cues {
        let mut cues = cinema::Cues {
            sun: self.sun,
            // Low (under about 14 degrees, strongest under 7) and visible: a sunset or sunrise.
            sunset: ((0.24 - self.sun.z) / 0.12).clamp(0.0, 1.0)
                * (self.sun.z > -0.02) as u8 as f32
                * self.atmosphere.disc,
            ..Default::default()
        };
        let Some(e) = self.endless.as_ref() else {
            return cues;
        };
        cues.grade = cinema::biome_grade(e.biome() as usize);
        cinema::road_cues(&e.road, e.distance(), &mut cues);
        cues
    }

    pub fn scene(&self, renderer: &Renderer) -> Scene {
        if let Some(s) = &self.showroom {
            return self.showroom_scene(s, renderer, self.fov_deg);
        }
        let mut items = Vec::with_capacity(self.scenery.len() + self.skids.len() + 160);
        if let Some(e) = &self.endless {
            e.items(&mut items);
            if let Some(t) = &self.traffic {
                t.items(&mut items);
            }
        } else {
            items.push(DrawItem {
                mesh: self.track,
                model: Mat4::IDENTITY,
                color: [1.0; 4],
            });
            if let (Some(mesh), true) = (self.racing_line, self.show_racing_line) {
                items.push(DrawItem {
                    mesh,
                    model: Mat4::IDENTITY,
                    color: [1.0; 4],
                });
            }
            items.extend(self.scenery.iter().copied());
        }
        self.skids.items(renderer.box_mesh(), &mut items);
        if self.player_hidden {
            // Spectating: the player's own car is not in this race.
        } else if self.view == View::Cockpit && self.rig == Rig::Driver {
            items.extend(cockpit_items(
                &self.dims,
                &self.pose,
                &self.look,
                &self.meshes,
            ));
        } else {
            items.extend(car_items(&self.dims, &self.pose, &self.look, &self.meshes));
        }
        if let Some((position, rotation)) = self.ghost {
            let pose = CarPose {
                position,
                rotation,
                wheels: animated_wheels(&self.dims, Some(&self.ghost_motion)),
                ground_z: self.ground_z(position),
            };
            items.extend(car_items(&self.dims, &pose, &self.ghost_look, &self.meshes));
        }
        for (j, &(position, rotation, paint)) in self.others.iter().enumerate() {
            let (dims, meshes) = self.other_dims(j);
            let (ground_z, ground_normal) = self.ground_height_normal(position);
            let motion = self.others_motion.get(j);
            let pose = CarPose {
                position,
                rotation,
                wheels: animated_wheels(dims, motion),
                ground_z,
            };
            let look = CarLook {
                paint,
                livery: Some((1 + j % (MAX_LIVERIES - 1)) as u8),
                braking: motion.map_or(0.0, |m| m.braking),
                ground_normal: Some(ground_normal),
                ..Default::default()
            };
            items.extend(car_items(dims, &pose, &look, meshes));
        }
        if self.atmosphere.headlights {
            // Simple bodies have no lamp mesh: small glowing boxes front and back, so cars show up in the dark.
            let mut cars: Vec<(CarDims, Vec3, Quat)> = (0..self.others.len())
                .map(|j| (*self.other_dims(j).0, self.others[j].0, self.others[j].1))
                .collect();
            if (self.view != View::Cockpit || self.rig != Rig::Driver) && !self.player_hidden {
                cars.push((self.dims, self.pose.position, self.pose.rotation));
            }
            for (d, p, q) in cars {
                if d.detailed.is_none() {
                    lamp_items(&d, p, q, renderer.box_mesh(), &mut items);
                }
            }
        }
        self.particles.items(
            renderer.box_mesh(),
            self.camera.eye,
            self.camera_velocity,
            &mut items,
        );
        let (lamp, extra_lamps) = self.lamps();
        let mut street_lights = Vec::new();
        let street = self.atmosphere.street;
        if let (true, Some(e)) = (street > 0.0, &self.endless) {
            // In flow the street burns brighter.
            let street = street * (1.0 + 0.8 * self.flow.level);
            // The endless road's own lights: streetlights, neon, tunnel lamps and the traffic's headlights.
            let eye = self.camera.eye;
            let fwd = (self.camera.target - eye).normalize_or_zero();
            let near =
                |l: &apex_render::StreetLamp| (l.head - eye).length_squared() < 600.0 * 600.0;
            let mut lamps: Vec<apex_render::StreetLamp> =
                e.lamps().filter(|l| near(l)).copied().collect();
            apex_render::street::lamp_items(
                &lamps,
                eye,
                420.0,
                street,
                renderer.box_mesh(),
                &mut items,
            );
            if let Some(t) = &self.traffic {
                lamps.extend(t.headlamps().filter(near));
            }
            street_lights = apex_render::street::nearest_lights(&lamps, eye + fwd * 30.0, street);
        } else if street > 0.0 {
            let eye = self.camera.eye;
            let fwd = (self.camera.target - eye).normalize_or_zero();
            apex_render::street::lamp_items(
                &self.street_lamps,
                eye,
                420.0,
                street,
                renderer.box_mesh(),
                &mut items,
            );
            street_lights =
                apex_render::street::nearest_lights(&self.street_lamps, eye + fwd * 30.0, street);
        }
        Scene {
            street_lights,
            camera: self.camera,
            items,
            atmosphere: self.atmosphere,
            lamp,
            extra_lamps,
            brake_glows: self.brake_glows(),
            liveries: self.liveries(),
            time_s: self.time_s,
            shadows: self.shadows,
            showroom: false,
            // Far mountain ranges on the endless road's horizon (none on circuits).
            range: self.endless.as_ref().map_or([0.0; 4], |e| e.range()),
            sky_glow: self.endless.as_ref().map_or(0.0, |e| e.sky_glow()),
            mist: self.endless.as_ref().map_or([0.0; 4], |e| {
                e.mist(self.atmosphere.night, self.atmosphere.rain)
            }),
            wave_centre: self
                .water_near
                .1
                .then_some([self.pose.position.x, self.pose.position.y]),
            wakes: self.wakes.clone(),
        }
    }
}

impl World {
    /// Show `spec` on the garage turntable, freeing the previous turntable car's GPU meshes when unused.
    pub fn set_showroom(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        spec: &apex_spec::Vehicle,
    ) -> Result<(), String> {
        let dims = CarDims::from_spec(spec).ok_or("vehicle has no body or tyres")?;
        let (yaw, pitch, frame) = self
            .showroom
            .as_ref()
            .map_or((-0.75, 0.2, [0.5, 0.35, 0.9, 0.45]), |s| {
                (s.yaw, s.pitch, s.frame)
            });
        if self.showroom.as_ref().is_some_and(|s| s.dims == dims) {
            return Ok(());
        }
        // Reuse the driven car's meshes when it is the same car, so leaving the garage costs nothing.
        let meshes = if dims == self.dims {
            self.meshes
        } else {
            CarMeshes::new(renderer, device, &dims)
        };
        let (focus, held, part) = self
            .showroom
            .as_ref()
            .map_or(((Showroom::whole(&dims), 1.0), false, String::new()), |s| {
                (s.focus, s.held, s.part.clone())
            });
        let lid = self.showroom.as_ref().map_or(0.0, |s| s.lid);
        // A newly fitted engine upgrade drops its parts in; anything else is simply there.
        let fresh = self.showroom.as_ref().is_some_and(|s| {
            s.dims.fitted.engine != dims.fitted.engine && s.dims.detailed == dims.detailed
        });
        let fit = if fresh { 0.0 } else { 1.0 };
        let mut room = Showroom {
            dims,
            meshes,
            yaw,
            pitch,
            idle: 10.0,
            frame,
            focus,
            focus_to: focus,
            view_to: None,
            held,
            part: String::new(),
            lid,
            fit,
        };
        // A new build of the same close-up stays on its part (the new car may be a different size).
        if held {
            room.focus_part(&part);
        }
        let old = self.showroom.replace(room);
        if let Some(old) = old {
            self.free_car_meshes(renderer, old.meshes);
        }
        Ok(())
    }

    /// Leave the garage turntable and free its GPU meshes if not shared with the driven car.
    pub fn clear_showroom(&mut self, renderer: &mut Renderer) {
        if let Some(old) = self.showroom.take() {
            self.free_car_meshes(renderer, old.meshes);
        }
    }

    /// Turn the showroom car by a drag of `dx`, `dy` radians.
    pub fn turn_showroom(&mut self, dx: f32, dy: f32) {
        if let Some(s) = &mut self.showroom {
            s.yaw -= dx;
            s.pitch = (s.pitch + dy).clamp(0.02, 1.3);
            s.idle = 0.0;
            s.view_to = None;
        }
    }

    fn update_showroom(&mut self, dt: f32) {
        if let Some(s) = &mut self.showroom {
            s.idle += dt;
            if s.idle > 2.5 && !s.held {
                s.yaw += dt * 0.35;
            }
            // Ease into a close-up (or back out) over about half a second.
            let k = 1.0 - (-dt * 6.0).exp();
            s.focus.0 = s.focus.0.lerp(s.focus_to.0, k);
            s.focus.1 += (s.focus_to.1 - s.focus.1) * k;
            // The engine lid opens once the camera has nearly arrived, and the upgrade's parts drop in after it.
            let arrived = (s.focus.1 - s.focus_to.1).abs() < 0.06;
            if s.part == "engine" && arrived {
                s.lid = (s.lid + dt * 1.3).min(1.0);
            } else if s.part != "engine" {
                s.lid = (s.lid - dt * 2.0).max(0.0);
            }
            if s.lid >= 1.0 || s.part != "engine" {
                s.fit = (s.fit + dt * 1.6).min(1.0);
            }
            if let Some((yaw, pitch)) = s.view_to {
                s.yaw += (yaw - s.yaw) * k;
                s.pitch += (pitch - s.pitch) * k;
                if (yaw - s.yaw).abs() < 1e-3 && (pitch - s.pitch).abs() < 1e-3 {
                    s.view_to = None;
                }
            }
        }
    }

    fn showroom_scene(&self, s: &Showroom, renderer: &Renderer, fov: f32) -> Scene {
        let d = &s.dims;
        let ground = -d.cg_height;
        let pose = CarPose {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            wheels: rest_wheels(d),
            ground_z: ground,
        };
        let mid = d.cg_to_front - d.wheelbase / 2.0;
        let box_at = |pos: Vec3, size: Vec3, color: [f32; 4]| DrawItem {
            mesh: renderer.box_mesh(),
            model: Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, pos),
            color,
        };
        let plinth_w = d.width + 1.15;
        let plinth_l = d.length + 1.15;
        let mut items = vec![
            // Reflective studio floor (material 6.0: architectural grid, Fresnel sheen & vignette).
            box_at(
                Vec3::new(mid, 0.0, ground - 0.065),
                Vec3::new(400.0, 400.0, 0.1),
                [0.14, 0.16, 0.22, 6.0],
            ),
            // Chamfered brushed-metal plinth rim around the turntable.
            box_at(
                Vec3::new(mid, 0.0, ground - 0.028),
                Vec3::new(plinth_l + 0.18, plinth_w + 0.18, 0.03),
                [0.42, 0.46, 0.54, 5.0],
            ),
            // Reflective studio turntable plinth directly under the hero car.
            box_at(
                Vec3::new(mid, 0.0, ground - 0.018),
                Vec3::new(plinth_l, plinth_w, 0.036),
                [0.24, 0.27, 0.35, 6.0],
            ),
            // Overhead warm-white main softbox light bar (high enough to never occlude the camera).
            box_at(
                Vec3::new(mid, 0.0, ground + 3.85),
                Vec3::new(d.length * 1.15, 0.55, 0.05),
                [0.98, 0.96, 0.90, 0.0],
            ),
            // Cool-cyan and warm-amber side overhead studio accent strips.
            box_at(
                Vec3::new(mid, 2.35, ground + 3.60),
                Vec3::new(d.length * 1.0, 0.16, 0.05),
                [0.62, 0.84, 1.0, 0.0],
            ),
            box_at(
                Vec3::new(mid, -2.35, ground + 3.60),
                Vec3::new(d.length * 1.0, 0.16, 0.05),
                [1.0, 0.85, 0.64, 0.0],
            ),
        ];
        let showroom_look = CarLook {
            braking: 0.0,
            ground_normal: Some(Vec3::Z),
            ..self.look
        };
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        items.extend(car_items_open(
            d,
            &pose,
            &showroom_look,
            &s.meshes,
            ease(s.lid),
            ease(s.fit),
        ));
        Scene {
            camera: s.camera(self.aspect, fov),
            items,
            liveries: vec![self.livery.unwrap_or_default().gpu(d)],
            time_s: self.time_s,
            shadows: false,
            showroom: true,
            ..Default::default()
        }
    }
}

/// Wheels at rest, using staggered front/rear tyre heights, for cars not driven directly by physics.
fn rest_wheels(d: &CarDims) -> [WheelPose; 4] {
    let wheel = |x: f32, y: f32, r: f32| WheelPose {
        centre: Vec3::new(x, y, r - d.cg_height),
        spin: 0.0,
        steer: 0.0,
    };
    let half = d.width * 0.43 + d.fitted.track_mm as f32 / 1000.0;
    let (front, rear) = (d.cg_to_front, d.cg_to_front - d.wheelbase);
    [
        wheel(front, half, d.front_tyre_radius),
        wheel(front, -half, d.front_tyre_radius),
        wheel(rear, half, d.rear_tyre_radius),
        wheel(rear, -half, d.rear_tyre_radius),
    ]
}

/// Wheels animated from estimated forward displacement (spin) and yaw rate (front steer).
fn animated_wheels(d: &CarDims, motion: Option<&RemoteMotion>) -> [WheelPose; 4] {
    let mut w = rest_wheels(d);
    if let Some(m) = motion {
        w[0].spin = m.spin_f;
        w[0].steer = m.steer;
        w[1].spin = m.spin_f;
        w[1].steer = m.steer;
        w[2].spin = m.spin_r;
        w[3].spin = m.spin_r;
    }
    w
}

/// The game's renderer, bound to a canvas.
#[wasm_bindgen]
pub struct Game {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    world: World,
    style: StyleDials,
    backend: String,
    /// The coarsest the quality setting lets the world be drawn: the frame uses the larger of this and the
    /// look's own pixel size, so a slow device keeps its frame rate without the player's look changing.
    pixel_floor: u32,
    /// How many steps coarser than the look's own pixel the world is drawn (the frame-rate governor's lever).
    pixel_step: u32,
    /// The canvas's plain (SDR) format, and the HDR one where the browser and display offer extended range.
    sdr_format: wgpu::TextureFormat,
    hdr_display_ok: bool,
}

/// How far past paper white the brightest lights go on an HDR display.
const HDR_HEADROOM: f32 = 1.6;

#[wasm_bindgen]
impl Game {
    /// Set up WebGPU (or WebGL2 where WebGPU is missing) on `canvas`.
    #[cfg(target_arch = "wasm32")]
    pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<Game, JsError> {
        console_error_panic_hook::set_once();
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
        let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        })
        .await;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| JsError::new(&format!("canvas: {e}")))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| JsError::new(&format!("no graphics adapter: {e}")))?;
        let backend = match adapter.get_info().backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU",
            _ => "WebGL2",
        }
        .to_string();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("apex"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| JsError::new(&format!("graphics device: {e}")))?;
        let caps = surface.get_capabilities(&adapter);
        // Prefer a plain (non-sRGB) format; the renderer converts when the target is sRGB.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| JsError::new("canvas surface has no supported texture formats"))?;
        let alpha_mode = caps
            .alpha_modes
            .first()
            .copied()
            .ok_or_else(|| JsError::new("canvas surface has no supported alpha modes"))?;
        // HDR: the scene in half floats where the device can draw into them (WebGPU always can; most WebGL2
        // devices too), and the canvas in extended range where the browser offers it (Chrome's WebGPU on an HDR
        // display), so the brightest lights go past paper white.
        let scene_format = if Renderer::hdr_supported(&adapter) {
            apex_render::renderer::HDR_FORMAT
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let hdr_display_ok = caps.format_capabilities.iter().any(|f| {
            f.format == wgpu::TextureFormat::Rgba16Float
                && f.color_spaces
                    .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB)
        }) && surface
            .display_hdr_info(&adapter)
            .coarse
            .and_then(|c| c.high_dynamic_range)
            == Some(true);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: Default::default(),
            width,
            height,
            desired_maximum_frame_latency: 2,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let mut renderer = Renderer::with_scene_format(&device, format, scene_format);
        let world = World::new(&mut renderer, &device).map_err(|e| JsError::new(&e))?;
        Ok(Game {
            surface,
            config,
            device,
            queue,
            renderer,
            world,
            style: StyleDials::preset("nightrun").unwrap_or_default(),
            backend,
            pixel_floor: 1,
            pixel_step: 0,
            sdr_format: format,
            hdr_display_ok,
        })
    }

    /// "HDR display" (scene and screen in HDR), "HDR" (scene in HDR, shown on an SDR screen) or "SDR".
    pub fn hdr(&self) -> String {
        match (
            self.renderer.hdr_scene(),
            self.config.format == wgpu::TextureFormat::Rgba16Float,
        ) {
            (true, true) => "HDR display",
            (true, false) => "HDR",
            _ => "SDR",
        }
        .to_string()
    }

    /// Whether this browser and display can show HDR (extended-range canvas on an HDR screen).
    pub fn hdr_display_available(&self) -> bool {
        self.hdr_display_ok && self.renderer.hdr_scene()
    }

    /// Use the HDR display's extra range (when available) or keep to SDR.
    pub fn set_hdr_display(&mut self, on: bool) {
        let on = on && self.hdr_display_available();
        let (format, space) = if on {
            (
                wgpu::TextureFormat::Rgba16Float,
                wgpu::SurfaceColorSpace::ExtendedSrgb,
            )
        } else {
            (self.sdr_format, wgpu::SurfaceColorSpace::Auto)
        };
        if self.config.format == format {
            return;
        }
        self.config.format = format;
        self.config.color_space = space;
        self.surface.configure(&self.device, &self.config);
        self.renderer.set_output_format(&self.device, format);
        self.renderer
            .set_hdr_display(if on { HDR_HEADROOM } else { 0.0 });
    }

    /// "WebGPU" or "WebGL2".
    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    /// Replace the style dials with a JSON object (as in the preset files). Missing dials take defaults.
    pub fn set_style(&mut self, json: &str) -> Result<(), JsError> {
        self.style = StyleDials::from_json(json)
            .map_err(|e| JsError::new(&e.to_string()))?
            .sanitized();
        Ok(())
    }

    pub fn style_json(&self) -> String {
        self.style.to_json()
    }

    /// The built-in preset `name` as JSON, or undefined.
    pub fn preset(name: &str) -> Option<String> {
        StyleDials::preset(name).map(|s| s.to_json())
    }

    pub fn preset_names() -> Vec<String> {
        PRESETS.iter().map(|(n, _)| n.to_string()).collect()
    }

    pub fn set_state(&mut self, state: &[f32]) {
        self.world.set_state(state);
    }

    /// Time of day (hours, 0 to 24; negative keeps the look as authored) and weather ("clear", "cloudy", "rain",
    /// "fog").
    pub fn set_conditions(&mut self, hour: f32, weather: &str) {
        self.world.conditions = Conditions::new(
            (hour >= 0.0).then_some(hour.rem_euclid(24.0)),
            Weather::from_name(weather),
        );
    }

    /// The endless journey's sky: its clock `hour` (which even a night look follows), and the weather changing:
    /// `fading` (1 to 0) of the old weather `was` still shows over the new.
    pub fn set_sky(&mut self, hour: f32, weather: &str, was: &str, fading: f32) {
        let hour = (hour >= 0.0).then_some(hour.rem_euclid(24.0));
        self.world.conditions = Conditions {
            hour,
            weather: Weather::from_name(weather),
            was: Weather::from_name(was),
            fading: fading.clamp(0.0, 1.0),
            // The endless journey's clock: even the Night Run look's own midnight follows it, dusk to dawn.
            clock: hour,
            mix: None,
        };
    }

    /// As [`Game::set_sky`], with the weather as amounts of clear, cloudy, rain and fog mixed together, so it
    /// changes as smoothly as the amounts do.
    pub fn set_sky_mix(&mut self, hour: f32, clear: f32, cloudy: f32, rain: f32, fog: f32) {
        let hour = (hour >= 0.0).then_some(hour.rem_euclid(24.0));
        let most = [
            (clear, "clear"),
            (cloudy, "cloudy"),
            (rain, "rain"),
            (fog, "fog"),
        ]
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or("clear", |m| m.1);
        self.world.conditions = Conditions {
            hour,
            weather: Weather::from_name(most),
            was: Weather::from_name(most),
            fading: 0.0,
            clock: hour,
            mix: Some([clear, cloudy, rain, fog]),
        };
    }

    /// The smallest pixel size frames are drawn at (1 = the look's own). See `pixel_floor`.
    pub fn set_pixel_floor(&mut self, floor: u32) {
        self.pixel_floor = floor.clamp(1, 16);
    }

    /// Draw the world `step` pixel sizes coarser than the look asks for (0 = the look's own). Each step always
    /// costs fewer pixels, whatever the look and the screen size, which a fixed floor did not.
    pub fn set_pixel_step(&mut self, step: u32) {
        self.pixel_step = step.min(6);
    }

    /// The shadow map on or off (the frame-rate governor's lighter levels turn it off).
    pub fn set_shadows(&mut self, on: bool) {
        self.world.shadows = on;
    }

    /// Particle effects: 0 off, 1 low, 2 high.
    pub fn set_effects(&mut self, level: u32) {
        let fx = Effects::from_index(level);
        // Screen-space tracing (reflections, occlusion, bounce light) follows the same level, so the frame-rate
        // governor sheds it along with the particles.
        self.renderer.set_trace_level(level.min(2));
        self.world.particles.effects = fx;
        self.world.skids.set_effects(fx);
        if fx == Effects::Off {
            self.world.particles.clear();
        }
    }

    /// 0 chase, 1 far chase, 2 bonnet, 3 cockpit.
    pub fn set_view(&mut self, view: u32) {
        self.world.view = View::from_index(view);
    }

    /// The camera's job: 0 the driver's own views, 1 chase car `car`, 2 far chase, 3 trackside TV cameras on
    /// `car`, 4 circling `car` (`a` angle round, `b` angle above, `c` distance in m). Car 0 is the player's, then
    /// the others in the order `set_others` gave them.
    pub fn set_camera_rig(&mut self, mode: u32, car: u32, a: f32, b: f32, c: f32) {
        let car = car as usize;
        let rig = match mode {
            1 => Rig::Follow { car, far: false },
            2 => Rig::Follow { car, far: true },
            3 => Rig::Tv { car },
            4 => Rig::Orbit {
                car,
                yaw: a,
                pitch: b,
                dist: c,
            },
            _ => Rig::Driver,
        };
        let w = &mut self.world;
        // Changing who or how is a cut; turning the orbit is not, and nor is handing an orbit back to the driver's
        // view: the page glides the orbit round behind the car first, and the chase camera eases in from there.
        let same_kind = std::mem::discriminant(&w.rig) == std::mem::discriminant(&rig);
        let glide = matches!(w.rig, Rig::Orbit { .. }) && rig == Rig::Driver;
        if !glide && (!same_kind || !matches!(rig, Rig::Orbit { .. }) && w.rig != rig) {
            w.camera_ready = false;
            w.tv_spot = None;
        }
        w.rig = rig;
    }

    /// Trackside camera spots for the TV rig: `[x, y, ...]` on the ground (the camera stands 4 m above it).
    pub fn set_tv_spots(&mut self, points: &[f32]) {
        let w = &mut self.world;
        w.tv_spots = points
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| {
                let g = Vec3::new(p[0], p[1], 0.0);
                Vec3::new(p[0], p[1], w.ground_z(g) + 4.0)
            })
            .collect();
        w.tv_spot = None;
    }

    /// Hide the player's own car (watching a race you are not in).
    pub fn set_player_hidden(&mut self, hidden: bool) {
        self.world.player_hidden = hidden;
    }

    /// Camera effects: `shake` and `fov_kick` from 0 (off) to 1 (full).
    pub fn set_camera_fx(&mut self, shake: f32, fov_kick: f32) {
        self.world.fx = CameraFx {
            shake: shake.clamp(0.0, 1.0),
            fov_kick: fov_kick.clamp(0.0, 1.0),
        };
    }

    pub fn set_paint(&mut self, r: f32, g: f32, b: f32) {
        self.world.look.paint = [r, g, b];
    }

    /// The player's livery as JSON (see `apex_render::Livery`); empty for plain paint.
    pub fn set_livery(&mut self, json: &str) -> Result<(), JsError> {
        self.world.livery = if json.trim().is_empty() {
            None
        } else {
            Some(Livery::from_json(json).map_err(|e| JsError::new(&e.to_string()))?)
        };
        self.world.look.livery = self.world.livery.map(|_| 0);
        Ok(())
    }

    /// Place the best-lap ghost: `[x, y, z, qx, qy, qz, qw]`. An empty array hides it.
    pub fn set_ghost(&mut self, pose: &[f32]) {
        self.world.ghost = (pose.len() >= 7).then(|| {
            (
                Vec3::new(pose[0], pose[1], pose[2]),
                Quat::from_xyzw(pose[3], pose[4], pose[5], pose[6]).normalize(),
            )
        });
    }

    /// Place the other players' cars: 10 numbers each, `[x, y, z, qx, qy, qz, qw, r, g, b]`. Empty hides them.
    pub fn set_others(&mut self, cars: &[f32]) {
        self.world.others = cars
            .as_chunks::<10>()
            .0
            .iter()
            .map(|c| {
                (
                    Vec3::new(c[0], c[1], c[2]),
                    Quat::from_xyzw(c[3], c[4], c[5], c[6]).normalize(),
                    [c[7], c[8], c[9]],
                )
            })
            .collect();
    }

    /// Draw car `slot` of `set_others` as another player built it: their vehicle file (JSON) and livery (JSON,
    /// empty for plain paint). An empty vehicle draws it like the player's car.
    pub fn set_other_car(&mut self, slot: u32, vehicle: &str, livery: &str) -> Result<(), JsError> {
        let spec = if vehicle.trim().is_empty() {
            None
        } else {
            Some(apex_spec::parse_vehicle(vehicle).map_err(|e| JsError::new(&e.to_string()))?)
        };
        let livery = if livery.trim().is_empty() {
            None
        } else {
            Some(Livery::from_json(livery).map_err(|e| JsError::new(&e.to_string()))?)
        };
        self.world
            .set_other_car(
                &mut self.renderer,
                &self.device,
                slot as usize,
                spec.as_ref(),
                livery,
            )
            .map_err(|e| JsError::new(&e))
    }

    /// Draw every other car like the player's again.
    pub fn clear_other_cars(&mut self) {
        self.world.other_cars.clear();
    }

    /// Paint the racing line: `[x, y, speed, phase, ...]` from the physics worker.
    pub fn set_racing_line(&mut self, points: &[f32]) {
        self.world
            .set_racing_line(&mut self.renderer, &self.device, points);
    }

    /// Show or hide the racing line.
    pub fn show_racing_line(&mut self, show: bool) {
        self.world.show_racing_line = show;
    }

    /// Switch to another track file (JSON). The physics worker must be restarted on the same track.
    pub fn set_track(&mut self, json: &str) -> Result<(), JsError> {
        let track = apex_spec::parse_track(json).map_err(|e| JsError::new(&e.to_string()))?;
        let problems = track.problems();
        if !problems.is_empty() {
            return Err(JsError::new(&problems.join("; ")));
        }
        self.world
            .set_track(&mut self.renderer, &self.device, &track);
        Ok(())
    }

    /// Draw Endless mode's world generated from `seed` (the physics worker must run the same seed).
    pub fn set_endless(&mut self, seed: u32) {
        self.world
            .set_endless(&mut self.renderer, Some(seed as u64));
    }

    /// Endless mode's flow meter: level (0-1), streak, best streak, drafting (0/1), then the number of events since
    /// the last call and 3 numbers each: kind (1 near miss, 2 crash), how close (0-1), oncoming (0/1).
    pub fn flow_state(&mut self) -> Vec<f32> {
        let w = &mut self.world;
        let mut out = vec![
            w.flow.level,
            w.flow.streak as f32,
            w.flow.best as f32,
            if w.flow.drafting { 1.0 } else { 0.0 },
            w.flow_events.len() as f32,
        ];
        for e in w.flow_events.drain(..) {
            out.extend(match e {
                flow::Event::NearMiss { close, oncoming } => {
                    [1.0, close, if oncoming { 1.0 } else { 0.0 }]
                }
                flow::Event::Crash => [2.0, 0.0, 0.0],
            });
        }
        out
    }

    /// The biome the car is driving through in Endless mode (index into `apex_spec::Biome::ALL`), or -1.
    pub fn endless_biome(&self) -> i32 {
        self.world.endless.as_ref().map_or(-1, |e| e.biome() as i32)
    }

    /// Endless mode: the junction ahead still waiting for a choice, as `[split s, id, left biome, right biome,
    /// gantry s]` (distances along the road, m; biome indices into `apex_spec::Biome::ALL`). Empty with none.
    pub fn endless_fork(&self) -> Vec<f32> {
        self.world
            .endless
            .as_ref()
            .and_then(|e| e.road.junction())
            .map_or(Vec::new(), |j| {
                vec![
                    j.s as f32,
                    j.id as f32,
                    j.left as i32 as f32,
                    j.right as i32 as f32,
                    (j.s - 140.0) as f32,
                ]
            })
    }

    /// Endless mode: which leg of the junction ahead a car at `(x, y)` is on, once it is far enough past the
    /// split to tell, as `[id, 1 for the right-hand branch or 0]`. Empty before then.
    pub fn endless_picked(&self, x: f32, y: f32) -> Vec<f32> {
        self.world
            .endless
            .as_ref()
            .and_then(|e| e.road.picked(x as f64, y as f64))
            .map_or(Vec::new(), |(id, b)| vec![id as f32, b as u8 as f32])
    }

    /// Endless mode: the hidden wonders within `r` m of `(x, y)`, nearest first, as `[region i, region j, x, y,
    /// wonder]` five numbers each (wonder an index into `apex_spec::endless::Wonder::ALL`). Empty off Endless mode.
    pub fn endless_wonders(&self, x: f32, y: f32, r: f32) -> Vec<f32> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        e.road
            .discoveries_near(x as f64, y as f64, r as f64)
            .iter()
            .flat_map(|d| {
                [
                    d.region.0 as f32,
                    d.region.1 as f32,
                    d.pos[0] as f32,
                    d.pos[1] as f32,
                    d.wonder as u8 as f32,
                ]
            })
            .collect()
    }

    /// Endless mode: the great road on the current road that distance `s` falls in, or the next starting within
    /// `ahead` m, as `[start s, finish s, street id, window]` (distances along the road, m). Empty with none.
    pub fn endless_great_road(&self, s: f64, ahead: f64) -> Vec<f64> {
        self.world
            .endless
            .as_ref()
            .and_then(|e| e.road.great_road_at(s, ahead))
            .map_or(Vec::new(), |g| {
                vec![g.s0, g.s1, g.key.0 as f64, g.key.1 as f64]
            })
    }

    /// The name of [`Game::endless_great_road`]'s great road, or empty.
    pub fn endless_great_road_name(&self, s: f64, ahead: f64) -> String {
        self.world
            .endless
            .as_ref()
            .and_then(|e| e.road.great_road_at(s, ahead))
            .map_or(String::new(), |g| g.name)
    }

    /// Endless mode: the kind of road at distance `s` (an index into `apex_spec::RoadKind::ALL`), -1 off it.
    pub fn endless_road_kind(&self, s: f32) -> i32 {
        self.world
            .endless
            .as_ref()
            .and_then(|e| e.road.at(s as f64))
            .map_or(-1, |p| p.kind as i32)
    }

    /// Endless mode: how deep into a tunnel distance `s` along the road is, 0 out in the open rising to 1 about
    /// 20 m in, starting 10 m before the mouth, so the sound of the space can close in as the car enters.
    pub fn endless_tunnel(&self, s: f32) -> f32 {
        let Some(e) = self.world.endless.as_ref() else {
            return 0.0;
        };
        let s = s as f64;
        apex_render::tunnel::tunnels(&e.road, s - 30.0, s + 30.0)
            .iter()
            .map(|&(a, b)| ((s - a).min(b - s) + 10.0) / 30.0)
            .fold(0.0f64, f64::max)
            .clamp(0.0, 1.0) as f32
    }

    /// The name of road kind `k` (an index into `apex_spec::RoadKind::ALL`).
    pub fn road_kind_name(k: u32) -> String {
        apex_spec::RoadKind::ALL
            .get(k as usize)
            .map_or("Road", |r| r.name())
            .to_string()
    }

    /// The name of wonder `k` (an index into `apex_spec::endless::Wonder::ALL`).
    pub fn wonder_name(k: u32) -> String {
        apex_spec::endless::Wonder::ALL
            .get(k as usize)
            .map_or("Something", |w| w.name())
            .to_string()
    }

    /// Endless mode: the kind of land on a `n` by `n` grid of `cell` m squares centred on `(x, y)`, row by row
    /// from the south-west (biome indices into `apex_spec::Biome::ALL`), for the explorer map.
    pub fn endless_land_map(&self, x: f32, y: f32, cell: f32, n: u32) -> Vec<u8> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        let n = n.min(160);
        let half = n as f64 * cell as f64 / 2.0;
        let mut out = Vec::with_capacity((n * n) as usize);
        for j in 0..n {
            for i in 0..n {
                let px = x as f64 - half + (i as f64 + 0.5) * cell as f64;
                let py = y as f64 - half + (j as f64 + 0.5) * cell as f64;
                out.push(e.road.biome(px, py) as u8);
            }
        }
        out
    }

    /// Endless mode: decide junction `id`, taking its right-hand branch if `right`. False when that junction is
    /// not the one waiting, or off Endless mode.
    pub fn choose_fork(&mut self, id: i32, right: bool) -> bool {
        self.world
            .endless
            .as_mut()
            .is_some_and(|e| e.take(id as i64, right))
    }

    /// Build the endless world's meshes in a worker (`WorldWorker`) instead of on this thread: `endless_jobs` then
    /// hands out what to build and `endless_deliver` takes the results. False builds here again.
    pub fn endless_remote(&mut self, on: bool) {
        if let Some(e) = self.world.endless.as_mut() {
            e.set_remote(on);
        }
    }

    /// Whether the endless world is built in a worker.
    pub fn endless_is_remote(&self) -> bool {
        self.world.endless.as_ref().is_some_and(|e| e.is_remote())
    }

    /// The build jobs waiting for the worker: `[kind, a, b, c, version]` five numbers each (see
    /// `apex_render::endless::Job::to_f64s`), followed by the car as `[x, y, s]` at the end. Empty when none.
    pub fn endless_jobs(&mut self) -> Vec<f64> {
        let Some(e) = self.world.endless.as_mut() else {
            return Vec::new();
        };
        let jobs = e.take_jobs();
        if jobs.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<f64> = jobs
            .iter()
            .flat_map(|(j, v)| {
                let [a, b, c, d] = j.to_f64s();
                [a, b, c, d, *v as f64]
            })
            .collect();
        out.extend(e.car());
        out
    }

    /// The junctions decided so far, `[id, took the branch (0/1)]` pairs, for the worker to take too.
    pub fn endless_forks(&self) -> Vec<f64> {
        self.world.endless.as_ref().map_or(Vec::new(), |e| {
            e.forks()
                .iter()
                .flat_map(|&(id, b)| [id as f64, b as u8 as f64])
                .collect()
        })
    }

    /// Endless mode's weather at `(x, y)` `t` s into the run: `[rain, mist, road wetness]`, each 0 to 1 (see
    /// `Endless::weather_at`). Empty off Endless mode.
    pub fn endless_weather(&self, x: f32, y: f32, t: f32) -> Vec<f32> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        let (x, y, t) = (x as f64, y as f64, t as f64);
        let (rain, fog) = e.road.weather_at(x, y, t);
        vec![rain as f32, fog as f32, e.road.wet_at(x, y, t) as f32]
    }

    /// The worker could not build `job` (`[kind, a, b, c]`): ask for it again later.
    pub fn endless_drop(&mut self, job: &[f64]) {
        if let (Some(e), Some(j)) = (
            self.world.endless.as_mut(),
            apex_render::endless::Job::from_f64s(job),
        ) {
            e.drop_job(j);
        }
    }

    /// Put a mesh the worker built into the world. False when it was stale or malformed.
    pub fn endless_deliver(&mut self, bytes: &[u8]) -> bool {
        let (Some(e), Some(b)) = (
            self.world.endless.as_mut(),
            apex_render::endless::Built::decode(bytes),
        ) else {
            return false;
        };
        e.deliver(&mut self.renderer, &self.device, b)
    }

    /// Endless mode: the road point `ahead` metres on from the one nearest `(x, y)`, as `[x, y]` (empty off the
    /// road or off Endless mode). For test drivers and demo clips that steer along the road.
    pub fn endless_aim(&self, x: f32, y: f32, ahead: f32) -> Vec<f32> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        e.road
            .locate(x as f64, y as f64, 30.0)
            .and_then(|s| e.road.at(s + ahead as f64))
            .map_or(Vec::new(), |p| vec![p.pos[0] as f32, p.pos[1] as f32])
    }

    /// The open world's map (M): the `span` m square round `(x, y)` as `n` by `n` RGB pixels, row by row from the
    /// north-west. Empty off the open world.
    pub fn world_map_pixels(&self, x: f32, y: f32, span: f32, n: u32) -> Vec<u8> {
        self.world.endless.as_ref().map_or(Vec::new(), |e| {
            e.road
                .map_pixels(x as f64, y as f64, span as f64, n.min(400) as usize)
        })
    }

    /// The middle of the open world's continent, `[x, y]` m (empty off the open world).
    pub fn world_map_middle(&self) -> Vec<f32> {
        self.world
            .endless
            .as_ref()
            .and_then(|e| e.road.map_middle())
            .map_or(Vec::new(), |p| vec![p[0] as f32, p[1] as f32])
    }

    /// The marks over the open world's map of the `span` m square round `(x, y)`, six numbers each: kind (0
    /// highway, 1 river, 2 city, 3 town or village), from x, y, to x, y (m) and size. Their names, in the same
    /// order, come from `world_map_names`.
    pub fn world_map_marks(&self, x: f32, y: f32, span: f32) -> Vec<f32> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        e.road
            .map_marks(x as f64, y as f64, span as f64)
            .iter()
            .flat_map(|m| {
                [
                    m.kind as u8 as f32,
                    m.a[0] as f32,
                    m.a[1] as f32,
                    m.b[0] as f32,
                    m.b[1] as f32,
                    m.size as f32,
                ]
            })
            .collect()
    }

    /// The names of `world_map_marks`' marks, in the same order (empty for roads and rivers).
    pub fn world_map_names(&self, x: f32, y: f32, span: f32) -> Vec<String> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        e.road
            .map_marks(x as f64, y as f64, span as f64)
            .into_iter()
            .map(|m| m.name)
            .collect()
    }

    /// Endless mode: the roads within `r` m of `(x, y)` for the minimap, as runs of `[x, y]` pairs (every
    /// `stride` m), each run starting with a `[kind, 0]` pair where kind is -1 for the road being driven and -2 for
    /// a leg of a junction or a town street. Empty off Endless mode.
    pub fn endless_roads_near(&self, x: f32, y: f32, r: f32, stride: f32) -> Vec<f32> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        let (x, y, r2) = (x as f64, y as f64, (r as f64).powi(2));
        let every = ((stride as f64 / apex_spec::endless::STEP).round() as usize).max(1);
        let mut out = Vec::new();
        let mut add = |pts: &std::collections::VecDeque<apex_spec::endless::RoadPoint>,
                       kind: f32| {
            let mut open = false;
            for p in pts.iter().step_by(every) {
                let near = (p.pos[0] - x).powi(2) + (p.pos[1] - y).powi(2) <= r2;
                if near && !open {
                    out.extend([kind, 0.0]);
                }
                if near {
                    out.extend([p.pos[0] as f32, p.pos[1] as f32]);
                }
                open = near;
            }
        };
        add(e.road.road(), -1.0);
        for (line, _, _) in e.road.spurs() {
            add(line.points(), -2.0);
        }
        for (_, line, _) in e.road.streets() {
            add(line.points(), -2.0);
        }
        out
    }

    /// Endless mode: the places along the road from `s_from` to `s_to` m (villages, viewpoints, stalls, fuel,
    /// checkpoints, crossings), 5 numbers each: distance along the road, kind (`apex_spec::Feature` number), side
    /// (1 left, -1 right), length, and the biome index there. Empty off Endless mode.
    pub fn endless_places(&self, s_from: f32, s_to: f32) -> Vec<f32> {
        let Some(e) = self.world.endless.as_ref() else {
            return Vec::new();
        };
        let r = &e.road;
        r.places(s_from as f64, s_to as f64)
            .into_iter()
            .flat_map(|p| {
                let biome = r.at(p.s).map_or(0, |q| r.biome(q.pos[0], q.pos[1]) as u8);
                [
                    p.s as f32,
                    p.kind as u8 as f32,
                    p.side as f32,
                    p.len as f32,
                    biome as f32,
                ]
            })
            .collect()
    }

    /// Name of a biome by index, for the HUD.
    pub fn biome_name(index: u32) -> String {
        apex_spec::Biome::ALL
            .get(index as usize)
            .map_or("", |b| b.name())
            .to_string()
    }

    /// Endless mode's cinematic camera: film-style shots cut by an auto-director, with the film look. Only on the
    /// endless road (returns false and does nothing elsewhere); off again when the road is left.
    pub fn set_cinematic(&mut self, on: bool, seed: u32) -> bool {
        let w = &mut self.world;
        if w.endless.is_none() || !on {
            w.cinema = None;
            w.camera_ready = false;
            return false;
        }
        if w.cinema.is_none() {
            w.cinema = Some(cinema::Director::body(seed));
        }
        true
    }

    /// The cinematic shot now: `[cuts so far, shot, why it cut]` as text ("" when off), so the page can time
    /// titles and the letterbox to the cuts.
    pub fn cinematic_shot(&self) -> String {
        self.world.cinema.as_ref().map_or(String::new(), |d| {
            format!("{}:{}:{}", d.cuts, d.shot.name(), d.reason)
        })
    }

    /// Go back to drawing the track after Endless mode.
    pub fn clear_endless(&mut self) {
        self.world.set_endless(&mut self.renderer, None);
        if let Some(t) = &mut self.world.traffic {
            t.set(&[], 0.0);
        }
    }

    /// Place Endless mode's traffic from the physics worker: 8 numbers a vehicle (see `apex-web-sim`'s
    /// `SimCore::traffic_state`).
    pub fn set_traffic(&mut self, state: &[f32]) {
        let time = self.world.time_s;
        let view = self.world.traffic.get_or_insert_with(|| {
            apex_render::traffic::TrafficView::new(&mut self.renderer, &self.device)
        });
        view.set(state, time);
    }

    /// Show a vehicle file (JSON) on the garage turntable, in place of the world.
    pub fn set_showroom(&mut self, json: &str) -> Result<(), JsError> {
        let spec = apex_spec::parse_vehicle(json).map_err(|e| JsError::new(&e.to_string()))?;
        self.world
            .set_showroom(&mut self.renderer, &self.device, &spec)
            .map_err(|e| JsError::new(&e))
    }

    /// Go back to drawing the world.
    pub fn clear_showroom(&mut self) {
        self.world.clear_showroom(&mut self.renderer);
    }

    /// Turn the turntable car by a drag, in radians.
    pub fn turn_showroom(&mut self, dx: f32, dy: f32) {
        self.world.turn_showroom(dx, dy);
    }

    /// Point the turntable camera from a set angle (radians round and above the car).
    pub fn view_showroom(&mut self, yaw: f32, pitch: f32) {
        if let Some(s) = &mut self.world.showroom {
            s.yaw = yaw;
            s.pitch = pitch.clamp(0.02, 1.3);
            s.idle = 0.0;
        }
    }

    /// Move the turntable camera in on one part of the car ("engine", "tyres", "wing", ...), or back out to the
    /// whole car with "".
    pub fn focus_showroom(&mut self, part: &str) {
        if let Some(s) = &mut self.world.showroom {
            s.focus_part(part);
        }
    }

    /// Where the turntable car should sit: the centre and size of a box, as shares of the canvas (y down).
    pub fn frame_showroom(&mut self, cx: f32, cy: f32, w: f32, h: f32) {
        if let Some(s) = &mut self.world.showroom {
            s.frame = [cx, cy, w, h];
        }
    }

    /// Switch to another vehicle file (JSON), e.g. the garage's current build.
    pub fn set_vehicle(&mut self, json: &str) -> Result<(), JsError> {
        let spec = apex_spec::parse_vehicle(json).map_err(|e| JsError::new(&e.to_string()))?;
        self.world
            .set_vehicle(&mut self.renderer, &self.device, &spec)
            .map_err(|e| JsError::new(&e))
    }

    /// Draw one frame at the canvas's current size. `dt` is the time since the last frame, s.
    /// Returns the resolution the world was drawn at, as `[width, height]`.
    pub fn frame(&mut self, width: u32, height: u32, dt: f32) -> Vec<u32> {
        let (width, height) = (width.max(1), height.max(1));
        if width != self.config.width || height != self.config.height {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
        let step = dt.clamp(0.0, 0.1);
        self.world.time_s += step;
        // The eye adapts over real time (a dt of 0 would snap the exposure every frame).
        self.renderer.set_frame_dt(step.max(1e-3));
        self.world.aspect = width as f32 / height as f32;
        self.world.fov_deg = self.style.fov_deg;
        self.world.update_showroom(step);
        self.world.update_endless(&mut self.renderer, &self.device);
        self.world.update_camera(step);
        let (mut outdoor, atmo) = atmosphere::apply(&self.style, &self.world.conditions);
        if self.world.particles.effects == Effects::Off {
            // The quality governor (or the player) turned effects off: no streak or trail taps either.
            outdoor.streaks = 0.0;
            outdoor.trails = 0.0;
        }
        self.world.atmosphere = atmo;
        self.world.sun = Vec3::from(outdoor.sun_dir());
        let (mut film, cut) = self.world.film;
        if self.world.particles.effects == Effects::Off {
            // The quality governor (or the player) turned effects off: keep the cheap grade and flare, drop the
            // blur taps.
            film.dof = 0.0;
            film.blur = 0.0;
        }
        self.renderer.set_film(film, cut);
        // Speed blur is a few taps a pixel: off with the other blurs when effects are off.
        self.renderer
            .set_speed_blur(if self.world.particles.effects == Effects::Off {
                0.0
            } else {
                self.world.speed_blur()
            });
        self.world.update_particles(step);
        self.world.update_flow(step);
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return vec![0, 0];
            }
            _ => return vec![0, 0],
        };
        let view = texture.texture.create_view(&Default::default());
        let scene = self.world.scene(&self.renderer);
        // The garage is indoors: a dark backdrop and no haze, in whatever look the player picked.
        let indoor;
        let style = if let Some(room) = &self.world.showroom {
            // A studio key light that follows the camera (from above, a little to its left), so the side of
            // the car you look at is always lit, with plenty of fill and a touch more colour.
            indoor = StyleDials {
                sky_top: "#1a2130".into(),
                sky_horizon: "#3a4458".into(),
                fog_density: 0.0,
                sun_azimuth_deg: room.yaw.to_degrees() + 35.0,
                sun_elevation_deg: 48.0,
                sun_color: "#fffaf0".into(),
                ambient: self.style.ambient.max(0.62),
                saturation: self.style.saturation.max(1.0) + 0.15,
                contrast: self.style.contrast.max(1.0) + 0.05,
                ..self.style.clone()
            };
            &indoor
        } else {
            &outdoor
        };
        let coarser;
        let pixel = self
            .pixel_floor
            .max(style.pixel_size + self.pixel_step)
            .min(16);
        let style = if pixel > style.pixel_size {
            coarser = StyleDials {
                pixel_size: pixel,
                ..style.clone()
            };
            &coarser
        } else {
            style
        };
        let info = self.renderer.render(
            &self.device,
            &self.queue,
            &view,
            width,
            height,
            &scene,
            style,
        );
        self.queue.present(texture);
        vec![info.low_res.0, info.low_res.1]
    }
}

/// Builds the endless world's meshes in a worker, from the same seed and junctions as the page's world (see
/// `Game::endless_remote`).
#[wasm_bindgen]
pub struct WorldWorker {
    builder: apex_render::endless::WorldBuilder,
}

#[wasm_bindgen]
impl WorldWorker {
    #[wasm_bindgen(constructor)]
    pub fn new(seed: u32) -> WorldWorker {
        WorldWorker {
            builder: apex_render::endless::WorldBuilder::world(seed as u64),
        }
    }

    /// Build one job (`[kind, a, b, c, version]`) with the junctions `forks` (`[id, branch]` pairs) and the car at
    /// `car` (`[x, y, s]`). The packed meshes, or empty when it cannot be built.
    pub fn build(&mut self, job: &[f64], forks: &[f64], car: &[f64]) -> Vec<u8> {
        let (Some(j), [x, y, s]) = (apex_render::endless::Job::from_f64s(job), car) else {
            return Vec::new();
        };
        let forks: Vec<(i64, bool)> = forks
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| (f[0] as i64, f[1] > 0.5))
            .collect();
        // The result carries the version of the road it was built on, which the page checks against its own.
        self.builder
            .build(j, &forks, [*x, *y, *s])
            .map_or(Vec::new(), |b| b.encode())
    }
}

/// How much of a frame the endless world's land may take to build, ms.
const TILE_MS: f64 = 3.0;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
extern "C" {
    /// The page's (or worker's) clock, ms.
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn now_ms() -> f64;
}

#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> f64 {
    use std::time::Instant;
    thread_local! {
        static START: Instant = Instant::now();
    }
    START.with(|s| s.elapsed().as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod rig_tests {
    use super::*;

    #[test]
    fn the_tv_camera_keeps_its_spot_until_the_car_has_gone_by() {
        let spots = [Vec3::new(0.0, 0.0, 4.0), Vec3::new(150.0, 0.0, 4.0)];
        assert_eq!(
            pick_tv_spot(&spots, Vec3::new(10.0, 5.0, 0.0), None),
            Some(0)
        );
        // Past halfway but still close to the first camera: no cut yet.
        assert_eq!(
            pick_tv_spot(&spots, Vec3::new(65.0, 0.0, 0.0), Some(0)),
            Some(0)
        );
        // Gone by: cut to the nearest.
        assert_eq!(
            pick_tv_spot(&spots, Vec3::new(120.0, 0.0, 0.0), Some(0)),
            Some(1)
        );
        assert_eq!(pick_tv_spot(&[], Vec3::ZERO, None), None);
    }

    #[test]
    fn remote_motion_estimates_wheel_spin_steer_and_braking() {
        let spec = apex_spec::parse_vehicle(F1_2025).unwrap();
        let dims = CarDims::from_spec(&spec).unwrap();
        let mut m = RemoteMotion::default();
        let dt = 1.0 / 60.0;
        let mut pos = Vec3::ZERO;
        let mut yaw = 0.0f32;
        // Cruise at 20 m/s while turning gently left.
        for _ in 0..30 {
            let rot = Quat::from_rotation_z(yaw);
            m.update(pos, rot, &dims, dt);
            pos += rot * Vec3::X * (20.0 * dt);
            yaw += 0.6 * dt;
        }
        assert!(m.spin_f > 0.0 && m.spin_r > 0.0);
        assert!(m.steer > 0.02, "expected left steer, got {}", m.steer);
        assert!(m.braking < 0.05);
        // Brake hard from 20 m/s down to 10 m/s.
        let mut speed = 20.0f32;
        for _ in 0..30 {
            speed = (speed - 12.0 * dt).max(5.0);
            let rot = Quat::from_rotation_z(yaw);
            pos += rot * Vec3::X * (speed * dt);
            m.update(pos, rot, &dims, dt);
        }
        assert!(m.braking > 0.25, "expected braking glow, got {}", m.braking);
    }
}
