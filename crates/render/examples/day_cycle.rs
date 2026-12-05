//! The same spot on the endless road through a whole evening and night, one frame every `step` hours, to check
//! that sunset, dusk, night and dawn blend without jumps. Writes `cycle-HHMM.png` per frame.
//!
//! ```text
//! cargo run --release -p apex-render --example day_cycle -- <out-dir> [from-hour] [to-hour] [step] [look] [weather]
//! ```
//!
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use std::path::PathBuf;

use apex_render::headless::Headless;
use apex_render::*;
use glam::{Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, d: f32| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("day-cycle"));
    let (from, to, step) = (arg(1, 16.0), arg(2, 31.0), arg(3, 0.5));
    let look = args.get(4).map(String::as_str).unwrap_or("arcade");
    let weather = Weather::from_name(args.get(5).map(String::as_str).unwrap_or("clear"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec = apex_spec::parse_vehicle(
        &std::fs::read_to_string(root.join("vehicles/mx5-nd2.json")).unwrap(),
    )
    .unwrap();
    let d = CarDims::from_spec(&spec).unwrap();
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &d);
    std::fs::create_dir_all(&out).unwrap();
    let base = StyleDials::preset(look).unwrap();
    let mut world = EndlessScene::new(2024);
    let s = 900.0;
    world.road.ensure(s + 2000.0);
    let p = world.road.at(s).unwrap();
    let car = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32 + d.cg_height);
    while world.update(&mut gpu.renderer, &gpu.device, car, 400) > 0 {}
    let fwd = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
    let rotation = Quat::from_rotation_z(p.dir[1].atan2(p.dir[0]) as f32);
    let wheel = |x: f32, y: f32| WheelPose {
        centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
        spin: 0.0,
        steer: 0.0,
    };
    let (front, rear, half) = (d.cg_to_front, d.cg_to_front - d.wheelbase, d.width * 0.43);
    let pose = CarPose {
        position: car,
        rotation,
        wheels: [
            wheel(front, half),
            wheel(front, -half),
            wheel(rear, half),
            wheel(rear, -half),
        ],
        ground_z: p.z as f32,
    };
    let mut items = Vec::new();
    world.items(&mut items);
    items.extend(car_items(&d, &pose, &CarLook::default(), &meshes));
    let mut hour = from;
    while hour <= to + 1e-3 {
        let (style, atmo) = atmosphere::apply(
            &base,
            &Conditions::new(Some(hour.rem_euclid(24.0)), weather),
        );
        let lamp = (atmo.lamps > 0.0).then(|| Lamp {
            position: car + rotation * Vec3::new(front + 0.5, 0.0, 0.62 - d.cg_height),
            direction: (rotation * Vec3::new(1.0, 0.0, -0.07)).normalize(),
            strength: atmo.lamps,
        });
        let scene = Scene {
            camera: Camera::chase(car, fwd, 7.5, 2.6),
            items: items.clone(),
            atmosphere: atmo,
            lamp,
            ..Default::default()
        };
        let (w, h) = (480, 270);
        let (px, _) = gpu.render(w, h, &scene, &style);
        let minutes = (hour.rem_euclid(24.0) * 60.0).round() as u32 % (24 * 60);
        let name = format!(
            "cycle-{:04.0}-{:02}{:02}.png",
            (hour - from) / step,
            minutes / 60,
            minutes % 60
        );
        image::save_buffer(out.join(name), &px, w, h, image::ExtendedColorType::Rgba8).unwrap();
        hour += step;
    }
}
