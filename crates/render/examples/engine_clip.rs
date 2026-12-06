//! Frames of the garage's engine reveal for one car: the camera moves in on the bonnet, the lid opens, then a
//! turbo kit drops onto the engine. Stitch them into a GIF to preview the animation.
//!
//! ```text
//! cargo run --release -p apex-render --example engine_clip -- <out-dir> vehicles/mx5-nd2.json
//! ```
//!
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use std::path::PathBuf;

use apex_render::engines::EngineDress;
use apex_render::headless::Headless;
use apex_render::*;
use glam::{Mat4, Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(&args[0]);
    std::fs::create_dir_all(&out).unwrap();
    let spec = apex_spec::parse_vehicle(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let style = StyleDials::preset("arcade").unwrap();
    let mut d = CarDims::from_spec(&spec).unwrap();
    let stock = CarMeshes::new(&mut gpu.renderer, &gpu.device, &d);
    d.fitted.engine = EngineDress::Turbo;
    let turbo = CarMeshes::new(&mut gpu.renderer, &gpu.device, &d);
    let bay = stock.engine.expect("this car has no modelled engine").bay;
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
    let ahead = if bay.lid.front_lifts { 1.0 } else { -1.0 };
    let whole = (
        Vec3::new(front - d.wheelbase / 2.0, 0.0, 0.0),
        Vec3::new(5.0 * ahead, -4.0, 2.2),
    );
    let at = bay.place.transform_point3(Vec3::new(0.0, 0.0, 0.25));
    let close = (at, at + Vec3::new(1.7 * ahead, 1.2, 1.9));
    let ease = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // 0-24 camera in, 24-48 lid opens, 48-56 hold, 56-76 the turbo drops in, 76-90 hold.
    for f in 0..90 {
        let cam = ease(f as f32 / 24.0);
        let open = ease((f as f32 - 24.0) / 24.0);
        let (meshes, fit) = if f < 56 {
            (&stock, 1.0)
        } else {
            (&turbo, ease((f as f32 - 56.0) / 20.0))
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
            meshes,
            open,
            fit,
        ));
        let scene = Scene {
            camera: Camera {
                eye: whole.0.lerp(close.0, cam) + whole.1.lerp(close.1, cam),
                target: whole.0.lerp(close.0, cam),
                ..Default::default()
            },
            items,
            ..Default::default()
        };
        let (w, h) = (640, 400);
        let (px, _) = gpu.render(w, h, &scene, &style);
        image::save_buffer(
            out.join(format!("f{f:03}.png")),
            &px,
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
    println!("wrote {}", out.display());
}
