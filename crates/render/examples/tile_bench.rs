//! How long the endless world takes to build: land tiles at each detail, road and height lookups.
use apex_render::endless::land_tile_parts;
use apex_spec::Endless;
use std::time::Instant;

fn main() {
    let mut e = Endless::new(7);
    e.ensure(6000.0);
    let p = e.at(3000.0).unwrap();
    let (ix, iy) = (
        (p.pos[0] / 128.0).floor() as i32,
        (p.pos[1] / 128.0).floor() as i32,
    );
    for cell in [4.0, 8.0, 16.0, 32.0] {
        let t = Instant::now();
        let n = 6;
        for k in 0..n {
            let _ = land_tile_parts(&e, ix + k, iy, cell);
        }
        println!(
            "cell {cell}: {:.2} ms a tile",
            t.elapsed().as_secs_f64() * 1000.0 / n as f64
        );
    }
    let t = Instant::now();
    let mut acc = 0.0;
    for i in 0..100_000 {
        acc += e.height(p.pos[0] + (i % 300) as f64, p.pos[1] + (i / 300) as f64);
    }
    println!(
        "height: {:.2} us ({acc:.0})",
        t.elapsed().as_secs_f64() * 1e6 / 100_000.0
    );
    let t = Instant::now();
    for i in 0..100_000 {
        acc += e.biomes(p.pos[0] + (i % 300) as f64 * 3.0, p.pos[1]).len() as f64;
    }
    println!(
        "biomes: {:.2} us ({acc:.0})",
        t.elapsed().as_secs_f64() * 1e6 / 100_000.0
    );
}
