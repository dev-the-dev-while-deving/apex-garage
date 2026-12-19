//! Draw the drivable roads within 12 km of a seed's first city over its land (binary PPM on stdout).
//! `cargo run --release -p apex-spec --example network_map -- SEED > roads.ppm`
//! `-- island CITY PX`: the designed island instead, round its city number CITY, PX m a pixel.
use apex_spec::continent::{Continent, Ground};
use apex_spec::endless::Biome;
use apex_spec::network::{roads_near, rule_breaks, RoadId};
use apex_spec::region::home;
use std::io::Write;

const W: usize = 800;

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1);
    let args: Vec<String> = std::env::args().collect();
    let island = args.get(1).is_some_and(|a| a == "island");
    let c = if island {
        Continent::island()
    } else {
        Continent::new(seed)
    };
    let h = if island {
        c.cities[args.get(2).and_then(|a| a.parse().ok()).unwrap_or(0)].pos
    } else {
        home(&c)
    };
    let px_m: f64 = args
        .get(3)
        .filter(|_| island)
        .and_then(|a| a.parse().ok())
        .unwrap_or(30.0);
    #[allow(non_snake_case)]
    let PX = px_m;
    let t = std::time::Instant::now();
    let roads = roads_near(&c, h, W as f64 * PX * 0.5 * 1.42);
    eprintln!(
        "{} roads in {:.2} s",
        roads.len(),
        t.elapsed().as_secs_f64()
    );
    for b in rule_breaks(&c, &roads) {
        eprintln!("break: {b}");
    }
    let (x0, y0) = (h[0] - W as f64 * PX / 2.0, h[1] - W as f64 * PX / 2.0);
    let mut px = vec![[0u8; 3]; W * W];
    for (i, out) in px.iter_mut().enumerate() {
        let (x, y) = (
            x0 + ((i % W) as f64 + 0.5) * PX,
            y0 + ((i / W) as f64 + 0.5) * PX,
        );
        *out = match c.ground_at(x, y) {
            Ground::Sea => [14, 32, 44],
            Ground::Lake => [40, 96, 122],
            Ground::Land(b) => match b {
                Biome::Desert | Biome::Dunes | Biome::SaltFlat => [120, 96, 62],
                Biome::Canyon => [120, 66, 46],
                Biome::Alpine | Biome::Pass | Biome::Tundra => [88, 94, 92],
                Biome::Forest | Biome::Ghat | Biome::Marsh => [30, 60, 38],
                Biome::Vineyard => [88, 84, 46],
                _ => [56, 84, 48],
            },
        };
    }
    let mut put = |p: [f64; 2], col: [u8; 3], r: i64| {
        let (cx, cy) = (((p[0] - x0) / PX) as i64, ((p[1] - y0) / PX) as i64);
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (cx + dx, cy + dy);
                if x >= 0 && y >= 0 && x < W as i64 && y < W as i64 {
                    px[y as usize * W + x as usize] = col;
                }
            }
        }
    };
    for r in roads.iter().rev() {
        let (col, w) = match r.id {
            RoadId::Highway(_) => ([255, 170, 70], 1),
            RoadId::Lane(..) => ([225, 210, 170], 0),
            RoadId::Street(..) => ([200, 120, 255], 0),
        };
        for p in r.pts.iter().step_by(4) {
            put(p.pos, col, w);
        }
    }
    for city in &c.cities {
        put(city.pos, [255, 255, 255], 4);
    }
    let mut out = std::io::stdout().lock();
    write!(out, "P6\n{W} {W}\n255\n").unwrap();
    for p in px {
        out.write_all(&p).unwrap();
    }
}
