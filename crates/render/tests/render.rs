//! Renderer tests. The GPU tests need an adapter; without one (no GPU and no software Vulkan) they skip.

use apex_render::headless::Headless;
use apex_render::*;
use glam::{Mat4, Quat, Vec3};

fn root(path: &str) -> String {
    std::fs::read_to_string(format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn mx5_dims() -> CarDims {
    CarDims::from_spec(&apex_spec::parse_vehicle(&root("vehicles/mx5-nd2.json")).unwrap()).unwrap()
}

#[test]
fn presets_load_and_are_in_range() {
    for (name, _) in PRESETS {
        let s = StyleDials::preset(name).unwrap_or_else(|| panic!("preset {name} does not parse"));
        assert_eq!(s, s.sanitized(), "preset {name} has dials out of range");
        assert_eq!(
            s.palette_rgb().len(),
            s.palette.len(),
            "preset {name} has a bad colour"
        );
        assert!(s.palette.len() <= MAX_PALETTE);
        // Round-trips through JSON, as saved presets will.
        assert_eq!(StyleDials::from_json(&s.to_json()).unwrap(), s);
    }
    assert!(StyleDials::preset("no-such-preset").is_none());
}

#[test]
fn missing_dials_take_defaults_and_bad_ones_are_clamped() {
    let s =
        StyleDials::from_json(r#"{ "pixel_size": 99, "dither": -1, "dither_size": 6 }"#).unwrap();
    assert_eq!(s.fov_deg, StyleDials::default().fov_deg);
    let c = s.sanitized();
    assert_eq!((c.pixel_size, c.dither, c.dither_size), (16, 0.0, 4));
}

#[test]
fn mx5_dimensions_come_from_the_spec() {
    let d = mx5_dims();
    assert!((d.length - 3.915).abs() < 1e-3 && (d.wheelbase - 2.31).abs() < 1e-3);
    // 195/50 R16: 203.2 mm rim radius + 97.5 mm sidewall.
    assert!((d.tyre_radius - 0.3007).abs() < 1e-3, "{}", d.tyre_radius);
    // 52% on the front axle puts the centre of gravity 48% of the wheelbase behind it.
    assert!((d.cg_to_front - 2.31 * 0.48).abs() < 1e-3);
}

#[test]
fn track_scenery_is_deterministic() {
    let track = apex_spec::parse_track(&root("tracks/test-loop.json")).unwrap();
    let mesh = track_mesh(&track);
    assert!(mesh.indices.len() > 1000 && mesh.indices.len().is_multiple_of(3));
    assert!(mesh
        .indices
        .iter()
        .all(|&i| (i as usize) < mesh.vertices.len()));
    let a = scenery_items(&track, MeshId(0), MeshId(1));
    assert_eq!(a, scenery_items(&track, MeshId(0), MeshId(1)));
    assert!(a.len() >= track.scenery.trees as usize);
}

fn car_scene(r: &mut Renderer, device: &wgpu::Device) -> Scene {
    let d = mx5_dims();
    let meshes = CarMeshes::new(r, device, &d);
    let wheel = |x: f32, y: f32| WheelPose {
        centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
        spin: 0.0,
        steer: 0.0,
    };
    let front = d.cg_to_front;
    let rear = front - d.wheelbase;
    let pose = CarPose {
        position: Vec3::new(0.0, 0.0, d.cg_height),
        rotation: Quat::IDENTITY,
        wheels: [
            wheel(front, 0.75),
            wheel(front, -0.75),
            wheel(rear, 0.75),
            wheel(rear, -0.75),
        ],
        ground_z: 0.0,
    };
    let mut items = vec![DrawItem {
        mesh: r.box_mesh(),
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(60.0, 60.0, 0.1),
            Quat::IDENTITY,
            Vec3::new(0.0, 0.0, -0.05),
        ),
        color: [0.3, 0.55, 0.25, 1.0],
    }];
    items.extend(car_items(&d, &pose, &CarLook::default(), &meshes));
    Scene {
        camera: Camera {
            eye: Vec3::new(-6.0, -4.0, 2.5),
            target: Vec3::new(0.0, 0.0, 0.5),
            ..Default::default()
        },
        items,
        ..Default::default()
    }
}

#[test]
fn renders_chunky_pixels_in_the_palette() {
    let Some(mut gpu) = Headless::new() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let scene = car_scene(&mut gpu.renderer, &gpu.device);
    let style = StyleDials::preset("arcade").unwrap();
    let (w, h) = (320, 180);
    let (px, info) = gpu.render(w, h, &scene, &style);
    assert_eq!(px.len(), (w * h * 4) as usize);
    assert_eq!(info.low_res, (80, 45));
    // Instanced: one draw per mesh (box, wheel, body, trim, lamps, bonnet and its trim) plus the two
    // full-screen passes.
    assert_eq!(info.draw_calls, 9);

    // Every 4x4 block is one colour.
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    for by in 0..h / 4 {
        for bx in 0..w / 4 {
            let c = at(bx * 4, by * 4);
            for k in 0..16 {
                assert_eq!(at(bx * 4 + k % 4, by * 4 + k / 4), c, "block {bx},{by}");
            }
        }
    }
    // Every pixel is a palette colour.
    let palette: Vec<[u8; 3]> = style
        .palette_rgb()
        .iter()
        .map(|c| {
            [
                (c[0] * 255.0).round() as u8,
                (c[1] * 255.0).round() as u8,
                (c[2] * 255.0).round() as u8,
            ]
        })
        .collect();
    let mut used = std::collections::HashSet::new();
    for y in 0..h {
        for x in 0..w {
            let c = at(x, y);
            let hit = palette
                .iter()
                .position(|p| (0..3).all(|k| (p[k] as i32 - c[k] as i32).abs() <= 2));
            assert!(hit.is_some(), "pixel {x},{y} = {c:?} is not in the palette");
            used.insert(hit);
        }
    }
    // Sky, grass, paint, tyres, outlines: a real image, not a blank frame.
    assert!(used.len() >= 8, "only {} colours used", used.len());
}

#[test]
fn without_a_palette_the_car_is_red() {
    let Some(mut gpu) = Headless::new() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let scene = car_scene(&mut gpu.renderer, &gpu.device);
    let style = StyleDials::preset("clean").unwrap();
    let (w, h) = (320, 180);
    let (px, _) = gpu.render(w, h, &scene, &style);
    let red = px
        .chunks(4)
        .filter(|p| p[0] > 120 && p[1] < 80 && p[2] < 80)
        .count();
    let share = red as f32 / (w * h) as f32;
    assert!(share > 0.01, "red share {share}");
}

/// Fitted upgrades show on the body: their kit pieces are drawn, a stock piece they replace is not, and the
/// body sits lower on lowered suspension.
#[test]
fn fitted_upgrades_change_the_body() {
    use apex_render::bodies::{kit_pieces, piece_drawn, Detailed};
    let gt4 = Detailed::FlatSix;
    let kit = kit_pieces(gt4);
    let idx = |n: &str| kit.iter().position(|(k, _)| *k == n).unwrap();
    let (stock, cs) = (idx("wing-stock"), idx("wing-cs"));
    assert!(piece_drawn(kit, 0, stock));
    assert!(!piece_drawn(kit, 0, cs));
    assert!(piece_drawn(kit, 1 << cs, cs));
    assert!(!piece_drawn(kit, 1 << cs, stock));
    let mut d = CarDims::from_spec(
        &apex_spec::parse_vehicle(&root("vehicles/flat6-cayman-gt4.json")).unwrap(),
    )
    .unwrap();
    let low = |d: &CarDims| {
        let (b, _, _) = car_mesh_data(d);
        (
            b.vertices.len(),
            b.vertices.iter().map(|v| v.pos[2]).fold(f32::MAX, f32::min),
        )
    };
    let (n0, z0) = low(&d);
    d.fitted.pieces = 1 << idx("bonnet-vented") | 1 << idx("skirts");
    d.fitted.ride_mm = -30;
    let (n1, z1) = low(&d);
    assert!(n1 >= n0);
    assert!((z0 - z1 - 0.03).abs() < 1e-3, "{z0} {z1}");
}

/// The film look runs (the shader takes every part of it) and changes the picture; off, it changes nothing.
#[test]
fn the_film_look_grades_and_blurs_but_off_is_the_plain_picture() {
    let Some(mut gpu) = Headless::new() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let scene = car_scene(&mut gpu.renderer, &gpu.device);
    let style = StyleDials::preset("clean").unwrap();
    let (w, h) = (320, 180);
    let (plain, _) = gpu.render(w, h, &scene, &style);
    gpu.renderer.set_film(Film::OFF, true);
    let (off, _) = gpu.render(w, h, &scene, &style);
    assert_eq!(plain, off);
    let film = Film {
        lift: [0.06, 0.02, 0.0],
        gain: [1.1, 1.0, 0.85],
        flare: 1.0,
        focus: 6.0,
        dof: 1.0,
        blur: 1.0,
    };
    gpu.renderer.set_film(film, true);
    let (graded, _) = gpu.render(w, h, &scene, &style);
    // Warmer: more red than blue over the whole picture than before.
    let warmth = |px: &[u8]| px.chunks(4).map(|p| p[0] as f64 - p[2] as f64).sum::<f64>();
    assert!(warmth(&graded) > warmth(&plain) + (w * h) as f64 * 2.0);
}
