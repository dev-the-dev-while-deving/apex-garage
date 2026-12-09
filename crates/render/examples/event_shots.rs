//! Stills of the first hairpin flight on the endless road: from the car before a hairpin, and from above.
//!
//! ```text
//! cargo run --release -p apex-render --example hairpin_shots -- <out-dir> [seed]
//! ```
//!
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use std::path::PathBuf;

use apex_render::headless::Headless;
use apex_render::*;
use apex_spec::endless::Feature;
use glam::{Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("event-shots"));
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2024);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec = apex_spec::parse_vehicle(
        &std::fs::read_to_string(root.join("vehicles/mx5-nd2.json")).unwrap(),
    )
    .unwrap();
    let d = CarDims::from_spec(&spec).unwrap();
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &d);
    std::fs::create_dir_all(&out).unwrap();
    let style = StyleDials::preset("arcade").unwrap();
    let mut world = EndlessScene::new(seed);
    world.road.ensure(40_000.0);
    let cross = world
        .road
        .features(0.0, 40_000.0)
        .into_iter()
        .find(|f| f.1 == Feature::Crossing)
        .map(|f| f.0)
        .unwrap();
    let pin = world
        .road
        .features(0.0, 40_000.0)
        .into_iter()
        .find(|f| f.1 == Feature::Hairpin)
        .map(|f| f.0)
        .unwrap();
    let cows_at = 1500.0;
    let rocks_at = pin - 160.0;
    println!("crossing at {cross:.0}, rocks at {rocks_at:.0}");
    // Cows ambling across, rocks in a lane, a train on the crossing: as the physics worker sends them.
    let mut traffic = apex_render::traffic::TrafficView::new(&mut gpu.renderer, &gpu.device);
    let mut state = Vec::new();
    let mut put = |s: f64, lat: f64, turn: f64, kind: u8, paint: u8| {
        let q = world.road.at(s).unwrap();
        let left = [-q.dir[1], q.dir[0]];
        state.extend_from_slice(&[
            (q.pos[0] + left[0] * lat) as f32,
            (q.pos[1] + left[1] * lat) as f32,
            q.z as f32,
            (q.dir[1].atan2(q.dir[0]) + turn) as f32,
            kind as f32,
            paint as f32,
            0.0,
            0.0,
        ]);
    };
    let quarter = std::f64::consts::FRAC_PI_2;
    put(cows_at, 1.5, quarter, 5, 0);
    put(cows_at + 4.0, -1.0, quarter + 0.3, 5, 1);
    put(cows_at + 7.0, 3.8, quarter - 0.2, 5, 0);
    put(rocks_at, -1.6, 0.4, 6, 0);
    put(rocks_at + 3.0, -3.0, 1.7, 6, 2);
    put(rocks_at + 5.5, -0.6, 2.9, 6, 1);
    for i in 0..7 {
        let x = 5.0 - 7.0 - i as f64 * 15.0;
        put(cross, x, quarter, if i == 0 { 7 } else { 8 }, 0);
    }
    drop(put);
    traffic.set(&state, 0.0);
    for (name, at, cam) in [
        ("cows", cows_at - 12.0, 0),
        ("train", cross - 40.0, 0),
        ("train-side", cross - 10.0, 2),
        ("rockfall", rocks_at - 10.0, 0),
    ] {
        let p = world.road.at(at).unwrap();
        let car = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32 + d.cg_height);
        while world.update(&mut gpu.renderer, &gpu.device, car, 400) > 0 {}
        let fwd = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
        let heading = p.dir[1].atan2(p.dir[0]) as f32;
        let wheel = |x: f32, y: f32| WheelPose {
            centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
            spin: 0.0,
            steer: 0.0,
        };
        let (front, rear, half) = (d.cg_to_front, d.cg_to_front - d.wheelbase, d.width * 0.43);
        let pose = CarPose {
            position: car,
            rotation: Quat::from_rotation_z(heading),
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
        traffic.items(&mut items);
        items.extend(car_items(&d, &pose, &CarLook::default(), &meshes));
        let camera = match cam {
            0 => Camera::chase(car, fwd, 7.5, 2.6),
            1 => Camera::chase(car, fwd, 90.0, 80.0),
            // From the drop-off side, looking back up across the stack.
            _ => {
                let side = Vec3::new(-fwd.y, fwd.x, 0.0);
                Camera::chase(car, side, 110.0, 45.0)
            }
        };
        let scene = Scene {
            camera,
            items,
            ..Default::default()
        };
        let (w, h) = (960, 540);
        let (px, _) = gpu.render(w, h, &scene, &style);
        image::save_buffer(
            out.join(format!("event-{name}.png")),
            &px,
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
