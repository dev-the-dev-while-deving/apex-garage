//! A field of computer drivers racing each other: they should pass, defend and make the odd mistake without
//! crashing into each other or needing to be put back on the track.

use apex_sim::ai::{ai_vehicle, AiDriver, Course, Rival, Skill};
use apex_sim::contact::{collide, Footprint};
use apex_sim::racing_line::CarLimits;
use apex_sim::world::{Environment, World};
use apex_sim::{Mode, TrackGround};

const MX5: &str = include_str!("../../../vehicles/mx5-nd2.json");
const TEST_LOOP: &str = include_str!("../../../tracks/test-loop.json");

struct Outcome {
    overtakes: usize,
    contacts: usize,
    resets: usize,
    laps: Vec<usize>,
    /// When each car crossed the line, s.
    crossings: Vec<Vec<f64>>,
}

/// Race `skills.len()` cars for `secs` seconds from a two-wide grid (the first skill on pole).
fn race(skills: &[Skill], secs: f64) -> Outcome {
    let spec = apex_spec::parse_vehicle(MX5).unwrap();
    let track = apex_spec::parse_track(TEST_LOOP).unwrap();
    let limits = CarLimits::from_spec(&spec).unwrap();
    let mut course = Course::new(&track, Some(&limits)).unwrap();
    course.calibrate(
        &track,
        ai_vehicle(&spec, Mode::Realistic).unwrap(),
        8,
        Environment::default(),
    );
    let fp = Footprint::from_spec(&spec).unwrap();
    let mut world = World::new(Box::new(TrackGround::new(&track)), Environment::default());
    let n = course.len();
    let mut ids = Vec::new();
    let mut drivers = Vec::new();
    for (k, s) in skills.iter().enumerate() {
        // Grid slots 8 m apart, alternating sides, behind the line.
        let i = (n - 6 - 4 * k) % n;
        let lat = if k % 2 == 0 { 2.0 } else { -2.0 };
        let p = course.point(i, lat);
        let c = course.centre[i];
        ids.push(world.add_vehicle(
            ai_vehicle(&spec, Mode::Realistic).unwrap(),
            p[0],
            p[1],
            c.dir[1].atan2(c.dir[0]),
        ));
        drivers.push(AiDriver::new(*s, seed() + k as u64 * 7919, i));
    }
    let m = skills.len();
    let mut laps = vec![0usize; m];
    let mut crossings = vec![Vec::new(); m];
    let mut last = drivers.iter().map(|d| d.index()).collect::<Vec<_>>();
    let progress = |laps: &[usize], d: &[AiDriver]| -> Vec<i64> {
        (0..m)
            .map(|k| laps[k] as i64 * n as i64 + d[k].index() as i64)
            .collect()
    };
    let order = |p: &[i64]| {
        let mut o: Vec<usize> = (0..m).collect();
        o.sort_by_key(|&k| -p[k]);
        o
    };
    // Laps start counting once a car crosses the line, so the grid (behind it) begins on lap 0.
    let mut prev = order(&progress(&laps, &drivers));
    let (mut overtakes, mut contacts, mut resets) = (0, 0, 0);
    let mut touching = vec![false; m * m];
    let dt = 0.005;
    let mut t_check = 0.0;
    let mut learnt = Vec::new();
    while world.time < secs {
        let cars: Vec<(usize, f64, f64)> = (0..m)
            .map(|k| {
                let v = world.vehicle(ids[k]);
                let i = drivers[k].index();
                (
                    i,
                    course.lateral(i, v.body.pos.x, v.body.pos.y),
                    v.forward_speed(),
                )
            })
            .collect();
        for k in 0..m {
            let me = drivers[k].index();
            let others: Vec<Rival> = (0..m)
                .filter(|&o| o != k)
                .map(|o| Rival {
                    gap: course.gap(me, cars[o].0),
                    lateral: cars[o].1,
                    speed: cars[o].2,
                })
                .filter(|r| r.gap.abs() < 60.0)
                .collect();
            let (c, reset) = drivers[k].drive(&course, world.vehicle(ids[k]), &others, dt);
            if reset {
                resets += 1;
                if std::env::var("RC_TRACE").is_ok() {
                    eprintln!(
                        "reset t {:.1} car {k} at {}",
                        world.time,
                        drivers[k].index()
                    );
                }
                let p = course.centre[drivers[k].index()];
                world.place_vehicle(ids[k], p.pos[0], p.pos[1], p.dir[1].atan2(p.dir[0]));
                let at = drivers[k].index();
                drivers[k].placed(at);
                continue;
            }
            // As the race does: the field learns where cars got into trouble.
            if let Some(at) = drivers[k].trouble.take() {
                learnt.push(at);
            }
            world.set_controls(ids[k], c);
        }
        for at in learnt.drain(..) {
            course.learn(at);
        }
        world.step(dt);
        for a in 0..m {
            for b in a + 1..m {
                let hit = collide(world.vehicle(ids[a]), fp, world.vehicle(ids[b]), fp);
                let now = hit.is_some();
                if let Some((ka, kb)) = hit {
                    let env = world.env;
                    for (id, kk) in [(ids[a], ka), (ids[b], kb)] {
                        world.vehicle_mut(id).apply_kick(&kk, &env);
                    }
                    if !touching[a * m + b] && ka.dvel.length() > 1.0 {
                        contacts += 1;
                        if std::env::var("RC_TRACE").is_ok() {
                            eprintln!(
                                "contact t {:.1} {a}-{b} at {} dv {:.1}",
                                world.time,
                                drivers[a].index(),
                                ka.dvel.length()
                            );
                        }
                    }
                }
                touching[a * m + b] = now;
            }
        }
        for k in 0..m {
            let i = drivers[k].index();
            if last[k] > n * 3 / 4 && i < n / 4 {
                laps[k] += 1;
                crossings[k].push(world.time);
                drivers[k].new_lap();
            } else if i > n * 3 / 4 && last[k] < n / 4 && laps[k] > 0 {
                laps[k] -= 1;
            }
            last[k] = i;
        }
        if world.time >= t_check {
            t_check += 0.5;
            let pr = progress(&laps, &drivers);
            let o = order(&pr);
            if std::env::var("RC_TRACE").is_ok() && (world.time * 2.0).round() as i64 % 10 == 0 {
                let lead = pr[o[0]];
                let gaps: Vec<String> = o
                    .iter()
                    .map(|&k| format!("{k}:{:.0}@{:.0}", (lead - pr[k]) as f64 * 2.0, cars[k].2))
                    .collect();
                eprintln!("t {:.0} {}", world.time, gaps.join(" "));
            }
            // Each car that gained places since the last look made that many passes.
            for (pos, &k) in o.iter().enumerate() {
                let was = prev.iter().position(|&x| x == k).unwrap();
                overtakes += was.saturating_sub(pos);
            }
            prev = o;
        }
    }
    Outcome {
        overtakes,
        contacts,
        resets,
        laps,
        crossings,
    }
}

