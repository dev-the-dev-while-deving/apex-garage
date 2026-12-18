//! Which game land lies under each of the designed island's land middles, and where its nearest road runs.
//! `cargo run --release -p apex-spec --example island_probe`
use apex_spec::island::{to_continent, LANDS};
use apex_spec::Endless;

fn main() {
    let mut e = Endless::world(1);
    let origin = e.continent().unwrap().1;
    for (name, x, y, _) in LANDS {
        let p = to_continent(x, y);
        let (wx, wy) = (p[0] - origin[0], p[1] - origin[1]);
        e.aim(wx, wy);
        let road = e.locate(wx, wy, 30_000.0).and_then(|s| e.at(s));
        let at = road.map(|r| (r.pos, e.biome(r.pos[0], r.pos[1])));
        println!("{name:16} middle {:?}  road {:?}", e.biome(wx, wy), at);
    }
}
