//! The online race referee. It runs inside the game server (a Cloudflare Durable Object, see `server/`) and
//! keeps one physics session per player. Players drive in their own browser and send the inputs of every tick; the
//! referee replays them through the same physics, so positions, lap times and results come from the server's
//! copy, not from what a browser claims.
//!
//! Cars collide. The referee steps every player's car together, one tick at a time, once it has everyone's input
//! for that tick, then checks each pair of cars for contact (`apex_sim::contact`). A contact gives each car a
//! push, which the referee applies and sends to those players: their browsers wind back to that tick, apply the
//! same push and replay their inputs since, so both copies stay identical. A player whose inputs fall more than
//! [`LAG_TICKS`] behind the race clock (a dropped connection) stops holding the others up: from then on their car
//! is replayed on its own and passes through the others like a ghost.

pub mod hub;

use std::collections::VecDeque;
use std::sync::Arc;

use apex_sim::Footprint;
use apex_spec::{Terrain, Track};
use apex_web_sim::{online::TICK, parse_mode, Session};
use wasm_bindgen::prelude::*;

/// Longest race the referee will run, laps.
pub const MAX_LAPS: u32 = 20;
/// Most players in one room.
pub const MAX_PLAYERS: usize = 8;
/// How far a player's inputs may fall behind the race clock before their car stops colliding: 3 s.
pub const LAG_TICKS: u32 = 300;
/// The slack the server allows ahead of its clock (see `server/src/index.ts`), in ticks.
pub const CLOCK_SLACK_TICKS: u32 = 50;

struct Racer {
    id: u32,
    name: String,
    car: String,
    vehicle: apex_spec::Vehicle,
    session: Option<Session>,
    footprint: Footprint,
    /// Ticks stepped.
    tick: u32,
    /// Inputs received but not yet stepped (waiting for the other players' inputs for the same ticks).
    queue: VecDeque<u32>,
    /// Lagging too far behind: replayed on its own, without collisions.
    ghost: bool,
    finish: Option<f64>,
    laps_seen: usize,
}

impl Racer {
    fn received(&self) -> u32 {
        self.tick + self.queue.len() as u32
    }

    /// Racing and colliding: started, not finished, not a ghost.
    fn in_pack(&self) -> bool {
        self.session.is_some() && self.finish.is_none() && !self.ghost
    }

    /// Step the next queued input, appending any completed laps to `out`.
    fn step(&mut self, laps: usize, out: &mut Vec<Lap>) {
        let (Some(session), Some(input)) = (self.session.as_mut(), self.queue.pop_front()) else {
            return;
        };
        session.step_packed(input);
        self.tick += 1;
        let done = session.completed_laps();
        while self.laps_seen < done.len() {
            let t = done[self.laps_seen];
            self.laps_seen += 1;
            let finished = self.laps_seen >= laps;
            out.push(Lap {
                id: self.id,
                lap: self.laps_seen,
                time: t.abs(),
                valid: t > 0.0,
                finished,
            });
            if finished {
                self.finish = Some(self.tick as f64 * TICK);
                self.queue.clear();
                break;
            }
        }
    }
}

/// A push the referee gave a car after a contact.
#[derive(Clone, Debug, PartialEq)]
pub struct KickEvent {
    pub id: u32,
    /// Applied after this many ticks.
    pub tick: u32,
    pub kick: [f64; 9],
}

/// What happened while stepping.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub laps: Vec<Lap>,
    pub kicks: Vec<KickEvent>,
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
    terrain: Arc<Terrain>,
    mode: String,
    laps: u32,
    racers: Vec<Racer>,
    /// Reusable scratch buffer of racer indices in the colliding pack.
    pack: Vec<usize>,
}

