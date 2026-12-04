//! The online race referee. It runs inside the game server (a Cloudflare Durable Object, see `server/`) and
//! keeps one physics session per player. Players drive in their own browser and send the inputs of every tick; the
//! referee replays them through the same physics, so positions, lap times and results come from the server's
//! copy, not from what a browser claims. Cars do not collide with each other (they pass through like ghosts),
//! which keeps each player's run independent and exactly replayable.

use apex_spec::Track;
use apex_web_sim::{online::TICK, parse_mode, Session};
use wasm_bindgen::prelude::*;

/// Longest race the referee will run, laps.
pub const MAX_LAPS: u32 = 20;
/// Most players in one room.
pub const MAX_PLAYERS: usize = 8;

struct Racer {
    id: u32,
    name: String,
    car: String,
    vehicle: apex_spec::Vehicle,
    session: Option<Session>,
    tick: u32,
    finish: Option<f64>,
    laps_seen: usize,
}

/// A lap the referee saw completed.
#[derive(Clone, Debug, PartialEq)]
pub struct Lap {
    pub id: u32,
    /// 1 for the first timed lap.
    pub lap: usize,
    pub time: f64,
    /// False when the car left the track or was reset during the lap.
    pub valid: bool,
    /// This lap finished the race for this player.
    pub finished: bool,
}

pub struct Referee {
    track: Track,
    mode: String,
    laps: u32,
    racers: Vec<Racer>,
}

impl Referee {
    /// `track` is a track file (empty means the test loop); `mode` is "realistic", "fun" or "sandbox".
    pub fn new(track: &str, mode: &str, laps: u32) -> Result<Self, String> {
        Ok(Self {
            track: apex_web_sim::load_track(track)?,
            mode: mode.to_string(),
            laps: laps.clamp(1, MAX_LAPS),
            racers: Vec::new(),
        })
    }

    pub fn laps(&self) -> u32 {
        self.laps
    }

    /// Add a player with their car (a vehicle file; empty means the standard car). Answers the car's name.
    /// Cars that fail the validator are refused, the same check the garage applies to uploads.
    pub fn join(&mut self, id: u32, name: &str, vehicle: &str) -> Result<String, String> {
        if self.racers.len() >= MAX_PLAYERS {
            return Err(format!("the room is full ({MAX_PLAYERS} players)"));
        }
        let text = if vehicle.trim().is_empty() {
            apex_web_sim::MX5
        } else {
            vehicle
        };
        let spec = apex_spec::parse_vehicle(text).map_err(|e| e.to_string())?;
        let report = apex_spec::validate_vehicle(&spec);
        let errors: Vec<String> = report
            .errors()
            .map(|i| format!("{}: {}", i.path, i.message))
            .collect();
        if !errors.is_empty() {
            return Err(format!("this car has problems: {}", errors.join("; ")));
        }
        // Make sure the physics accepts it before the race, not at the start line.
        Session::new(spec.clone(), &self.track, parse_mode(&self.mode))?;
        let car = spec.name.clone();
        self.racers.retain(|r| r.id != id);
        self.racers.push(Racer {
            id,
            name: name.chars().take(16).collect(),
            car: car.clone(),
            vehicle: spec,
            session: None,
            tick: 0,
            finish: None,
            laps_seen: 0,
        });
        Ok(car)
    }

    pub fn leave(&mut self, id: u32) {
        self.racers.retain(|r| r.id != id);
    }

    /// Put every player on the start line at tick 0.
    pub fn start(&mut self) -> Result<(), String> {
        for r in &mut self.racers {
            r.session = Some(Session::new(
                r.vehicle.clone(),
                &self.track,
                parse_mode(&self.mode),
            )?);
            r.tick = 0;
            r.finish = None;
            r.laps_seen = 0;
        }
        Ok(())
    }

    /// Replay a player's inputs for ticks `from`, `from + 1`, ... Refused if they don't follow on from the last
    /// tick received, or run past `max_tick` (the race clock: nobody can drive faster than real time).
    /// Answers the laps completed during these ticks.
    pub fn inputs(
        &mut self,
        id: u32,
        from: u32,
        inputs: &[u32],
        max_tick: u32,
    ) -> Result<Vec<Lap>, String> {
        let laps = self.laps as usize;
        let r = self
            .racers
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or("not in this race")?;
        let session = r.session.as_mut().ok_or("the race has not started")?;
        if r.finish.is_some() {
            return Ok(Vec::new());
        }
        if from != r.tick {
            return Err(format!("expected tick {}, got {from}", r.tick));
        }
        if from as u64 + inputs.len() as u64 > max_tick as u64 {
            return Err("inputs ahead of the race clock".into());
        }
        let mut out = Vec::new();
        for &input in inputs {
            session.step_packed(input);
            r.tick += 1;
            let done = session.completed_laps();
            while r.laps_seen < done.len() {
                let t = done[r.laps_seen];
                r.laps_seen += 1;
                let finished = r.laps_seen >= laps;
                out.push(Lap {
                    id,
                    lap: r.laps_seen,
                    time: t.abs(),
                    valid: t > 0.0,
                    finished,
                });
                if finished {
                    r.finish = Some(r.tick as f64 * TICK);
                }
            }
            if r.finish.is_some() {
                break;
            }
        }
        Ok(out)
    }

