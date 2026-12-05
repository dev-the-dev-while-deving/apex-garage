//! Drives the MX-5 round the test loop with the physics engine and renders it with the pixel renderer.
//!
//! ```text
//! cargo run --release -p apex-render --example test_lap -- <out-dir> [preset ...]
//! ```
//!
//! Writes one still per preset (`<preset>.png`) and an animated lap clip (`lap.gif`) using the first preset.
//! Needs a GPU; on a machine without one, a software Vulkan driver such as lavapipe works.

use apex_render::headless::Headless;
use apex_render::{
    car_items, scenery_items, track_mesh, Camera, CarDims, CarLook, CarMeshes, CarPose, Scene,
    StyleDials, WheelPose,
};
use apex_sim::{Controls, Environment, Mode, TrackGround, VehicleId, World};
use glam::{Quat, Vec3};

const FPS: f64 = 30.0;

/// A simple robot driver: pure pursuit on the centreline, and a speed limit from the curvature ahead.
struct Robot {
    line: Vec<apex_spec::CentrePoint>,
    index: usize,
}

impl Robot {
    fn controls(&mut self, world: &World, car: VehicleId) -> Controls {
        let v = world.vehicle(car);
        let p = v.body.pos;
        let n = self.line.len();
        // Advance the nearest point along the line.
        let dist = |i: usize| {
            let q = self.line[i % n].pos;
            (q[0] - p.x).hypot(q[1] - p.y)
        };
        let mut best = self.index;
        for k in 0..60 {
            if dist(self.index + k) < dist(best) {
                best = self.index + k;
            }
        }
        self.index = best % n;
        let speed = v.forward_speed();
        let ahead = (6.0 + 0.45 * speed) / 2.0;
        let target = self.line[(self.index + ahead as usize) % n].pos;
        let fwd = v.forward();
        let (dx, dy) = (target[0] - p.x, target[1] - p.y);
        let heading = fwd.y.atan2(fwd.x);
        let alpha = (dy.atan2(dx) - heading + std::f64::consts::PI)
            .rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        let wheelbase = v.params.wheelbase;
        let delta = (2.0 * wheelbase * alpha.sin() / (dx.hypot(dy)).max(1.0)).atan();
        // Corner speed from the tightest curvature over the braking distance ahead.
        let look = (20.0 + speed * speed / 12.0) / 2.0;
        let k = (0..look as usize)
            .map(|i| self.line[(self.index + i) % n].curvature.abs())
            .fold(0.0, f64::max);
        let limit = (0.7 * 9.81 / k.max(1e-4)).sqrt().min(45.0);
        let err = limit - speed;
        Controls {
            throttle: (err * 0.4).clamp(0.0, 1.0),
            brake: (-err * 0.15).clamp(0.0, 1.0),
            steer: (delta / v.params.max_steer).clamp(-1.0, 1.0),
            ..Default::default()
        }
    }
}

