//! Stills of each car's engine under its open lid, stock and with each engine upgrade, for checking the engine
//! models and where they sit.
//!
//! ```text
//! cargo run --release -p apex-render --example engine_shots -- <out-dir> vehicles/*.json
//! ```
//!
//! Writes `<car>-<dress>.png` and `<car>-shut.png`. Needs a GPU, or a software Vulkan driver such as lavapipe.

use std::path::PathBuf;

use apex_render::engines::EngineDress;
use apex_render::headless::Headless;
use apex_render::*;
use glam::{Mat4, Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(&args[0]);
    std::fs::create_dir_all(&out).unwrap();
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let style = StyleDials::preset("arcade").unwrap();
    for file in &args[1..] {
        let spec = apex_spec::parse_vehicle(&std::fs::read_to_string(file).unwrap()).unwrap();
        let name = PathBuf::from(file)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        for (tag, dress, open) in [
            ("shut", EngineDress::Stock, 0.0),
            ("stock", EngineDress::Stock, 1.0),
            ("tune", EngineDress::Tune, 1.0),
            ("turbo", EngineDress::Turbo, 1.0),
        ] {
            let mut d = CarDims::from_spec(&spec).unwrap();
            d.fitted.engine = dress;
            let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &d);
            let Some(e) = meshes.engine else { break };
            if tag == "shut" {
                eprintln!(
                    "{name}: front axle {:.2} rear {:.2} lid {:?} place {:?}",
                    d.cg_to_front,
                    d.cg_to_front - d.wheelbase,
                    e.bay.lid,
                    e.bay.place.w_axis
                );
            }
            let wheel = |x: f32, y: f32| WheelPose {
                centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
                spin: 0.0,
                steer: 0.0,
            };
            let (front, rear) = (d.cg_to_front, d.cg_to_front - d.wheelbase);
            let half = d.width * 0.43;
            let pose = CarPose {
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                wheels: [
                    wheel(front, half),
                    wheel(front, -half),
                    wheel(rear, half),
                    wheel(rear, -half),
                ],
                ground_z: -d.cg_height,
            };
            let mut items = vec![DrawItem {
                mesh: meshes.boxes,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(60.0, 60.0, 0.1),
                    Quat::IDENTITY,
                    Vec3::new(0.0, 0.0, -d.cg_height - 0.05),
                ),
                color: [0.3, 0.32, 0.38, 1.0],
            }];
            items.extend(car_items_open(
                &d,
                &pose,
                &CarLook::default(),
                &meshes,
                open,
                1.0,
            ));
            let target = e.bay.place.transform_point3(Vec3::new(0.0, 0.0, 0.3));
            // As the garage sees it (crates/web/src/lib.rs part_view).
            let (yaw, pitch) = if e.bay.lid.front_lifts {
                (0.6f32, 0.68f32)
            } else {
                (std::f32::consts::PI - 0.6, 0.75)
            };
            let eye = target
                + Vec3::new(
                    pitch.cos() * yaw.cos(),
                    pitch.cos() * yaw.sin(),
                    pitch.sin(),
                ) * 2.6;
            let scene = Scene {
                camera: Camera {
                    eye,
                    target,
                    ..Default::default()
                },
                items,
                ..Default::default()
            };
            let (w, h) = (640, 400);
            let (px, _) = gpu.render(w, h, &scene, &style);
            image::save_buffer(
                out.join(format!("{name}-{tag}.png")),
                &px,
                w,
                h,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        }
    }
    println!("wrote {}", out.display());
}
