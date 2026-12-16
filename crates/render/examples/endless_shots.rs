//! Stills along the endless road, one per biome it passes through, and how long the land takes to build.
//!
//! ```text
//! cargo run --release -p apex-render --example endless_shots -- <out-dir> [seed]
//! ```
//!
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use std::path::PathBuf;
use std::time::Instant;

use apex_render::headless::Headless;
use apex_render::*;
use glam::{Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("endless-shots"));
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
    let mut seen = Vec::new();
    let mut s = 60.0;
    while seen.len() < apex_spec::Biome::ALL.len() && s < 120_000.0 {
        world.road.ensure(s + 2000.0);
        let p = world.road.at(s).unwrap();
        let biome = world.road.biome(p.pos[0], p.pos[1]);
        // A shot in the middle of each new biome, where lifted biomes are at their highest.
        let pure = |d: f64| {
            world.road.at(s + d).is_some_and(|q| {
                let b = world.road.biomes(q.pos[0], q.pos[1]);
                b.len() == 1 && b[0].0 == biome
            })
        };
        if seen.last() != Some(&biome)
            && pure(-400.0)
            && pure(0.0)
            && pure(400.0)
            && !seen.contains(&biome)
        {
            let car = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32 + d.cg_height);
            let t = Instant::now();
            let mut tiles = 0;
            while world.update(&mut gpu.renderer, &gpu.device, car, 400) > 0 {
                tiles += 1;
            }
            let full = t.elapsed();
            // Then one frame's work driving 40 m on.
            let p2 = world.road.at(s + 40.0).unwrap();
            let car2 = Vec3::new(
                p2.pos[0] as f32,
                p2.pos[1] as f32,
                p2.z as f32 + d.cg_height,
            );
            let t2 = Instant::now();
            let left = world.update(&mut gpu.renderer, &gpu.device, car2, 1);
            let step = t2.elapsed();
            let fwd = Vec3::new(p2.dir[0] as f32, p2.dir[1] as f32, 0.0);
            let heading = p2.dir[1].atan2(p2.dir[0]) as f32;
            let wheel = |x: f32, y: f32| WheelPose {
                centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
                spin: 0.0,
                steer: 0.0,
            };
            let (front, rear, half) = (d.cg_to_front, d.cg_to_front - d.wheelbase, d.width * 0.43);
            let pose = CarPose {
                position: car2,
                rotation: Quat::from_rotation_z(heading),
                wheels: [
                    wheel(front, half),
                    wheel(front, -half),
                    wheel(rear, half),
                    wheel(rear, -half),
                ],
                ground_z: p2.z as f32,
            };
            let mut items = Vec::new();
            world.items(&mut items);
            let draws = items.len();
            items.extend(car_items(&d, &pose, &CarLook::default(), &meshes));
            let name = format!("{biome:?}").to_lowercase();
            for (view, camera) in [
                ("chase", Camera::chase(car2, fwd, 7.5, 2.6)),
                ("high", Camera::chase(car2, fwd, 30.0, 14.0)),
            ] {
                let scene = Scene {
                    camera,
                    items: items.clone(),
                    ..Default::default()
                };
                let (w, h) = (960, 540);
                let (px, _) = gpu.render(w, h, &scene, &style);
                image::save_buffer(
                    out.join(format!("endless-{name}-{view}.png")),
                    &px,
                    w,
                    h,
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
            }
            println!(
                "{name:>7} at {s:>6.0} m: full view {full:.1?} ({tiles} passes), next tile {step:.1?} ({left} waiting), {draws} draw calls"
            );
            seen.push(biome);
        }
        s += 40.0;
    }
}