impl Referee {
    /// `track` is a track file (empty means the test loop); `mode` is "realistic", "fun" or "sandbox".
    pub fn new(track: &str, mode: &str, laps: u32) -> Result<Self, String> {
        let track = apex_web_sim::load_track(track)?;
        let terrain = Arc::new(Terrain::new(&track));
        Ok(Self {
            track,
            terrain,
            mode: mode.to_string(),
            laps: laps.clamp(1, MAX_LAPS),
            racers: Vec::new(),
            pack: Vec::with_capacity(MAX_PLAYERS),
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
        let footprint = Session::with_terrain(
            spec.clone(),
            &self.track,
            Arc::clone(&self.terrain),
            parse_mode(&self.mode),
        )?
        .footprint();
        let car = spec.name.clone();
        self.racers.retain(|r| r.id != id);
        self.racers.push(Racer {
            id,
            name: name.chars().take(16).collect(),
            car: car.clone(),
            vehicle: spec,
            session: None,
            footprint,
            tick: 0,
            queue: VecDeque::new(),
            ghost: false,
            finish: None,
            laps_seen: 0,
        });
        Ok(car)
    }

    pub fn leave(&mut self, id: u32) {
        self.racers.retain(|r| r.id != id);
    }

    /// Player ids in grid order (slot 0 first), for the browsers to start in the same places.
    pub fn grid(&self) -> Vec<u32> {
        self.racers.iter().map(|r| r.id).collect()
    }

    /// Put every player on the starting grid at tick 0, in the order they joined (see [`Referee::grid`]).
    pub fn start(&mut self) -> Result<(), String> {
        for (slot, r) in self.racers.iter_mut().enumerate() {
            let mut s = Session::with_terrain(
                r.vehicle.clone(),
                &self.track,
                Arc::clone(&self.terrain),
                parse_mode(&self.mode),
            )?;
            s.grid_slot(slot);
            r.session = Some(s);
            r.tick = 0;
            r.queue.clear();
            r.ghost = false;
            r.finish = None;
            r.laps_seen = 0;
        }
        Ok(())
    }

    /// Take a player's inputs for ticks `from`, `from + 1`, ... and step every car as far as everyone's inputs
    /// allow. Refused if they don't follow on from the last tick received, or run past `max_tick` (the race
    /// clock plus slack: nobody can drive faster than real time). Answers the laps completed and the pushes given.
    pub fn inputs(
        &mut self,
        id: u32,
        from: u32,
        inputs: &[u32],
        max_tick: u32,
    ) -> Result<Outcome, String> {
        let r = self
            .racers
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or("not in this race")?;
        if r.session.is_none() {
            return Err("the race has not started".into());
        }
        if r.finish.is_some() {
            return Ok(Outcome::default());
        }
        if from != r.received() {
            return Err(format!("expected tick {}, got {from}", r.received()));
        }
        if from as u64 + inputs.len() as u64 > max_tick as u64 {
            return Err("inputs ahead of the race clock".into());
        }
        r.queue.extend(inputs);
        // Anyone far behind the clock stops holding the pack up.
        let clock = max_tick.saturating_sub(CLOCK_SLACK_TICKS);
        for r in &mut self.racers {
            if r.in_pack() && clock > r.received() + LAG_TICKS {
                r.ghost = true;
            }
        }
        Ok(self.advance())
    }

    /// Step ghosts through everything they sent, and the pack together for every tick all of them have sent,
    /// with contacts after each tick.
    fn advance(&mut self) -> Outcome {
        let laps = self.laps as usize;
        let mut out = Outcome::default();
        for r in &mut self.racers {
            if r.ghost {
                while r.finish.is_none() && !r.queue.is_empty() {
                    r.step(laps, &mut out.laps);
                }
            }
        }
        loop {
            self.pack.clear();
            for (i, r) in self.racers.iter().enumerate() {
                if r.in_pack() {
                    self.pack.push(i);
                }
            }
            if self.pack.is_empty() || self.pack.iter().any(|&i| self.racers[i].queue.is_empty()) {
                break;
            }
            for &i in &self.pack {
                self.racers[i].step(laps, &mut out.laps);
            }
            self.pack.retain(|&i| self.racers[i].finish.is_none());
            for (n, &i) in self.pack.iter().enumerate() {
                for &j in &self.pack[n + 1..] {
                    let (a, b) = (&self.racers[i], &self.racers[j]);
                    let (Some(sa), Some(sb)) = (&a.session, &b.session) else {
                        continue;
                    };
                    let Some((ka, kb)) = apex_sim::contact::collide(
                        &sa.world().vehicles()[0],
                        a.footprint,
                        &sb.world().vehicles()[0],
                        b.footprint,
                    ) else {
                        continue;
                    };
                    for (idx, k) in [(i, ka), (j, kb)] {
                        let r = &mut self.racers[idx];
                        if let Some(s) = r.session.as_mut() {
                            s.apply_kick(&k);
                        }
                        out.kicks.push(KickEvent {
                            id: r.id,
                            tick: r.tick,
                            kick: k.to_array(),
                        });
                    }
                }
            }
        }
        out
    }

    /// Every car, 13 numbers each: id, tick, position x y z, rotation x y z w, speed km/h, current lap,
    /// progress round the lap (0-1), finished (1/0). Cars not yet started are left out.
    pub fn snapshot(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.racers.len() * 13);
        for r in &self.racers {
            let Some(s) = &r.session else { continue };
            let v = &s.world().vehicles()[0];
            let b = &v.body;
            out.extend_from_slice(&[
                r.id as f32,
                r.tick as f32,
                b.pos.x as f32,
                b.pos.y as f32,
                b.pos.z as f32,
                b.rot.x as f32,
                b.rot.y as f32,
                b.rot.z as f32,
                b.rot.w as f32,
                (v.speed() * 3.6) as f32,
                s.lap() as f32,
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
        let mut order: Vec<((u8, f64), &Racer)> = self
            .racers
            .iter()
            .map(|r| {
                let key = match (r.finish, &r.session) {
                    (Some(t), _) => (0, t),
                    (None, Some(s)) => (1, -distance(s)),
                    (None, None) => (2, 0.0),
                };
                (key, r)
            })
            .collect();
        order.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        serde_json::Value::Array(
            order
                .iter()
                .map(|(_, r)| {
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
    let lap = s.lap() as f64;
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

    /// Answers the laps completed and the pushes from contacts as JSON:
    /// `{laps: [{id, lap, time, valid, finished}], kicks: [{id, tick, k: [9 numbers]}]}`.
    pub fn inputs(
        &mut self,
        id: u32,
        from: u32,
        inputs: &[u32],
        max_tick: u32,
    ) -> Result<String, JsError> {
        let out = self
            .0
            .inputs(id, from, inputs, max_tick)
            .map_err(|e| JsError::new(&e))?;
        if out.laps.is_empty() && out.kicks.is_empty() {
            return Ok(r#"{"laps":[],"kicks":[]}"#.into());
        }
        let laps: Vec<serde_json::Value> = out
            .laps
            .iter()
            .map(|l| {
                serde_json::json!({"id": l.id, "lap": l.lap, "time": l.time, "valid": l.valid, "finished": l.finished})
            })
            .collect();
        let kicks: Vec<serde_json::Value> = out
            .kicks
            .iter()
            .map(|k| serde_json::json!({"id": k.id, "tick": k.tick, "k": k.kick}))
            .collect();
        Ok(serde_json::json!({ "laps": laps, "kicks": kicks }).to_string())
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.0.snapshot()
    }

    pub fn grid(&self) -> Vec<u32> {
        self.0.grid()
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

/// Check a build shared to the hub (JSON) and measure its class: `{ok: true, car, pi, class, parts}` or
/// `{ok: false, error}`. See [`hub::check_build`].
#[wasm_bindgen]
pub fn hub_check(payload: &str) -> String {
    let out = serde_json::from_str(payload)
        .map_err(|e| format!("not JSON: {e}"))
        .and_then(|v| hub::check_build(&v));
    match out {
        Ok(mut v) => {
            v["ok"] = true.into();
            v.to_string()
        }
        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
    }
}

/// Rebuild a vehicle from a structured build (`{car, build, parts}`):
/// `{ok: true, car, vehicle, pi, class, parts, custom}` or `{ok: false, error}`.
/// See [`hub::rebuild_vehicle`].
#[wasm_bindgen]
pub fn rebuild_vehicle(payload: &str) -> String {
    let out = serde_json::from_str(payload)
        .map_err(|e| format!("not JSON: {e}"))
        .and_then(|v| hub::rebuild_vehicle(&v));
    match out {
        Ok(mut v) => {
            v["ok"] = true.into();
            v.to_string()
        }
        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
    }
}

/// The class of a vehicle file: `{pi, class, lap_s}`, or an error.
#[wasm_bindgen]
pub fn vehicle_class(vehicle: &str) -> Result<String, JsError> {
    hub::vehicle_class(vehicle)
        .map(|v| v.to_string())
        .map_err(|e| JsError::new(&e))
}

/// An event's challenge (`kind` "daily" with a day, "weekly" with a week), without its car and track files:
/// `{kind, day, week, track_id, track_name, car_id, car_name, mode, laps}`.
#[wasm_bindgen]
pub fn event_info(kind: &str, id: u32) -> Result<String, JsError> {
    let mut v = apex_web_sim::daily::event(kind, id)
        .ok_or_else(|| JsError::new("no such event"))?
        .to_json();
    if let Some(o) = v.as_object_mut() {
        o.remove("track");
        o.remove("vehicle");
    }
    Ok(v.to_string())
}

/// An event run judged a slice at a time (see [`apex_web_sim::daily::Judging`]), so each request to the server
/// stays within a small CPU allowance.
#[wasm_bindgen]
pub struct RunJudge(apex_web_sim::daily::Judging);

#[wasm_bindgen]
impl RunJudge {
    #[wasm_bindgen(constructor)]
    pub fn new(kind: &str, id: u32, inputs: &[u32]) -> Result<RunJudge, JsError> {
        let c =
            apex_web_sim::daily::event(kind, id).ok_or_else(|| JsError::new("no such event"))?;
        apex_web_sim::daily::Judging::new(&c, inputs.to_vec())
            .map(RunJudge)
            .map_err(|e| JsError::new(&e))
    }

    /// Replay up to `ticks` more ticks: `{done: false, at, of}`, or once judged `{done: true, ok: true, time,
    /// laps}` / `{done: true, ok: false, error}`.
    pub fn step(&mut self, ticks: u32) -> String {
        match self.0.step(ticks as usize) {
            None => {
                let (at, of) = self.0.progress();
                serde_json::json!({ "done": false, "at": at, "of": of }).to_string()
            }
            Some(Ok(r)) => {
                serde_json::json!({ "done": true, "ok": true, "time": r.time, "laps": r.laps })
                    .to_string()
            }
            Some(Err(e)) => {
                serde_json::json!({ "done": true, "ok": false, "error": e }).to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_serpentine_track(pairs: usize, len: f64, spacing: f64) -> String {
        let mut pts = Vec::new();
        let r = spacing * 0.5;
        let segs = (len / 30.0).round().max(1.0) as usize;
        for k in 0..pairs {
            let y0 = (2 * k) as f64 * spacing;
            let y1 = (2 * k + 1) as f64 * spacing;
            for j in 0..=segs {
                pts.push([len * (j as f64 / segs as f64), y0]);
            }
            pts.push([len + r, y0 + r]);
            for j in (0..=segs).rev() {
                pts.push([len * (j as f64 / segs as f64), y1]);
            }
            if k + 1 < pairs {
                pts.push([-r, y1 + r]);
            }
        }
        let x_ret = -spacing * 3.0;
        let y_top = (2 * pairs - 1) as f64 * spacing;
        pts.push([x_ret, y_top]);
        let ret_segs = (y_top / 30.0).round().max(1.0) as usize;
        for j in (1..ret_segs).rev() {
            pts.push([x_ret, y_top * (j as f64 / ret_segs as f64)]);
        }
        pts.push([x_ret, 0.0]);
        serde_json::json!({
            "format": apex_spec::TRACK_FORMAT,
            "id": "serpentine",
            "name": "Serpentine",
            "width_m": 4.0,
            "kerb_width_m": 0.0,
            "runoff_m": 60.0,
            "control_points": pts,
        })
        .to_string()
    }

    #[test]
    fn dense_serpentine_referee_join_and_start_reuse_shared_terrain() {
        let json = build_serpentine_track(55, 240.0, 8.0);
        let parsed = apex_spec::parse_track(&json).unwrap();
        assert!(parsed.problems().is_empty(), "{:?}", parsed.problems());
        assert!(parsed.length() > 25_000.0, "length {}", parsed.length());

        let mut referee = Referee::new(&json, "fun", 3).unwrap();
        let t = std::time::Instant::now();
        referee.join(1, "p1", "").unwrap();
        assert!(
            t.elapsed().as_millis() < 500,
            "Referee::join took {} ms",
            t.elapsed().as_millis()
        );
        referee.join(2, "p2", "").unwrap();

        let t_start = std::time::Instant::now();
        referee.start().unwrap();
        assert!(
            t_start.elapsed().as_millis() < 500,
            "Referee::start took {} ms",
            t_start.elapsed().as_millis()
        );
        // Both sessions share the exact same Terrain allocation as the Referee.
        assert_eq!(Arc::strong_count(&referee.terrain), 3);
    }
}
