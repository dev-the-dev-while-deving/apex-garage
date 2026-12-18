//! Seed farm: build many continents and check the world rules over all of them.
//! `cargo run --release -p apex-spec --example seed_farm -- [seeds] [first]`
use apex_spec::continent::{rule_breaks, Continent, Ground, CELL, N};
use apex_spec::{network, region};
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let count: u64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(100);
    let first: u64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(1);
    let (mut bad, mut ms, mut land, mut cities, mut hw, mut rivers) = (0, 0.0, 0.0, 0, 0.0, 0.0);
    for seed in first..first + count {
        let t = Instant::now();
        let c = Continent::new(seed);
        ms += t.elapsed().as_secs_f64() * 1000.0;
        let mut breaks = rule_breaks(&c);
        // Region rules in the 50 km round the first three cities.
        for city in c.cities.iter().take(3) {
            let r =
                region::rule_breaks(&c, city.pos[0] - 25_000.0, city.pos[1] - 25_000.0, 50_000.0);
            breaks.extend(r.into_iter().map(|b| format!("near {}: {b}", city.name)));
        }
        // Drivable road rules within 10 km of the first city.
        if let Some(city) = c.cities.first() {
            let roads = network::roads_near(&c, city.pos, 10_000.0);
            let r = network::rule_breaks(&c, &roads);
            breaks.extend(
                r.into_iter()
                    .map(|b| format!("roads near {}: {b}", city.name)),
            );
        }
        if !breaks.is_empty() {
            bad += 1;
            println!("seed {seed}: {}", breaks.join("; "));
        }
        let cell_km2 = (CELL / 1000.0).powi(2);
        land += c
            .ground
            .iter()
            .filter(|g| matches!(g, Ground::Land(_)))
            .count() as f64
            * cell_km2;
        cities += c.cities.len();
        hw += c
            .highways
            .iter()
            .map(|h| h.cells.len() as f64 * CELL / 1000.0)
            .sum::<f64>();
        rivers += (0..N * N).filter(|&i| c.river(i)).count() as f64 * CELL / 1000.0;
    }
    let k = count as f64;
    println!(
        "{count} seeds, {bad} breaking rules. Average: {:.0} ms to build, {:.0} km2 land, {:.1} cities, {:.0} km highway, {:.0} km river",
        ms / k, land / k, cities as f64 / k, hw / k, rivers / k
    );
}
