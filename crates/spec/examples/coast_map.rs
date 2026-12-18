//! Draw the open world's ground round a seed's first city as the game holds it: land shaded by height, the sea
//! and rivers and lakes in blue, the loaded roads in white (binary PPM on stdout).
//! `cargo run --release -p apex-spec --example coast_map -- SEED > coast.ppm`
use apex_spec::endless::Endless;
use std::io::Write;

const W: usize = 600;
const PX: f64 = 20.0;

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1);
    let e = Endless::world(seed);
    let half = W as f64 * PX / 2.0;
    let mut px = vec![[0u8; 3]; W * W];
    for j in 0..W {
        for i in 0..W {
            let (x, y) = (i as f64 * PX - half, half - j as f64 * PX);
            let h = e.height(x, y);
            px[j * W + i] = match e.water(x, y) {
                Some(level) => {
                    let d = ((level - h) * 12.0).clamp(0.0, 120.0) as u8;
                    [20, 60u8.saturating_add(d / 3), 200 - d]
                }
                None => {
                    let g = (90.0 + h * 2.0).clamp(30.0, 230.0) as u8;
                    [g / 2, g, g / 3]
                }
            };
        }
    }
    let lines = std::iter::once(e.line()).chain(e.streets().map(|s| s.1));
    for l in lines {
        for p in l.points() {
            let (i, j) = ((p.pos[0] + half) / PX, (half - p.pos[1]) / PX);
            if i >= 0.0 && j >= 0.0 && (i as usize) < W && (j as usize) < W {
                px[j as usize * W + i as usize] = [255; 3];
            }
        }
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "P6 {W} {W} 255").unwrap();
    for p in px {
        out.write_all(&p).unwrap();
    }
}
