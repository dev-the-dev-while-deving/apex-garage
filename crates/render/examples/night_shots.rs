//! Night stills of a track: the player's car with its lights on and a rival ahead, in a look of your choice
//! (streetlights, wet streaks and trails come from the look's dials).
//!
//! ```text
//! cargo run --release -p apex-render --example night_shots -- <out-dir> <track.json> <preset> [hour] [s:metres ...]
//! ```
//!
//! The camera is moved a little between two frames before each still, so light trails show as at speed.
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use apex_render::headless::Headless;
use apex_render::*;
use glam::{Mat4, Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::PathBuf::from(&args[0]);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let track =
        apex_spec::parse_track(&std::fs::read_to_string(root.join(&args[1])).unwrap()).unwrap();
    // A preset's name, or a path to a look's JSON file.
    let preset = StyleDials::preset(&args[2])
        .or_else(|| StyleDials::from_json(&std::fs::read_to_string(&args[2]).ok()?).ok())
        .expect("no such preset or look file");
    let hour: f32 = args.get(3).and_then(|a| a.parse().ok()).unwrap_or(23.5);
    let spots: Vec<f64> = args.iter().skip(4).filter_map(|a| a.parse().ok()).collect();
    std::fs::create_dir_all(&out).unwrap();
    let (style, atmo) = atmosphere::apply(&preset, &Conditions::new(Some(hour), Weather::Clear));

    let spec = apex_spec::parse_vehicle(
        &std::fs::read_to_string(root.join("vehicles/mx5-nd2.json")).unwrap(),
    )
    .unwrap();
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let track_id = gpu.renderer.add_mesh(&gpu.device, &track_mesh(&track));
    let boxes = gpu.renderer.box_mesh();
    // APEX_CITY=1 lines the road with the night city instead of the track's own scenery.
    let (scenery, lamps) = if std::env::var("APEX_CITY").is_ok() {
        let pts: Vec<[f64; 5]> = track
            .centreline(2.0)
            .iter()
            .map(|p| [p.pos[0], p.pos[1], p.z, p.dir[0], p.dir[1]])
            .collect();
        let c = city::build(&pts, 2.0, track.width_m / 2.0, track.scenery.seed, boxes);
        (c.items, c.lamps)
    } else {
        (
            scenery_items(&track, boxes, gpu.renderer.cone_mesh()),
            street::track_lamps(&track),
        )
    };
    let dims = CarDims::from_spec(&spec).unwrap();
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &dims);
    let line = track.centreline(2.0);

    let car_at = |s: f64, lateral: f32, braking: f32| {
        let p = line[((s / 2.0) as usize) % line.len()];
        let fwd = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
        let left = Vec3::new(-fwd.y, fwd.x, 0.0);
        let pos = Vec3::new(
            p.pos[0] as f32,
            p.pos[1] as f32,
            p.z as f32 + dims.cg_height,
        ) + left * lateral;
        let wheel = |x: f32, y: f32| WheelPose {
            centre: Vec3::new(x, y, dims.tyre_radius - dims.cg_height),
            spin: 0.0,
            steer: 0.0,
        };
        let half = dims.width * 0.43;
        let (front, rear) = (dims.cg_to_front, dims.cg_to_front - dims.wheelbase);
        let pose = CarPose {
            position: pos,
            rotation: Quat::from_rotation_z(fwd.y.atan2(fwd.x)),
            wheels: [
                wheel(front, half),
                wheel(front, -half),
                wheel(rear, half),
                wheel(rear, -half),
            ],
            ground_z: p.z as f32,
        };
        let look = CarLook {
            braking,
            ..Default::default()
        };
        (car_items(&dims, &pose, &look, &meshes), pos, fwd)
    };

    for s in spots {
        let (mut items, pos, fwd) = car_at(s, 0.0, 0.0);
        let (rival, rpos, _) = car_at(s + 22.0, 2.5, 1.0);
        items.extend(rival);
        items.push(DrawItem {
            mesh: track_id,
            model: Mat4::IDENTITY,
            color: [1.0; 4],
        });
        items.extend(scenery.iter().copied());
        let shot = |back: f32, items: &Vec<DrawItem>| {
            let p = pos - fwd * back;
            let left = Vec3::new(-fwd.y, fwd.x, 0.0);
            let camera = match std::env::var("APEX_CAM").as_deref() {
                Ok("low") => Camera {
                    eye: p + fwd * 6.0 + left * 3.0 + Vec3::Z * 0.6,
                    target: p - fwd * 4.0 + Vec3::Z * 1.0,
                    ..Camera::chase(p, fwd, 7.5, 2.4)
                },
                Ok("high") => Camera {
                    eye: p - fwd * 30.0 + Vec3::Z * 22.0,
                    target: p + fwd * 30.0,
                    ..Camera::chase(p, fwd, 7.5, 2.4)
                },
                _ => Camera::chase(p, fwd, 7.5, 2.4),
            };
            let mut items = items.clone();
            street::lamp_items(&lamps, camera.eye, 420.0, atmo.street, boxes, &mut items);
            Scene {
                camera,
                items,
                atmosphere: atmo,
                lamp: atmo.headlights.then_some(Lamp {
                    position: pos + fwd * 2.0 + Vec3::Z * 0.1,
                    direction: (fwd - Vec3::Z * 0.06).normalize(),
                    strength: atmo.lamps,
                }),
                brake_glows: vec![((rpos - fwd * 2.3).to_array(), 1.0)],
                street_lights: street::nearest_lights(&lamps, camera.eye + fwd * 30.0, atmo.street),
                ..Default::default()
            }
        };
        // A frame from 1.6 m back first, so the still has the move of a car at about 200 km/h at 30 fps.
        gpu.render(1280, 720, &shot(1.6, &items), &style);
        let (px, _) = gpu.render(1280, 720, &shot(0.0, &items), &style);
        let tag = std::path::Path::new(&args[2])
            .file_stem()
            .unwrap()
            .to_string_lossy();
        let cam = std::env::var("APEX_CAM").unwrap_or_default();
        let name = format!("{}-{tag}{cam}-{s:.0}.png", track.id);
        image::save_buffer(
            out.join(&name),
            &px,
            1280,
            720,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        eprintln!("wrote {name}");
    }
}