fn skill(pace: f64, consistency: f64, aggression: f64) -> Skill {
    Skill {
        pace,
        consistency,
        aggression,
    }
}

#[test]
fn faster_drivers_fight_their_way_up_from_the_back() {
    // Six drivers on a reversed grid, slowest on pole and a percent quicker each row back. Following the racing
    // line in a train, the quick ones stayed stuck about a second back: 2 passes in four minutes.
    let skills: Vec<Skill> = (0..6)
        .map(|k| skill(0.93 + 0.01 * k as f64, 0.8, 0.5 + 0.08 * k as f64))
        .collect();
    let o = race(&skills, 240.0);
    eprintln!(
        "overtakes {} contacts {} resets {} laps {:?}",
        o.overtakes, o.contacts, o.resets, o.laps
    );
    assert!(o.overtakes >= 6, "only {} passes", o.overtakes);
    // The odd bump, but no pile-ups.
    assert!(o.contacts <= 4, "{} contacts", o.contacts);
    assert_eq!(o.resets, 0);
}

#[test]
fn equal_drivers_still_swap_places() {
    // The same car and the same pace: only racecraft and mistakes separate them.
    let skills = [skill(0.95, 0.8, 0.5); 6];
    let o = race(&skills, 240.0);
    eprintln!(
        "overtakes {} contacts {} resets {} laps {:?}",
        o.overtakes, o.contacts, o.resets, o.laps
    );
    // Before: 1 or 2 (from the start only). Now 3 to 8 across seeds.
    assert!(o.overtakes >= 3, "only {} passes", o.overtakes);
    assert!(o.contacts <= 4, "{} contacts", o.contacts);
    assert_eq!(o.resets, 0);
}

/// Try a field by hand: `RC_SK=pace,consistency,aggression,... RC_T=secs RC_TRACE=1 cargo test --release -p
/// apex-sim --test racecraft duel_probe -- --ignored --nocapture`.
#[ignore]
#[test]
fn duel_probe() {
    let a: Vec<f64> = std::env::var("RC_SK")
        .unwrap_or("0.95,0.85,0.5,0.96,0.85,0.7".into())
        .split(',')
        .map(|x| x.parse().unwrap())
        .collect();
    let skills: Vec<Skill> = a.chunks(3).map(|c| skill(c[0], c[1], c[2])).collect();
    let secs: f64 = std::env::var("RC_T")
        .map(|t| t.parse().unwrap())
        .unwrap_or(200.0);
    let o = race(&skills, secs);
    eprintln!(
        "overtakes {} contacts {} resets {} laps {:?}",
        o.overtakes, o.contacts, o.resets, o.laps
    );
    for c in &o.crossings {
        let l: Vec<String> = c
            .windows(2)
            .map(|w| format!("{:.2}", w[1] - w[0]))
            .collect();
        eprintln!("laps {}", l.join(" "));
    }
}

fn seed() -> u64 {
    std::env::var("RC_SEED")
        .map(|s| s.parse().unwrap())
        .unwrap_or(11)
}
