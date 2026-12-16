//! Scan many seeds' worlds for placement-rule breaks: `cargo run --release -p apex-render --example rule_scan -- SEEDS KM`.
use apex_render::rules::{scan, Rule};
use std::collections::HashMap;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let seeds: u64 = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(10);
    let km: f64 = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(10.0);
    let first: u64 = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut total: HashMap<Rule, usize> = HashMap::new();
    for seed in first..first + seeds {
        let v = scan(seed, km * 1000.0, |id| id % 2 == 0);
        let mut by: HashMap<Rule, usize> = HashMap::new();
        for x in &v {
            *by.entry(x.rule).or_default() += 1;
        }
        println!("seed {seed}: {by:?}");
        let mut seen = std::collections::HashSet::new();
        for x in v.iter() {
            if seen.insert((x.rule, format!("{:?}", x.job))) && seen.len() < 14 {
                println!(
                    "   {:?} {:?} {:.0},{:.0},{:.1} {}",
                    x.rule, x.job, x.pos[0], x.pos[1], x.pos[2], x.note
                );
            }
        }
        for (k, n) in by {
            *total.entry(k).or_default() += n;
        }
    }
    println!("TOTAL {total:?}");
}
