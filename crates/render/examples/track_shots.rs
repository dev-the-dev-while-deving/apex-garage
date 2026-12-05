//! Stills of a track with a parked car, for checking barriers, gravel traps and bridges.
//!
//! ```text
//! cargo run --release -p apex-render --example track_shots -- <out-dir> <track.json> [s:metres ...]
//! ```
//!
//! For each distance along the lap `s`, writes `<id>-<s>.png` (a chase view at that point) and `<id>-<s>-high.png`
//! (from above and behind).
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use apex_render::headless::Headless;
use apex_render::*;
use glam::{Mat4, Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::PathBuf::from(
        args.first()
            .map(String::as_str)
            .unwrap_or("target/track-shots"),
    );
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = args
        .get(1)
        .cloned()
        .unwrap_or("tracks/test-loop.json".into());
    let track =
        apex_spec::parse_track(&std::fs::read_to_string(root.join(&file)).unwrap()).unwrap();
    let spots: Vec<f64> = args.iter().skip(2).filter_map(|a| a.parse().ok()).collect();
    std::fs::create_dir_all(&out).unwrap();

    let spec = apex_spec::parse_vehicle(
        &std::fs::read_to_string(root.join("vehicles/mx5-nd2.json")).unwrap(),
    )
    .unwrap();
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let track_id = gpu.renderer.add_mesh(&gpu.device, &track_mesh(&track));
    let (boxes, cones) = (gpu.renderer.box_mesh(), gpu.renderer.cone_mesh());
    let scenery = scenery_items(&track, boxes, cones);
    let dims = CarDims::from_spec(&spec).unwrap();
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &dims);
    let line = track.centreline(2.0);
    let style =
        StyleDials::preset(&std::env::var("APEX_PRESET").unwrap_or("clean".into())).unwrap();

    let base = |extra: Vec<DrawItem>, camera: Camera| {
        let mut items = vec![DrawItem {
            mesh: track_id,
            model: Mat4::IDENTITY,
            color: [1.0; 4],
        }];
        items.extend(scenery.iter().copied());
        items.extend(extra);
        Scene {
            camera,
            items,
            ..Default::default()
        }
    };
    let save = |name: String, scene: &Scene, gpu: &mut Headless| {
        let (px, _) = gpu.render(1280, 720, scene, &style);
        image::save_buffer(
            out.join(&name),
            &px,
            1280,
            720,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        eprintln!("wrote {name}");
    };

    for s in spots {
        let p = line[((s / 2.0) as usize).min(line.len() - 1)];
        let fwd = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
        let pos = Vec3::new(
            p.pos[0] as f32,
            p.pos[1] as f32,
            p.z as f32 + dims.cg_height,
        );
        let rot = Quat::from_rotation_z(fwd.y.atan2(fwd.x));
        let wheel = |x: f32, y: f32| WheelPose {
            centre: Vec3::new(x, y, dims.tyre_radius - dims.cg_height),
            spin: 0.0,
            steer: 0.0,
        };
        let half = dims.width * 0.43;
        let (front, rear) = (dims.cg_to_front, dims.cg_to_front - dims.wheelbase);
        let pose = CarPose {
            position: pos,
            rotation: rot,
            wheels: [
                wheel(front, half),
                wheel(front, -half),
                wheel(rear, half),
                wheel(rear, -half),
            ],
            ground_z: p.z as f32,
        };
        let car = car_items(&dims, &pose, &CarLook::default(), &meshes);
        save(
            format!("{}-{s:.0}.png", track.id),
            &base(car.clone(), Camera::chase(pos, fwd, 9.0, 3.0)),
            &mut gpu,
        );
        let high = Camera {
            eye: pos - fwd * 45.0 + Vec3::Z * 30.0,
            target: pos + fwd * 25.0,
            ..Camera::chase(pos, fwd, 9.0, 3.0)
        };
        save(
            format!("{}-{s:.0}-high.png", track.id),
            &base(car, high),
            &mut gpu,
        );
    }
}