/// The car's pose for the renderer, from the physics state.
fn pose(world: &World, car: VehicleId, spin: &[f32; 4]) -> CarPose {
    let v = world.vehicle(car);
    let b = &v.body;
    let wheels = std::array::from_fn(|i| {
        let c = &v.params.corners[i];
        let w = &v.wheels[i];
        let centre = c.mount - apex_sim::DVec3::Z * (c.suspension.travel - w.compression);
        WheelPose {
            centre: centre.as_vec3(),
            spin: spin[i],
            steer: w.steer as f32,
        }
    });
    CarPose {
        position: b.pos.as_vec3(),
        rotation: Quat::from_xyzw(
            b.rot.x as f32,
            b.rot.y as f32,
            b.rot.z as f32,
            b.rot.w as f32,
        ),
        wheels,
        ground_z: world.ground.sample(b.pos.x, b.pos.y).height as f32,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::PathBuf::from(
        args.first()
            .map(String::as_str)
            .unwrap_or("target/test-lap"),
    );
    let presets: Vec<String> = if args.len() > 1 {
        args[1..].to_vec()
    } else {
        apex_render::PRESETS
            .iter()
            .map(|(n, _)| n.to_string())
            .collect()
    };
    std::fs::create_dir_all(&out).expect("create output directory");

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec = apex_spec::parse_vehicle(
        &std::fs::read_to_string(root.join("vehicles/mx5-nd2.json")).unwrap(),
    )
    .unwrap();
    let track =
        apex_spec::parse_track(
            // APEX_TRACK picks another track file, e.g. tracks/hill-loop.json.
            &std::fs::read_to_string(root.join(
                std::env::var("APEX_TRACK").unwrap_or_else(|_| "tracks/test-loop.json".into()),
            ))
            .unwrap(),
        )
        .unwrap();

    let mut gpu = Headless::new().expect("no GPU adapter found");
    eprintln!(
        "GPU: {} ({:?})",
        gpu.adapter_info.name, gpu.adapter_info.backend
    );
    let track_id = gpu.renderer.add_mesh(&gpu.device, &track_mesh(&track));
    let (boxes, _wheels, cones) = (
        gpu.renderer.box_mesh(),
        gpu.renderer.wheel_mesh(),
        gpu.renderer.cone_mesh(),
    );
    let scenery = scenery_items(&track, boxes, cones);
    let dims = CarDims::from_spec(&spec).expect("vehicle has body and tyres");
    let look = CarLook::default();
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &dims);

    let line = track.centreline(2.0);
    let start = line[0];
    let mut world = World::new(Box::new(TrackGround::new(&track)), Environment::default());
    let car = world
        .add_spec(
            &spec,
            Mode::Fun,
            start.pos[0],
            start.pos[1],
            start.dir[1].atan2(start.dir[0]),
        )
        .unwrap();
    let mut robot = Robot { line, index: 0 };
    let mut spin = [0.0f32; 4];

    let frame = |world: &World, spin: &[f32; 4], camera: Camera| {
        let mut items = vec![apex_render::DrawItem {
            mesh: track_id,
            model: glam::Mat4::IDENTITY,
            color: [1.0; 4],
        }];
        items.extend(scenery.iter().copied());
        items.extend(car_items(&dims, &pose(world, car, spin), &look, &meshes));
        Scene {
            camera,
            items,
            ..Default::default()
        }
    };
    let chase = |world: &World| {
        let v = world.vehicle(car);
        let f = v.forward();
        Camera::chase(
            v.body.pos.as_vec3(),
            Vec3::new(f.x as f32, f.y as f32, 0.0),
            7.5,
            2.6,
        )
    };

    // Drive for 40 s, recording a clip of the lap and stills at a few moments.
    let style0 = StyleDials::preset(&presets[0]).expect("unknown preset");
    let (gw, gh) = (640, 360);
    let mut gif_frames = Vec::new();
    let mut stills = Vec::new();
    let total = (40.0 * FPS) as usize;
    let mut cam = chase(&world);
    for f in 0..total {
        let c = robot.controls(&world, car);
        world.set_controls(car, c);
        world.step(1.0 / FPS);
        for (i, w) in world.vehicle(car).wheels.iter().enumerate() {
            spin[i] = (spin[i] + (w.omega / FPS) as f32) % std::f32::consts::TAU;
        }
        // Ease the camera towards its chase position, as a game camera would.
        let target = chase(&world);
        cam.eye = cam.eye.lerp(target.eye, 0.2);
        cam.target = cam.target.lerp(target.target, 0.35);
        if f % 2 == 0 && f >= 30 && gif_frames.len() < 300 {
            let (px, _) = gpu.render(gw, gh, &frame(&world, &spin, cam), &style0);
            gif_frames.push(px);
        }
        if [150, 420, 700].contains(&f) {
            stills.push(frame(&world, &spin, cam));
        }
    }
    let t = world.vehicle(car).telemetry();
    eprintln!(
        "after {:.0} s: {:.0} km/h, gear {}, x {:.0} y {:.0}",
        t.time_s, t.speed_kmh, t.gear, t.position[0], t.position[1]
    );

    for name in &presets {
        let style = StyleDials::preset(name).expect("unknown preset");
        for (k, scene) in stills.iter().enumerate() {
            let (px, info) = gpu.render(1280, 720, scene, &style);
            let path = out.join(format!("{name}-{k}.png"));
            image::save_buffer(&path, &px, 1280, 720, image::ExtendedColorType::Rgba8).unwrap();
            if k == 0 {
                eprintln!(
                    "{name}: low-res {:?}, {} draw calls, {} instances",
                    info.low_res, info.draw_calls, info.instances
                );
            }
        }
    }

    let file = std::fs::File::create(out.join("lap.gif")).unwrap();
    let mut enc = image::codecs::gif::GifEncoder::new_with_speed(file, 10);
    enc.set_repeat(image::codecs::gif::Repeat::Infinite)
        .unwrap();
    for px in gif_frames {
        let img = image::RgbaImage::from_raw(gw, gh, px).unwrap();
        enc.encode_frame(image::Frame::from_parts(
            img,
            0,
            0,
            image::Delay::from_numer_denom_ms(66, 1),
        ))
        .unwrap();
    }
    eprintln!("wrote {}", out.display());
}
