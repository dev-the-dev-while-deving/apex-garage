//! Where the designed island's causeways run (world metres), for stills.
use apex_spec::continent::Ground;
use apex_spec::network::highway;
use apex_spec::Endless;
fn main() {
    let e = Endless::world(1);
    let (c, o) = e.continent().unwrap();
    for k in 0..c.highways.len() {
        let r = highway(c, k);
        let (mut run, mut best, mut at) = (0, 0, 0);
        for (i, q) in r.pts.iter().enumerate() {
            if matches!(c.ground_at(q.pos[0], q.pos[1]), Ground::Land(_)) {
                run = 0
            } else {
                run += 1;
                if run > best {
                    best = run;
                    at = i - run / 2;
                }
            }
        }
        if best > 300 {
            let p = r.pts[at].pos;
            let h = &c.highways[k];
            println!(
                "H{k} {}-{} water pts {best} mid world ({:.0},{:.0})",
                c.cities[h.a].name,
                c.cities[h.b].name,
                p[0] - o[0],
                p[1] - o[1]
            );
        }
    }
}
