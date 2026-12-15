//! Stills of the endless road's landmarks, one per kind found along a seed's road.
//!
//! ```text
//! cargo run --release -p apex-render --example landmark_shots -- <out-dir> [seed]
//! ```

use std::path::PathBuf;

use apex_render::headless::Headless;
use apex_render::*;
use glam::Vec3;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("landmark-shots"));
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2024);
    let mut gpu = Headless::new().expect("no GPU adapter found");
    std::fs::create_dir_all(&out).unwrap();
    let style = StyleDials::preset("arcade").unwrap();
    let mut world = EndlessScene::new(seed);
    world.road.ensure(70_000.0);
    let mut seen = Vec::new();
    for k in 1..(68_000.0 / 128.0) as u64 {
        let Some(pts) = apex_render::endless::chunk_points(&world.road, k) else {
            continue;
        };
        let mut m = mesh::MeshData::default();
        apex_render::landmarks::landmarks(
            &world.road,
            k,
            &pts,
            &mut m,
            &mut mesh::MeshData::default(),
        );
        if m.vertices.len() < 40 {
            continue;
        }
        let biome = world.road.biome(pts[32].pos[0], pts[32].pos[1]);
        let n = seen.iter().filter(|b| **b == biome).count();
        if n >= 2 {
            continue;
        }
        seen.push(biome);
        // Look at the landmark from the road, 40 m before it.
        let p = pts[12];
        let eye = Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32 + 3.0);
        let c = m
            .vertices
            .iter()
            .fold(Vec3::ZERO, |a, v| a + Vec3::from(v.pos))
            / m.vertices.len() as f32;
        for _ in 0..6 {
            world.update(&mut gpu.renderer, &gpu.device, eye, 400);
        }
        let mut items = Vec::new();
        world.items(&mut items);
        let scene = Scene {
            camera: Camera {
                eye,
                target: c + Vec3::Z * 2.0,
                ..Default::default()
            },
            items,
            ..Default::default()
        };
        let (px, _) = gpu.render(960, 540, &scene, &style);
        let name = format!("{biome:?}-{n}").to_lowercase();
        image::save_buffer(
            out.join(format!("landmark-{name}.png")),
            &px,
            960,
            540,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        println!("{name} at chunk {k}");
    }
}