    /// Every car, 13 numbers each: id, tick, position x y z, rotation x y z w, speed km/h, current lap,
    /// progress round the lap (0-1), finished (1/0). Cars not yet started are left out.
    pub fn snapshot(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.racers.len() * 13);
        for r in &self.racers {
            let Some(s) = &r.session else { continue };
            let st = s.state();
            out.extend_from_slice(&[r.id as f32, r.tick as f32]);
            out.extend_from_slice(&st[0..7]);
            out.extend_from_slice(&[
                st[27],
                st[30],
                s.progress() as f32,
                f32::from(r.finish.is_some()),
            ]);
        }
        out
    }

    pub fn all_finished(&self) -> bool {
        !self.racers.is_empty() && self.racers.iter().all(|r| r.finish.is_some())
    }

    /// Players in race order: finishers by time, then the rest by distance covered. JSON array of
    /// `{id, name, car, finish (s or null), laps (completed), best (best valid lap, s, or null)}`.
    pub fn standings(&self) -> serde_json::Value {
        let mut order: Vec<&Racer> = self.racers.iter().collect();
        let key = |r: &Racer| -> (u8, f64) {
            match (r.finish, &r.session) {
                (Some(t), _) => (0, t),
                (None, Some(s)) => (1, -distance(s)),
                (None, None) => (2, 0.0),
            }
        };
        order.sort_by(|a, b| {
            key(a)
                .partial_cmp(&key(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        serde_json::Value::Array(
            order
                .iter()
                .map(|r| {
                    let best = r.session.as_ref().and_then(|s| s.best_lap());
                    serde_json::json!({
                        "id": r.id, "name": r.name, "car": r.car, "finish": r.finish,
                        "laps": r.laps_seen, "best": best,
                    })
                })
                .collect(),
        )
    }
}

/// Laps covered: the current lap plus progress round it. Before the first crossing the car is just behind the
/// line (progress near 1, lap 0), which counts as slightly less than zero.
fn distance(s: &Session) -> f64 {
    let lap = s.state()[30] as f64;
    let p = s.progress();
    if lap == 0.0 && p > 0.5 {
        p - 1.0
    } else {
        lap - 1.0 + p
    }
}

/// The referee, for the server's JavaScript.
#[wasm_bindgen]
pub struct RaceReferee(Referee);

#[wasm_bindgen]
impl RaceReferee {
    #[wasm_bindgen(constructor)]
    pub fn new(track: &str, mode: &str, laps: u32) -> Result<RaceReferee, JsError> {
        Referee::new(track, mode, laps)
            .map(RaceReferee)
            .map_err(|e| JsError::new(&e))
    }

    pub fn join(&mut self, id: u32, name: &str, vehicle: &str) -> Result<String, JsError> {
        self.0.join(id, name, vehicle).map_err(|e| JsError::new(&e))
    }

    pub fn leave(&mut self, id: u32) {
        self.0.leave(id);
    }

    pub fn start(&mut self) -> Result<(), JsError> {
        self.0.start().map_err(|e| JsError::new(&e))
    }

    /// Answers the laps completed as JSON: `[{id, lap, time, valid, finished}]`.
    pub fn inputs(
        &mut self,
        id: u32,
        from: u32,
        inputs: &[u32],
        max_tick: u32,
    ) -> Result<String, JsError> {
        let laps = self
            .0
            .inputs(id, from, inputs, max_tick)
            .map_err(|e| JsError::new(&e))?;
        Ok(serde_json::Value::Array(
            laps.iter()
                .map(|l| {
                    serde_json::json!({"id": l.id, "lap": l.lap, "time": l.time, "valid": l.valid, "finished": l.finished})
                })
                .collect(),
        )
        .to_string())
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.0.snapshot()
    }

    pub fn all_finished(&self) -> bool {
        self.0.all_finished()
    }

    pub fn standings_json(&self) -> String {
        self.0.standings().to_string()
    }
}

/// A short fingerprint of a track file's layout, for leaderboards (the same layout always gets the same key).
#[wasm_bindgen]
pub fn track_key(track: &str) -> Result<String, JsError> {
    let t = apex_web_sim::load_track(track).map_err(|e| JsError::new(&e))?;
    let mut text = format!("{}|{}|{:?}", t.width_m, t.kerb_width_m, t.control_points);
    // Hills make a different layout; flat tracks keep the keys (and leaderboards) they had before hills.
    if t.is_hilly() {
        text += &format!("|{:?}", t.heights_m);
    }
    // FNV-1a, 64-bit.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    Ok(format!("{h:016x}"))
}
