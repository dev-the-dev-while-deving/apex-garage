//! Stills of the first of each kind of place along the endless road (village, stall, filling station, checkpoint,
//! viewpoint, level crossing): from the car on the way in, and from above.
//!
//! ```text
//! cargo run --release -p apex-render --example place_shots -- <out-dir> [seed]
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
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("place-shots"));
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
    world.road.ensure(60_000.0);
    let places = world.road.places(0.0, 58_000.0);
    let mut shots: Vec<(String, f64, u8)> = Vec::new();
    for kind in [
        Feature::Village,
        Feature::Stall,
        Feature::Fuel,
        Feature::Checkpoint,
        Feature::Viewpoint,
        Feature::Crossing,
    ] {
        if let Some(p) = places.iter().find(|p| p.kind == kind) {
            let name = format!("{kind:?}").to_lowercase();
            println!("{name} at {:.0} side {}", p.s, p.side);
            shots.push((format!("{name}-road"), p.s - 35.0, 0));
            shots.push((format!("{name}-above"), p.s - 10.0, 1));
        }
    }
    // In order along the road: the scene forgets the road far behind the car.
    shots.sort_by(|a, b| a.1.total_cmp(&b.1));
    let traffic = apex_render::traffic::TrafficView::new(&mut gpu.renderer, &gpu.device);
    for (name, at, cam) in shots {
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
            1 => Camera::chase(car, fwd, 40.0, 25.0),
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
            out.join(format!("place-{name}.png")),
            &px,
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
