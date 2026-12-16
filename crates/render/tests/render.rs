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
    let ps = style.pixel_size;
    assert_eq!(ps, 2);
    let (w, h) = (320, 180);
    let (px, info) = gpu.render(w, h, &scene, &style);
    assert_eq!(px.len(), (w * h * 4) as usize);
    assert_eq!(info.low_res, (w / ps, h / ps));
    // Instanced: one draw per mesh in scene + shadow casters + 5 full-screen passes
    // (bloom extract/H/V, pixel pass, upscale).
    assert!(
        info.draw_calls >= 12 && info.draw_calls <= 24,
        "draw_calls = {}",
        info.draw_calls
    );

    // Every ps x ps block is one colour. Stable pixels slide the block grid by a fraction of a pixel.
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    assert!(info.pixel_shift.iter().all(|s| s.abs() <= 0.501));
    let block = |p: u32, s: f32| ((p as f32 + 0.5) / ps as f32 - s).floor() as i32;
    let mut seen = std::collections::HashMap::new();
    for y in 0..h {
        for x in 0..w {
            let key = (block(x, info.pixel_shift[0]), block(y, info.pixel_shift[1]));
            let c = *seen.entry(key).or_insert(at(x, y));
            assert_eq!(at(x, y), c, "block {key:?}");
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

#[test]
fn staggered_wheel_dimensions_come_from_both_axles() {
    let f1 = CarDims::from_spec(&apex_spec::parse_vehicle(&root("vehicles/f1-2025.json")).unwrap())
        .unwrap();
    // F1 2025: 305/43 R18 front, 405/32 R18 rear.
    assert!((f1.front_tyre_width - 0.305).abs() < 1e-3);
    assert!((f1.rear_tyre_width - 0.405).abs() < 1e-3);
    assert!(f1.rear_tyre_width > f1.front_tyre_width);
    assert_eq!(
        f1.wheel_dims(0),
        (f1.front_tyre_radius, f1.front_tyre_width)
    );
    assert_eq!(
        f1.wheel_dims(1),
        (f1.front_tyre_radius, f1.front_tyre_width)
    );
    assert_eq!(f1.wheel_dims(2), (f1.rear_tyre_radius, f1.rear_tyre_width));
    assert_eq!(f1.wheel_dims(3), (f1.rear_tyre_radius, f1.rear_tyre_width));
}

#[test]
fn remove_mesh_reuses_slots_and_protects_builtins() {
    let Some(mut gpu) = Headless::new() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let box_id = gpu.renderer.box_mesh();
    let wheel_id = gpu.renderer.wheel_mesh();
    let cone_id = gpu.renderer.cone_mesh();
    // Built-ins must never be freed or recycled.
    gpu.renderer.remove_mesh(box_id);
    gpu.renderer.remove_mesh(wheel_id);
    gpu.renderer.remove_mesh(cone_id);

    let custom_a = gpu.renderer.add_mesh(&gpu.device, &MeshData::unit_box());
    let custom_b = gpu.renderer.add_mesh(&gpu.device, &MeshData::unit_box());
    assert_ne!(custom_a, box_id);
    assert_ne!(custom_b, custom_a);

    // Freeing custom_a lets the next add_mesh reuse its slot cleanly.
    gpu.renderer.remove_mesh(custom_a);
    let reused = gpu.renderer.add_mesh(&gpu.device, &MeshData::unit_box());
    assert_eq!(reused, custom_a);

    // Rendering a scene that still references a removed mesh must not panic.
    gpu.renderer.remove_mesh(custom_b);
    let scene = Scene {
        items: vec![
            DrawItem {
                mesh: custom_b,
                model: Mat4::IDENTITY,
                color: [1.0, 0.2, 0.2, 1.0],
            },
            DrawItem {
                mesh: box_id,
                model: Mat4::from_scale(Vec3::splat(2.0)),
                color: [0.3, 0.6, 0.3, 1.0],
            },
        ],
        ..Default::default()
    };
    let style = StyleDials::preset("clean").unwrap();
    let (px, _) = gpu.render(160, 90, &scene, &style);
    assert_eq!(px.len(), 160 * 90 * 4);
}

#[test]
fn directional_shadow_pass_casts_and_toggles_cleanly() {
    let Some(mut gpu) = Headless::new() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let mut scene = car_scene(&mut gpu.renderer, &gpu.device);
    // View perpendicular to sun azimuth (215 deg) so the car's cast shadow falls visibly on the ground.
    scene.camera.eye = Vec3::new(4.5, -5.0, 2.5);
    let style = StyleDials::preset("clean").unwrap();
    let (w, h) = (320, 180);

    scene.shadows = false;
    let (px_no_shadow, info_no_shadow) = gpu.render(w, h, &scene, &style);

    scene.shadows = true;
    let (px_shadow, info_shadow) = gpu.render(w, h, &scene, &style);

    assert!(
        info_shadow.draw_calls > info_no_shadow.draw_calls,
        "expected shadow pass to add draw calls ({} vs {})",
        info_shadow.draw_calls,
        info_no_shadow.draw_calls
    );
    // Count pixels that became noticeably darker when directional shadows are enabled.
    let darkened = px_no_shadow
        .as_chunks::<4>()
        .0
        .iter()
        .zip(px_shadow.as_chunks::<4>().0.iter())
        .filter(|(a, b)| {
            let la = a[0] as i32 + a[1] as i32 + a[2] as i32;
            let lb = b[0] as i32 + b[1] as i32 + b[2] as i32;
            la - lb > 24
        })
        .count();
    assert!(
        darkened > 40,
        "expected directional shadow to darken ground/car pixels, only {darkened} changed"
    );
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

/// Night Run renders a wet tarmac road with streetlights and a lit vertical wall: both shaders compile
/// cleanly, nearby streetlights still cast specular glints on wet asphalt (including beyond diffuse reach
/// up to 2.5x reach), and `wet_mirror` reflects the vertical wall onto the grey road.
#[test]
fn nightrun_wet_road_preserves_streetlight_specular_and_puddle_reflections() {
    let Some(mut gpu) = Headless::new() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let base = StyleDials::preset("nightrun").unwrap();
    let (style, wet_atmo) = atmosphere::apply(&base, &Conditions::new(None, Weather::Rain));
    assert!(wet_atmo.wet > 0.5 && wet_atmo.night > 0.5);
    let mut dry_atmo = wet_atmo;
    dry_atmo.wet = 0.0;
    dry_atmo.rain = 0.0;

    let box_mesh = gpu.renderer.box_mesh();
    let items = vec![
        // Flat grey wet tarmac road (top surface at z = 0).
        DrawItem {
            mesh: box_mesh,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(120.0, 24.0, 0.2),
                Quat::IDENTITY,
                Vec3::new(50.0, 0.0, -0.1),
            ),
            color: [0.18, 0.18, 0.18, 1.0],
        },
        // Bright cyan vertical wall at x = 20 m so `wet_mirror` reflects it onto the road below.
        DrawItem {
            mesh: box_mesh,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(0.4, 14.0, 5.0),
                Quat::IDENTITY,
                Vec3::new(20.0, 0.0, 2.5),
            ),
            color: [0.25, 0.95, 0.95, 0.0],
        },
    ];
    let camera = Camera {
        eye: Vec3::new(0.0, 0.0, 1.8),
        target: Vec3::new(20.0, 0.0, 1.1),
        ..Default::default()
    };

    let lights = vec![
        // Mirror point on z = 0 is at x ~= 5.5 m (d ~= 19.4 m): beyond diffuse reach (10 m) but
        // within specular reach (10 * 2.5 = 25 m), directly exercising the culled specular loop.
        StreetLight {
            position: [24.0, 0.0, 6.0, 1.0],
            color: [1.0, 0.66, 0.3, 10.0],
        },
        // Closer sodium lamp for strong specular glint on the wet foreground tarmac.
        StreetLight {
            position: [15.0, 0.0, 5.5, 1.0],
            color: [1.0, 0.66, 0.3, 16.0],
        },
        // Far lamp outside specular reach to exercise distance culling.
        StreetLight {
            position: [200.0, 0.0, 8.0, 1.0],
            color: [1.0, 0.66, 0.3, 16.0],
        },
    ];

    let (w, h) = (320, 180);
    let mut scene = Scene {
        camera,
        items,
        atmosphere: wet_atmo,
        street_lights: lights,
        shadows: false,
        ..Default::default()
    };
    let (wet_with_lights, _) = gpu.render(w, h, &scene, &style);

    scene.street_lights.clear();
    let (wet_no_lights, _) = gpu.render(w, h, &scene, &style);

    scene.atmosphere = dry_atmo;
    let (dry_no_lights, _) = gpu.render(w, h, &scene, &style);

    // Inspect the lower half of the frame (the road surface).
    let road_start = ((h / 2) * w * 4) as usize;
    let warm_glint_pixels = wet_with_lights[road_start..]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(wet_no_lights[road_start..].as_chunks::<4>().0.iter())
        .filter(|(lit, unlit)| lit[0] as i32 - unlit[0] as i32 > 16)
        .count();
    assert!(
        warm_glint_pixels > 40,
        "expected streetlight specular highlights on wet road, only {warm_glint_pixels} road pixels brightened"
    );

    let mirror_pixels = wet_no_lights[road_start..]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dry_no_lights[road_start..].as_chunks::<4>().0.iter())
        .filter(|(wet, dry)| (wet[1] as i32 - dry[1] as i32) + (wet[2] as i32 - dry[2] as i32) > 24)
        .count();
    assert!(
        mirror_pixels > 40,
        "expected wet_mirror puddle reflections on grey road, only {mirror_pixels} road pixels reflected"
    );
}
