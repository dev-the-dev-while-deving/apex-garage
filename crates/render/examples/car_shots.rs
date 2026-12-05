//! Close-up stills of a car from several angles, for checking the body shape and the ghost look.
//!
//! ```text
//! cargo run --release -p apex-render --example car_shots -- <out-dir> [vehicle.json]
//! ```
//!
//! Writes `car-front.png`, `car-side.png`, `car-rear.png`, `car-three-quarter.png`, `car-close.png` and
//! `car-ghost.png`.
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use std::path::PathBuf;

use apex_render::headless::Headless;
use apex_render::*;
use glam::{Mat4, Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("car-shots"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or(root.join("vehicles/mx5-nd2.json"));
    let spec = apex_spec::parse_vehicle(&std::fs::read_to_string(file).unwrap()).unwrap();
    let d = CarDims::from_spec(&spec).unwrap();
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &d);
    std::fs::create_dir_all(&out).unwrap();

    let wheel = |x: f32, y: f32| WheelPose {
        centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
        spin: 0.3,
        steer: 0.0,
    };
    let (front, rear) = (d.cg_to_front, d.cg_to_front - d.wheelbase);
    let half = d.width * 0.43;
    let pose = CarPose {
        position: Vec3::new(0.0, 0.0, d.cg_height),
        rotation: Quat::IDENTITY,
        wheels: [
            wheel(front, half),
            wheel(front, -half),
            wheel(rear, half),
            wheel(rear, -half),
        ],
        ground_z: 0.0,
    };
    let ground = DrawItem {
        mesh: meshes.boxes,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(80.0, 80.0, 0.1),
            Quat::IDENTITY,
            Vec3::new(0.0, 0.0, -0.05),
        ),
        color: [0.32, 0.33, 0.36, 1.0],
    };
    let style = StyleDials::preset("clean").unwrap();
    let shots = [
        ("front", Vec3::new(6.5, 0.0, 1.2)),
        ("side", Vec3::new(0.0, -7.5, 1.0)),
        ("rear", Vec3::new(-6.5, 0.0, 1.4)),
        ("three-quarter", Vec3::new(4.5, -5.0, 2.0)),
        ("close", Vec3::new(3.0, -3.2, 1.3)),
    ];
    for (name, eye) in shots {
        let mut items = vec![ground];
        items.extend(car_items(&d, &pose, &CarLook::default(), &meshes));
        let scene = Scene {
            camera: Camera {
                eye,
                target: Vec3::new(0.0, 0.0, 0.5),
                ..Default::default()
            },
            items,
            ..Default::default()
        };
        save(
            &mut gpu,
            &scene,
            &style,
            out.join(format!("car-{name}.png")),
        );
    }
    // A ghost next to a solid car.
    let mut items = vec![ground];
    items.extend(car_items(&d, &pose, &CarLook::default(), &meshes));
    let mut ghost_pose = pose;
    ghost_pose.position.y -= 2.4;
    let ghost = CarLook {
        ghost: true,
        ..Default::default()
    };
    items.extend(car_items(&d, &ghost_pose, &ghost, &meshes));
    let scene = Scene {
        camera: Camera {
            eye: Vec3::new(5.5, -7.0, 2.4),
            target: Vec3::new(0.0, -1.2, 0.5),
            ..Default::default()
        },
        items,
        ..Default::default()
    };
    save(&mut gpu, &scene, &style, out.join("car-ghost.png"));
    println!("wrote {}", out.display());
}

fn save(gpu: &mut Headless, scene: &Scene, style: &StyleDials, path: PathBuf) {
    let (w, h) = (960, 540);
    let (px, _) = gpu.render(w, h, scene, style);
    image::save_buffer(path, &px, w, h, image::ExtendedColorType::Rgba8).unwrap();
}
