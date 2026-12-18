//! Draw a seed's continent as a pixel map (binary PPM on stdout).
//! `cargo run --release -p apex-spec --example continent_map -- SEED|island > map.ppm`
use apex_spec::continent::{Continent, Ground, N};
use apex_spec::endless::Biome;
use std::io::Write;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    // `island`: the designed island instead of a seed's continent.
    let c = if arg == "island" {
        Continent::island()
    } else {
        Continent::new(arg.parse().unwrap_or(1))
    };
    let mut px = vec![[0u8; 3]; N * N];
    for (i, out) in px.iter_mut().enumerate() {
        let (x, y) = (i % N, i / N);
        let mut col = match c.ground[i] {
            Ground::Sea => {
                if c.height[i] > -40.0 {
                    [22, 52, 66]
                } else {
                    [12, 28, 40]
                }
            }
            Ground::Lake => [40, 96, 122],
            Ground::Land(b) => match b {
                Biome::Meadow => [70, 104, 60],
                Biome::Forest => [36, 74, 46],
                Biome::Desert => [150, 120, 76],
                Biome::Dunes => [176, 142, 86],
                Biome::SaltFlat => [196, 190, 176],
                Biome::Canyon => [150, 82, 56],
                Biome::Alpine => [96, 100, 96],
                Biome::Pass => [190, 198, 204],
                Biome::Tundra => [110, 124, 120],
                Biome::Volcanic => [70, 48, 46],
                Biome::Marsh => [52, 84, 70],
                Biome::Vineyard => [110, 104, 58],
                Biome::Ghat => [30, 92, 56],
                Biome::City => [200, 200, 200],
            },
        };
        if x > 0 && y > 0 && matches!(c.ground[i], Ground::Land(_)) {
            let d = c.height[i] - c.height[i - N - 1];
            let k = (1.0 + (d / 60.0).clamp(-0.35, 0.35)) as f32;
            col = col.map(|v| (v as f32 * k).min(255.0) as u8);
        }
        if c.river(i) {
            col = [63, 143, 176];
        }
        *out = col;
    }
    for h in &c.highways {
        for &(x, y) in &h.cells {
            px[y as usize * N + x as usize] = [255, 154, 60];
        }
    }
    for city in &c.cities {
        let r = city.size as i32 - 1;
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (city.cell.0 as i32 + dx, city.cell.1 as i32 + dy);
                px[y as usize * N + x as usize] = [255, 255, 255];
            }
        }
    }
    let mut out = std::io::stdout().lock();
    write!(out, "P6\n{N} {N}\n255\n").unwrap();
    for p in px {
        out.write_all(&p).unwrap();
    }
    eprintln!("{:?}", c.genome);
    for city in c.cities.iter().take(8) {
        eprintln!("{} {:?}", city.name, city.cell);
    }
}
