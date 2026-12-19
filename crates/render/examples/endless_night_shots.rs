//! Night Run stills of the endless road as the game draws it: the F1 car, lit traffic, and the road's own lights
//! (streetlights, neon, tunnel lamps). One still in the first city, one at the mouth of the first tunnel and one
//! inside it.
//!
//! ```text
//! cargo run --release -p apex-render --example endless_night_shots -- <out-dir> [seed] [camera: chase|low|high|sun] [weather: clear|rain]
//! ```
//!
//! Needs a GPU, or a software Vulkan driver such as lavapipe.

use apex_render::headless::Headless;
use apex_render::*;
use glam::{Quat, Vec3};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::PathBuf::from(args.first().map(String::as_str).unwrap_or("night-shots"));
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2024);
    let cam = args.get(2).cloned().unwrap_or_else(|| "chase".into());
    std::fs::create_dir_all(&out).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec = apex_spec::parse_vehicle(
        &std::fs::read_to_string(root.join("vehicles/f1-2025.json")).unwrap(),
    )
    .unwrap();
    let dims = CarDims::from_spec(&spec).unwrap();
    let weather = match args.get(3).map(String::as_str) {
        Some("rain") => Weather::Rain,
        _ => Weather::Clear,
    };
    let preset = StyleDials::preset("nightrun").unwrap();
    // APEX_CLOCK=19.5 (hours): shoot at that time of the night's journey clock instead of the look's midnight.
    let clock = std::env::var("APEX_CLOCK")
        .ok()
        .and_then(|v| v.parse::<f32>().ok());
    let (style, atmo) = atmosphere::apply(
        &preset,
        &Conditions {
            clock,
            ..Conditions::new(None, weather)
        },
    );
    // APEX_SHAFTS=0: no god rays (for before/after stills).
    let mut style = style;
    if std::env::var("APEX_SHAFTS").is_ok_and(|v| v == "0") {
        style.shafts = 0.0;
    }
    // APEX_SPEED=300 (km/h): shoot the chase view as the game frames it at that speed, with its wider field of view
    // and the speed blur at the sides (as crates/web's camera_fx works them out at default camera effects).
    let speed_kmh = std::env::var("APEX_SPEED")
        .ok()
        .and_then(|v| v.parse::<f32>().ok());
    let (fov_scale, blur, pull, drop) = match speed_kmh {
        Some(k) => {
            let v = k / 3.6;
            let fast = (v / 70.0).clamp(0.0, 1.0);
            let top = ((v - 70.0) / 19.0).clamp(0.0, 1.0);
            // APEX_SPEED_FX=0: the view as it was before the speed stretch and blur, for before/after stills.
            let old = std::env::var("APEX_SPEED_FX").is_ok_and(|v| v == "0");
            let kick = 0.3 * fast.powf(1.4)
                + if old {
                    0.0
                } else {
                    0.15 * top * top * (3.0 - 2.0 * top)
                };
            let s = ((v - 33.0) / 50.0).clamp(0.0, 1.0);
            let blur = if old { 0.0 } else { s * s * (3.0 - 2.0 * s) };
            (1.0 + 0.6 * kick, blur, 3.5 * fast.powf(1.5), 0.45 * fast)
        }
        None => (1.0, 0.0, 0.0, 0.0),
    };
    let mut gpu = Headless::new().expect("no GPU adapter found");
    gpu.renderer.set_speed_blur(blur);
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &dims);
    let boxes = gpu.renderer.box_mesh();
    let mut traffic = traffic::TrafficView::new(&mut gpu.renderer, &gpu.device);
    let mut world = EndlessScene::new(seed);

    // Where to shoot: the middle of the first city, and the first tunnel's mouth and inside.
    world.road.ensure(30_000.0);
    let road = &world.road;
    let city = (0..14_000)
        .map(|i| i as f64 * 2.0)
        .find(|&s| {
            road.at(s).is_some_and(|p| {
                road.biomes(p.pos[0], p.pos[1]).len() == 1
                    && road.biome(p.pos[0], p.pos[1]) == apex_spec::Biome::City
            })
        })
        .map(|s| s + 500.0);
    let tunnel = tunnel::tunnels(road, 300.0, 28_000.0).first().copied();
    let mut spots = Vec::new();
    // Shots aimed at something off the road (a wonder) rather than down it.
    let mut looks: Vec<(&'static str, Vec3)> = Vec::new();
    spots.extend(city.map(|s| ("city", s)));
    if let Some((a, b)) = tunnel {
        spots.push(("tunnel-mouth", a - 45.0));
        spots.push(("tunnel", (a + b) * 0.5));
    }
    // `mountains` as the fifth argument: shots in the middle of the first alpine valley, pass and ghat instead;
    // `new` for the sand sea, salt flats, lava fields and tundra.
    if matches!(
        args.get(4).map(String::as_str),
        Some("mountains") | Some("new") | Some("lands")
    ) {
        let newb = args.get(4).map(String::as_str) == Some("new");
        let lands = args.get(4).map(String::as_str) == Some("lands");
        use apex_spec::Biome;
        world.road.ensure(150_000.0);
        let road = &world.road;
        spots.clear();
        let list: Vec<(&str, Biome)> = if lands {
            vec![("wetlands", Biome::Marsh), ("wine-hills", Biome::Vineyard)]
        } else if newb {
            vec![
                ("dunes", Biome::Dunes),
                ("salt", Biome::SaltFlat),
                ("lava", Biome::Volcanic),
                ("tundra", Biome::Tundra),
            ]
        } else {
            vec![
                ("alpine", Biome::Alpine),
                ("pass", Biome::Pass),
                ("ghat", Biome::Ghat),
                ("canyon", Biome::Canyon),
                ("forest", Biome::Forest),
            ]
        };
        for (name, want) in list {
            let at = (0..70_000).map(|i| i as f64 * 2.0).find(|&s| {
                road.at(s).is_some_and(|p| {
                    road.biomes(p.pos[0], p.pos[1]).len() == 1
                        && road.biome(p.pos[0], p.pos[1]) == want
                })
            });
            if let Some(s) = at {
                spots.push((name, s + 900.0));
            }
        }
    }
    // `blends` as the fifth argument: where one kind of road turns into another, and where a forest meets other land.
    if args.get(4).map(String::as_str) == Some("blends") {
        world.road.ensure(60_000.0);
        let road = &world.road;
        spots.clear();
        let pts: Vec<_> = road.road().iter().copied().collect();
        if let Some(w) = pts
            .windows(2)
            .find(|w| w[0].kind != w[1].kind && w[1].s.rem_euclid(1800.0) < 4.0)
        {
            spots.push(("road-kinds", w[1].s - 30.0));
        }
        let edge = (0..25_000).map(|i| i as f64 * 2.0).find(|&s| {
            road.at(s).is_some_and(|p| {
                let b = road.biomes(p.pos[0], p.pos[1]);
                b.len() == 2
                    && b.iter()
                        .any(|(k, w)| *k == apex_spec::Biome::Forest && (0.4..0.6).contains(w))
            })
        });
        spots.extend(edge.map(|s| ("forest-edge", s)));
    }
    // `city` as the fifth argument: a downtown street, a harbour and an overpass knot.
    if args.get(4).map(String::as_str) == Some("city") {
        use apex_spec::city::{chunk_points, district, knot_site, District};
        world.road.ensure(60_000.0);
        let road = &world.road;
        spots.clear();
        let city_at = |s: f64| {
            road.at(s).is_some_and(|p| {
                road.biomes(p.pos[0], p.pos[1]).len() == 1
                    && road.biome(p.pos[0], p.pos[1]) == apex_spec::Biome::City
            })
        };
        let find = |want: District| {
            (0..25_000).map(|i| i as f64 * 2.0).find(|&s| {
                city_at(s)
                    && city_at(s + 300.0)
                    && district(road, s) == want
                    && district(road, s + 300.0) == want
            })
        };
        spots.extend(find(District::Downtown).map(|s| ("downtown", s + 150.0)));
        spots.extend(find(District::Harbour).map(|s| ("harbour", s + 150.0)));
        if let Some(m) = (1..400u64)
            .filter_map(|k| chunk_points(road, k).and_then(|p| knot_site(road, k, &p)))
            .next()
        {
            spots.push(("knot", m.s - 60.0));
        }
    }
    // `fork` as the fifth argument: the first junction, from before its sign gantry, under it and past the split.
    if args.get(4).map(String::as_str) == Some("fork") {
        world.road.set_auto(false);
        world.road.ensure(40_000.0);
        spots.clear();
        if let Some(j) = world.road.junction() {
            spots.push(("fork-far", j.s - 230.0));
            spots.push(("fork", j.s - 165.0));
            spots.push(("fork-split", j.s + 20.0));
            // The divider: the painted gore opening ahead, then right up to the island's nose.
            spots.push(("fork-gore", j.s + 60.0));
            spots.push(("fork-nose", j.s + 85.0));
        }
    }
    // `kit` as the fifth argument: the first few chunks whose landmarks glow (lit hamlets, wind farms, masts).
    if args.get(4).map(String::as_str) == Some("kit") {
        spots.clear();
        world.road.ensure(40_000.0);
        let mut n = 0;
        for k in 1..300u64 {
            let Some(pts) = apex_render::endless::chunk_points(&world.road, k) else {
                continue;
            };
            let (mut m, mut g) = (
                apex_render::mesh::MeshData::default(),
                apex_render::mesh::MeshData::default(),
            );
            apex_render::landmarks::landmarks(&world.road, k, &pts, &mut m, &mut g);
            if g.vertices.is_empty() {
                continue;
            }
            n += 1;
            let name: &'static str = Box::leak(format!("kit-{n}").into_boxed_str());
            eprintln!("{name} at {}", pts[0].s);
            spots.push((name, pts[0].s));
            if n == 5 {
                break;
            }
        }
    }
    // `roads` as the fifth argument: the middle of the first stretch of each kind of road.
    if args.get(4).map(String::as_str) == Some("roads") {
        use apex_spec::RoadKind;
        spots.clear();
        world.road.ensure(80_000.0);
        for (name, want) in [
            ("highway", RoadKind::Highway),
            ("lane", RoadKind::Lane),
            ("gravel", RoadKind::Gravel),
            ("cobbles", RoadKind::Cobbles),
        ] {
            let at = (0..39_000).map(|i| i as f64 * 2.0).find(|&s| {
                (0..6).all(|k| {
                    world
                        .road
                        .at(s + k as f64 * 20.0)
                        .is_some_and(|p| p.kind == want)
                })
            });
            if let Some(s) = at {
                spots.push((name, s + 60.0));
            }
        }
    }
    // `water` as the fifth argument: the first bridges over rivers and a lakeside.
    if args.get(4).map(String::as_str) == Some("water") {
        spots.clear();
        world.road.ensure(60_000.0);
        let (mut bridges, mut lakes) = (0, 0);
        let mut s = 500.0;
        while s < 58_000.0 && (bridges < 3 || lakes < 2) {
            let p = world.road.at(s).unwrap();
            let left = [-p.dir[1], p.dir[0]];
            if bridges < 3
                && world
                    .road
                    .water_raw(p.pos[0], p.pos[1])
                    .is_some_and(|w| w.1 > 0.2)
            {
                bridges += 1;
                let name: &'static str = Box::leak(format!("bridge-{bridges}").into_boxed_str());
                eprintln!("{name} at {s}");
                spots.push((name, s - 70.0));
                s += 3000.0;
                continue;
            }
            if lakes < 2
                && [-90.0, 90.0].iter().any(|o| {
                    world
                        .road
                        .water(p.pos[0] + left[0] * o, p.pos[1] + left[1] * o)
                        .is_some()
                })
            {
                lakes += 1;
                let name: &'static str = Box::leak(format!("waterside-{lakes}").into_boxed_str());
                eprintln!("{name} at {s}");
                spots.push((name, s));
                s += 3000.0;
                continue;
            }
            s += 20.0;
        }
    }
    // `rivers` as the fifth argument: running rivers and still lakes seen from their banks near the road.
    if args.get(4).map(String::as_str) == Some("rivers") {
        spots.clear();
        world.road.ensure(60_000.0);
        let (mut rivers, mut lakes) = (0, 0);
        let mut s = 300.0;
        'scan: while s < 58_000.0 && (rivers < 3 || lakes < 2) {
            let p = world.road.at(s).unwrap();
            let left = [-p.dir[1], p.dir[0]];
            for o in [40.0, -40.0, 70.0, -70.0, 110.0, -110.0] {
                let (x, y) = (p.pos[0] + left[0] * o, p.pos[1] + left[1] * o);
                let Some(level) = world.road.water(x, y) else {
                    continue;
                };
                let [fx, fy] = world.road.water_flow(x, y);
                let running = fx.hypot(fy) > 0.8;
                let name: &'static str = match (running, rivers < 3, lakes < 2) {
                    (true, true, _) => {
                        rivers += 1;
                        Box::leak(format!("river-{rivers}").into_boxed_str())
                    }
                    (false, _, true) => {
                        lakes += 1;
                        Box::leak(format!("lake-{lakes}").into_boxed_str())
                    }
                    _ => continue,
                };
                eprintln!("{name} at {s}, {o} m across");
                spots.push((name, s));
                looks.push((name, Vec3::new(x as f32, y as f32, level as f32)));
                s += 2500.0;
                continue 'scan;
            }
            s += 25.0;
        }
    }
    // `wonder` as the fifth argument: the first few wonders the road passes near.
    if args.get(4).map(String::as_str) == Some("wonder") {
        spots.clear();
        world.road.ensure(60_000.0);
        let mut seen: Vec<apex_spec::endless::Wonder> = Vec::new();
        let mut s = 500.0;
        while s < 58_000.0 && seen.len() < 6 {
            let p = world.road.at(s).unwrap();
            if let Some(d) = world
                .road
                .discoveries_near(p.pos[0], p.pos[1], 260.0)
                .first()
            {
                if !seen.contains(&d.wonder)
                    && world
                        .road
                        .distance_to_road(d.pos[0], d.pos[1], 45.0)
                        .is_none()
                {
                    seen.push(d.wonder);
                    let name: &'static str =
                        Box::leak(format!("wonder-{}", seen.len()).into_boxed_str());
                    eprintln!("{name}: {} at {s}", d.wonder.name());
                    spots.push((name, s - 120.0));
                    let gz = world.road.height(d.pos[0], d.pos[1]) as f32;
                    looks.push((name, Vec3::new(d.pos[0] as f32, d.pos[1] as f32, gz + 18.0)));
                }
            }
            s += 20.0;
        }
    }
    // APEX_WORLD=1: the open world instead, from the start out of the first city along the road driven.
    if std::env::var("APEX_WORLD").is_ok_and(|v| v == "1") {
        world = EndlessScene::world(seed);
        spots.clear();
        let (start, heading) = world.road.start().unwrap();
        let back = (start.dir[1].atan2(start.dir[0]) - heading).cos() < 0.0;
        for (k, d) in [0.0, 400.0, 1200.0, 2500.0, 4000.0].iter().enumerate() {
            let name: &'static str = Box::leak(format!("world-{k}").into_boxed_str());
            spots.push((name, if back { start.s - d } else { start.s + d }));
        }
    }
    // APEX_WORLD=beach: the open world's shore instead, from the first stretches of road with the sea alongside,
    // looking out over the beach.
    if std::env::var("APEX_WORLD").is_ok_and(|v| v == "beach") {
        world = EndlessScene::world(seed);
        spots.clear();
        let (start, _) = world.road.start().unwrap();
        let mut last = f64::MIN;
        for i in -3000..3000 {
            let s = start.s + i as f64 * 2.0;
            let Some(p) = world.road.at(s) else { continue };
            if s - last < 1500.0 || world.road.sea(p.pos[0], p.pos[1]) > 0.0 {
                continue;
            }
            let l = [-p.dir[1], p.dir[0]];
            for side in [1.0, -1.0] {
                let at = |d: f64| [p.pos[0] + l[0] * d * side, p.pos[1] + l[1] * d * side];
                let (a, b) = (at(70.0), at(400.0));
                if world.road.sea(a[0], a[1]) < 0.3 && world.road.sea(b[0], b[1]) > 0.7 {
                    let name: &'static str =
                        Box::leak(format!("beach-{}", spots.len()).into_boxed_str());
                    spots.push((name, s));
                    let t = at(200.0);
                    looks.push((name, Vec3::new(t[0] as f32, t[1] as f32, -1.0)));
                    last = s;
                    break;
                }
            }
            if spots.len() >= 4 {
                break;
            }
        }
    }
    // APEX_WORLD=postcards: one still of each kind of postcard place found across the island, from 70 m before it.
    let mut aims: Vec<(&'static str, [f64; 2])> = Vec::new();
    if std::env::var("APEX_WORLD").is_ok_and(|v| v == "postcards") {
        world = EndlessScene::world(seed);
        spots.clear();
        let (c, origin) = world
            .road
            .continent()
            .map(|(c, o)| (c.cities.iter().map(|k| k.pos).collect::<Vec<_>>(), o))
            .unwrap();
        let mut probes: Vec<[f64; 2]> = c
            .iter()
            .map(|p| [p[0] - origin[0], p[1] - origin[1]])
            .collect();
        let (lo, hi) = probes
            .iter()
            .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            });
        for i in 0..8 {
            for j in 0..6 {
                probes.push([
                    lo[0] + (hi[0] - lo[0]) * i as f64 / 7.0,
                    lo[1] + (hi[1] - lo[1]) * j as f64 / 5.0,
                ]);
            }
        }
        let mut seen: Vec<apex_spec::endless::Postcard> = Vec::new();
        for q in probes {
            world.road.aim(q[0], q[1]);
            for card in world.road.postcards_near(q[0], q[1], 7000.0) {
                if seen.contains(&card.kind) {
                    continue;
                }
                seen.push(card.kind);
                let name: &'static str = Box::leak(
                    format!("pc-{}", card.kind.name().replace(' ', "-").to_lowercase())
                        .into_boxed_str(),
                );
                aims.push((name, card.at.pos));
                spots.push((name, card.at.s - 70.0));
                let up = match card.kind {
                    apex_spec::endless::Postcard::Lighthouse => 18.0,
                    apex_spec::endless::Postcard::Turbines => 40.0,
                    _ => 6.0,
                };
                let l = [-card.at.dir[1], card.at.dir[0]];
                let t = [
                    card.at.pos[0] + l[0] * card.side * card.out,
                    card.at.pos[1] + l[1] * card.side * card.out,
                ];
                looks.push((
                    name,
                    Vec3::new(t[0] as f32, t[1] as f32, card.at.z as f32 + up),
                ));
            }
        }
        eprintln!("postcard kinds found: {seen:?}");
    }
    // APEX_WORLD=life: one still of each kind of roadside scene, from 45 m before it.
    if std::env::var("APEX_WORLD").is_ok_and(|v| v == "life") {
        world = EndlessScene::world(seed);
        spots.clear();
        let (c, origin) = world
            .road
            .continent()
            .map(|(c, o)| (c.cities.iter().map(|k| k.pos).collect::<Vec<_>>(), o))
            .unwrap();
        let mut seen: Vec<apex_spec::endless::Life> = Vec::new();
        for p in c {
            let q = [p[0] - origin[0], p[1] - origin[1]];
            world.road.aim(q[0], q[1]);
            for sc in world.road.roadlife_near(q[0], q[1], 6000.0) {
                if seen.contains(&sc.kind) {
                    continue;
                }
                seen.push(sc.kind);
                let name: &'static str = Box::leak(
                    format!("life-{:?}", sc.kind)
                        .to_lowercase()
                        .into_boxed_str(),
                );
                aims.push((name, sc.at.pos));
                spots.push((name, sc.at.s - 18.0));
                let l = [-sc.at.dir[1], sc.at.dir[0]];
                let t = [
                    sc.at.pos[0] + l[0] * sc.side * sc.out,
                    sc.at.pos[1] + l[1] * sc.side * sc.out,
                ];
                let gz = world.road.height(t[0], t[1]) as f32;
                looks.push((name, Vec3::new(t[0] as f32, t[1] as f32, gz + 1.5)));
            }
        }
        eprintln!("life kinds found: {seen:?}");
    }
    // APEX_WORLD=great: the start and finish gates of the first few great roads found across the island.
    if std::env::var("APEX_WORLD").is_ok_and(|v| v == "great") {
        world = EndlessScene::world(seed);
        spots.clear();
        let (start, _) = world.road.start().unwrap();
        let mut n = 0;
        for k in 0..9 {
            let t = k as f64 * 0.8;
            let q = if k == 0 {
                start.pos
            } else {
                [
                    start.pos[0] + 20_000.0 * t.cos() * (1.0 + k as f64 * 0.5),
                    start.pos[1] + 15_000.0 * t.sin(),
                ]
            };
            world.road.aim(q[0], q[1]);
            for g in world.road.great_roads_near(q[0], q[1], 8000.0) {
                if n >= 4 {
                    break;
                }
                for (end, p, s) in [
                    ("start", g.start, g.s0 - 45.0),
                    ("finish", g.end, g.s1 - 45.0),
                ] {
                    let name: &'static str = Box::leak(
                        format!(
                            "great-{n}-{end}-{}",
                            g.name.replace([' ', '\''], "-").to_lowercase()
                        )
                        .into_boxed_str(),
                    );
                    aims.push((name, p.pos));
                    spots.push((name, s));
                    looks.push((
                        name,
                        Vec3::new(p.pos[0] as f32, p.pos[1] as f32, p.z as f32 + 5.0),
                    ));
                }
                n += 1;
            }
        }
    }
    // APEX_WORLD=lands: the designed island's sharp lands (canyon, dunes, rice terraces, lava fields), each from
    // the road nearest the land's middle.
    if std::env::var("APEX_WORLD").is_ok_and(|v| v == "lands") {
        world = EndlessScene::world(seed);
        spots.clear();
        let origin = world.road.continent().map(|c| c.1).unwrap();
        for (name, x, y) in [
            ("land-canyon", 146.0, 92.0),
            ("land-dunes", 136.0, 128.0),
            ("land-terraces", 190.0, 62.0),
            ("land-volcanic", 198.0, 118.0),
        ] {
            let p = apex_spec::island::to_continent(x, y);
            aims.push((name, [p[0] - origin[0], p[1] - origin[1]]));
            spots.push((name, 0.0));
        }
    }
    // APEX_AT=x,y (world m): one shot from the road nearest that point.
    if let Ok(at) = std::env::var("APEX_AT") {
        let v: Vec<f64> = at.split(',').filter_map(|t| t.parse().ok()).collect();
        if v.len() == 2 {
            world = EndlessScene::world(seed);
            spots.clear();
            aims.push(("at", [v[0], v[1]]));
            spots.push(("at", 0.0));
        }
    }
    spots.sort_by(|a, b| a.1.total_cmp(&b.1));
    eprintln!("city at {city:?}, first tunnel {tunnel:?}, shooting {spots:?}");

    for (name, mut s) in spots {
        if let Some((_, at)) = aims.iter().find(|a| a.0 == name) {
            world.road.aim(at[0], at[1]);
            // A spot at 0 m means "the road nearest this point" (lands, APEX_AT); others keep their distance.
            if s == 0.0 {
                let Some(found) = world.road.locate(at[0], at[1], 30_000.0) else {
                    eprintln!("{name}: no road near");
                    continue;
                };
                let pts = world.road.line().points();
                let (lo, hi) = (pts.front().unwrap().s, pts.back().unwrap().s);
                s = found.clamp(lo + 150.0, hi - 150.0);
                if let Some(q) = world.road.at(s) {
                    eprintln!(
                        "{name}: {:?} at {:?}",
                        world.road.biome(q.pos[0], q.pos[1]),
                        q.pos
                    );
                }
            }
        }
        let Some(p) = world.road.at(s) else {
            eprintln!("{name}: road not loaded at {s}");
            continue;
        };
        let fwd = Vec3::new(p.dir[0] as f32, p.dir[1] as f32, 0.0);
        let left = Vec3::new(-fwd.y, fwd.x, 0.0);
        let pos = Vec3::new(
            p.pos[0] as f32,
            p.pos[1] as f32,
            p.z as f32 + dims.cg_height,
        ) - left * 1.6;
        while world.update(&mut gpu.renderer, &gpu.device, pos, 400) > 0 {}
        // Traffic: two cars ahead in our lane and a van and a lorry coming the other way.
        let mut state = Vec::new();
        for (ahead, lane, kind, paint, braking, towards) in [
            (28.0, -2.2, 0.0, 1.0, 1.0, false),
            (70.0, -2.2, 0.0, 4.0, 0.0, false),
            (45.0, 2.2, 1.0, 0.0, 0.0, true),
            (110.0, 2.2, 2.0, 5.0, 0.0, true),
        ] {
            let Some(q) = world.road.at(s + ahead) else {
                continue;
            };
            let l = [-q.dir[1], q.dir[0]];
            let heading =
                q.dir[1].atan2(q.dir[0]) as f32 + if towards { std::f32::consts::PI } else { 0.0 };
            state.extend_from_slice(&[
                (q.pos[0] + l[0] * lane) as f32,
                (q.pos[1] + l[1] * lane) as f32,
                q.z as f32,
                heading,
                kind,
                paint,
                braking,
                0.0,
            ]);
        }
        traffic.set(&state, 0.0);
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
        let shot = |back: f32| {
            let at = pos - fwd * back;
            let look = looks.iter().find(|l| l.0 == name).map(|l| l.1);
            let camera = match cam.as_str() {
                _ if look.is_some() => {
                    let t = look.unwrap();
                    let to = (t - at).normalize();
                    // Water from its bank: low, most of the way across, looking over it.
                    let bank = name.starts_with("river") || name.starts_with("lake");
                    Camera {
                        eye: if bank {
                            let flat = Vec3::new(t.x - at.x, t.y - at.y, 0.0);
                            let e = at + flat * 0.6;
                            let ground = world.road.height(e.x as f64, e.y as f64) as f32;
                            Vec3::new(e.x, e.y, (ground + 2.0).max(t.z + 2.5))
                        } else if name.starts_with("beach") {
                            // Over the road's sea side, high enough to clear what stands by it.
                            let flat = Vec3::new(t.x - at.x, t.y - at.y, 0.0).normalize();
                            at + flat * 30.0 + Vec3::Z * 22.0
                        } else {
                            at - to * 25.0 + Vec3::Z * 12.0
                        },
                        target: if bank {
                            t + Vec3::new(t.x - at.x, t.y - at.y, 0.0) * 0.5
                        } else {
                            t
                        },
                        ..Camera::chase(at, fwd, 7.5, 2.4)
                    }
                }
                // Into the sun (or moon): for god rays through trees and past buildings.
                "sun" => {
                    let sd = Vec3::from(style.sun_dir());
                    let flat = Vec3::new(sd.x, sd.y, 0.0).normalize_or(fwd);
                    Camera {
                        eye: at - flat * 9.0 + Vec3::Z * 2.2,
                        target: at + flat * 40.0 + Vec3::Z * (2.0 + sd.z.max(0.0) * 40.0),
                        ..Camera::chase(at, fwd, 7.5, 2.4)
                    }
                }
                "low" => Camera {
                    eye: at + fwd * 6.0 + left * 3.0 + Vec3::Z * 0.6,
                    target: at - fwd * 4.0 + Vec3::Z * 1.0,
                    ..Camera::chase(at, fwd, 7.5, 2.4)
                },
                // Off the side of the road, down at the water: for bridges and lakesides.
                "river" => Camera {
                    eye: at + Vec3::Z * 2.0,
                    target: at + left * 55.0 + fwd * 8.0 - Vec3::Z * 3.0,
                    ..Camera::chase(at, fwd, 7.5, 2.4)
                },
                // Over the rooftops: for a city's streets and skyline.
                "aerial" => Camera {
                    eye: at - fwd * 150.0 + left * 70.0 + Vec3::Z * 110.0,
                    target: at + fwd * 160.0,
                    ..Camera::chase(at, fwd, 7.5, 2.4)
                },
                "high" => Camera {
                    eye: at - fwd * 40.0 + left * 10.0 + Vec3::Z * 30.0,
                    target: at + fwd * 40.0,
                    ..Camera::chase(at, fwd, 7.5, 2.4)
                },
                _ => Camera {
                    fov_scale,
                    ..Camera::chase(at, fwd, 7.5 + pull, 2.4 - drop)
                },
            };
            let mut items = car_items(&dims, &pose, &CarLook::default(), &meshes);
            world.items(&mut items);
            traffic.items(&mut items);
            let mut lamps: Vec<StreetLamp> = world.lamps().copied().collect();
            street::lamp_items(&lamps, camera.eye, 420.0, atmo.street, boxes, &mut items);
            lamps.extend(traffic.headlamps());
            Scene {
                camera,
                items,
                atmosphere: atmo,
                lamp: atmo.headlights.then_some(Lamp {
                    position: pos + fwd * 2.0 + Vec3::Z * 0.1,
                    direction: (fwd - Vec3::Z * 0.06).normalize(),
                    strength: atmo.lamps,
                }),
                street_lights: street::nearest_lights(&lamps, camera.eye + fwd * 30.0, atmo.street),
                range: world.range(),
                sky_glow: world.sky_glow(),
                mist: if std::env::var("APEX_MIST").is_ok_and(|v| v == "0") {
                    [0.0; 4]
                } else {
                    world.mist(atmo.night, atmo.rain)
                },
                ..Default::default()
            }
        };
        // A frame from 1.6 m back first, so the still has the move of a car at speed.
        // Full HD, so a game pixel is the size the game draws it on a 1080p screen.
        let (ww, hh) = (1920u32, 1080u32);
        gpu.render(ww, hh, &shot(1.6), &style);
        // APEX_WAKE=1 on a water shot: something ploughs across the water at 7 m/s for two seconds first, so
        // the still shows its wake (the wave square, see apex_render::waves).
        let wake_at = looks.iter().find(|l| l.0 == name).map(|l| l.1);
        let px = match wake_at {
            Some(t) if std::env::var("APEX_WAKE").is_ok() => {
                gpu.renderer.set_frame_dt(1.0 / 60.0);
                // APEX_WAKE=0 runs the same frames on still water, for a before/after pair.
                let push = if std::env::var("APEX_WAKE").as_deref() == Ok("0") {
                    0.0
                } else {
                    2.5
                };
                let side = Vec3::new(-fwd.y, fwd.x, 0.0);
                let mut last = Vec::new();
                for k in 0..120 {
                    let src = t - side * 7.0 + side * (k as f32 / 60.0 * 7.0);
                    let mut sc = shot(0.0);
                    sc.time_s = k as f32 / 60.0;
                    sc.wave_centre = Some([t.x, t.y]);
                    sc.wakes = [-0.8f32, 0.8]
                        .map(|o| apex_render::waves::Wake {
                            x: src.x + fwd.x * o,
                            y: src.y + fwd.y * o,
                            radius: 0.55,
                            push,
                        })
                        .to_vec();
                    let w = if k == 119 { ww } else { 320 };
                    let h = if k == 119 { hh } else { 180 };
                    last = gpu.render(w, h, &sc, &style).0;
                }
                last
            }
            _ => gpu.render(ww, hh, &shot(0.0), &style).0,
        };
        let file = format!(
            "{name}-{cam}{}.png",
            if weather == Weather::Rain {
                "-rain"
            } else {
                ""
            }
        );
        image::save_buffer(
            out.join(&file),
            &px,
            ww,
            hh,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        eprintln!("wrote {file}");
    }
}
