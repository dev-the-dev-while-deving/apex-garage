//! Draw the 50 km round a seed's first city: towns, villages, hamlets, lanes and highways (binary PPM on stdout).
//! `cargo run --release -p apex-spec --example region_map -- SEED > region.ppm`
use apex_spec::continent::{Continent, Ground, CELL};
use apex_spec::endless::Biome;
use apex_spec::region::{home, lane, settlements_in, Size, FINE};
use std::io::Write;

const W: usize = 200;

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1);
    let c = Continent::new(seed);
    let h = home(&c);
    let (x0, y0) = (h[0] - W as f64 * FINE / 2.0, h[1] - W as f64 * FINE / 2.0);
    let mut px = vec![[0u8; 3]; W * W];
    for (i, out) in px.iter_mut().enumerate() {
        let (x, y) = (
            x0 + ((i % W) as f64 + 0.5) * FINE,
            y0 + ((i / W) as f64 + 0.5) * FINE,
        );
        let mut col = match c.ground_at(x, y) {
            Ground::Sea => [14, 32, 44],
            Ground::Lake => [40, 96, 122],
            Ground::Land(b) => match b {
                Biome::Desert | Biome::Dunes | Biome::SaltFlat => [150, 120, 76],
                Biome::Canyon => [150, 82, 56],
                Biome::Alpine | Biome::Pass | Biome::Tundra => [110, 118, 116],
                Biome::Forest | Biome::Ghat | Biome::Marsh => [36, 74, 46],
                Biome::Vineyard => [110, 104, 58],
                _ => [70, 104, 60],
            },
        };
        if matches!(c.ground_at(x, y), Ground::Land(_)) {
            let d = c.height_at(x, y) - c.height_at(x - FINE, y - FINE);
            let k = 1.0 + (d / 25.0).clamp(-0.35, 0.35);
            col = col.map(|v| (v as f64 * k).min(255.0) as u8);
            if c.river(c.cell_at(x, y)) && ((x / CELL).fract() - 0.5).abs() < 0.15 {
                col = [63, 143, 176];
            }
        }
        *out = col;
    }
    let mut put = |p: [f64; 2], col: [u8; 3], r: i64| {
        let (cx, cy) = (((p[0] - x0) / FINE) as i64, ((p[1] - y0) / FINE) as i64);
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (cx + dx, cy + dy);
                if x >= 0 && y >= 0 && x < W as i64 && y < W as i64 {
                    px[y as usize * W + x as usize] = col;
                }
            }
        }
    };
    let ss = settlements_in(&c, x0, y0, x0 + W as f64 * FINE, y0 + W as f64 * FINE);
    for s in &ss {
        if let Some(l) = lane(&c, s) {
            for p in l.path {
                put(p, [201, 180, 138], 0);
            }
        }
    }
    for hw in &c.highways {
        for w in hw.cells.windows(2) {
            let (a, b) = (w[0], w[1]);
            for k in 0..8 {
                let t = k as f64 / 8.0;
                let p = [
                    (a.0 as f64 + 0.5 + (b.0 as f64 - a.0 as f64) * t) * CELL,
                    (a.1 as f64 + 0.5 + (b.1 as f64 - a.1 as f64) * t) * CELL,
                ];
                put(p, [255, 154, 60], 0);
            }
        }
    }
    for s in &ss {
        let r = match s.size {
            Size::Town => 1,
            _ => 0,
        };
        put(
            s.pos,
            if s.size == Size::Hamlet {
                [200, 200, 200]
            } else {
                [255, 255, 255]
            },
            r,
        );
    }
    for city in &c.cities {
        put(city.pos, [255, 255, 255], 3);
    }
    let mut out = std::io::stdout().lock();
    write!(out, "P6\n{W} {W}\n255\n").unwrap();
    for p in px {
        out.write_all(&p).unwrap();
    }
    eprintln!("{} settlements", ss.len());
}
