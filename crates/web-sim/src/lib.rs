//! The physics side of the browser game. It runs in a Web Worker, so rendering and the page never slow the
//! simulation down. The page sends controls; the worker steps the physics and posts back [`Session::state`].

pub mod bake;
#[cfg(feature = "full-catalog")]
pub mod daily;
pub mod events;
pub mod garage;
pub mod laps;
pub mod online;
pub mod race;
pub mod session;
pub mod sound;
pub mod traffic;

use apex_sim::Controls;
use wasm_bindgen::prelude::*;

pub use session::{parse_mode, Session, STATE_LEN};

/// The standard road car, built in when the full catalog is enabled.
#[cfg(feature = "full-catalog")]
pub const MX5: &str = include_str!("../../../vehicles/mx5-nd2.json");
/// The V1.0 F1 car, always built in.
pub const F1_2025: &str = include_str!("../../../vehicles/f1-2025.json");
#[cfg(feature = "full-catalog")]
const DEFAULT_VEHICLE: &str = MX5;
#[cfg(not(feature = "full-catalog"))]
const DEFAULT_VEHICLE: &str = F1_2025;
/// Every car the garage offers as a starting point, the standard car first.
#[cfg(feature = "full-catalog")]
pub const STOCK_CARS: &[&str] = &[
    MX5,
    include_str!("../../../vehicles/hot-hatch-gti-mk8.json"),
    include_str!("../../../vehicles/rotary-rx8.json"),
    include_str!("../../../vehicles/flat6-cayman-gt4.json"),
    include_str!("../../../vehicles/v8-gt-amg-gt.json"),
    include_str!("../../../vehicles/v10-supercar-lfa.json"),
    F1_2025,
];
/// V1.0 browser builds ship only the F1 car.
#[cfg(not(feature = "full-catalog"))]
pub const STOCK_CARS: &[&str] = &[F1_2025];
pub const TEST_LOOP: &str = include_str!("../../../tracks/test-loop.json");
#[cfg(feature = "full-catalog")]
pub const HILL_LOOP: &str = include_str!("../../../tracks/hill-loop.json");
#[cfg(feature = "full-catalog")]
pub const PROVING_GROUND: &str = include_str!("../../../tracks/proving-ground.json");
/// Real circuits, laid out from public map data (see each file's `source`).
#[cfg(feature = "full-catalog")]
pub const REAL_TRACKS: &[&str] = &[
    include_str!("../../../tracks/silverstone.json"),
    include_str!("../../../tracks/suzuka.json"),
    include_str!("../../../tracks/spa.json"),
    include_str!("../../../tracks/monza.json"),
    include_str!("../../../tracks/interlagos.json"),
    include_str!("../../../tracks/spielberg.json"),
    include_str!("../../../tracks/nurburgring-gp.json"),
    include_str!("../../../tracks/catalunya.json"),
];

/// One driving session, for JavaScript.
#[wasm_bindgen]
pub struct SimCore {
    session: Session,
    track: apex_spec::Track,
    /// Online: ticks stepped, and for each recent tick the state before it and its input, so a collision the
    /// server reports for a past tick can be replayed exactly (see [`SimCore::kick`]).
    ticks: u32,
    log: std::collections::VecDeque<(u32, session::SessionSnapshot, u32)>,
}

impl SimCore {
    /// The session, for native tests.
    pub fn session(&self) -> &Session {
        &self.session
    }
}

/// How many recent online ticks can be wound back: 5 s at 10 ms.
const ROLLBACK_TICKS: usize = 500;

#[wasm_bindgen]
impl SimCore {
    /// `mode` is "realistic", "fun" or "sandbox". `vehicle` is a vehicle file (JSON); empty means the standard car.
    /// `track` is a track file (JSON); empty means the test loop. A track with problems is refused.
    #[wasm_bindgen(constructor)]
    pub fn new(mode: &str, vehicle: &str, track: &str) -> Result<SimCore, JsError> {
        let text = if vehicle.trim().is_empty() {
            DEFAULT_VEHICLE
        } else {
            vehicle
        };
        let spec = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
        let track = load_track(track).map_err(|e| JsError::new(&e))?;
        let session = Session::new(spec, &track, parse_mode(mode)).map_err(|e| JsError::new(&e))?;
        Ok(SimCore {
            session,
            track,
            ticks: 0,
            log: std::collections::VecDeque::new(),
        })
    }

    /// A session on the endless road generated from `seed` (see [`apex_spec::Endless`]).
    pub fn endless(mode: &str, vehicle: &str, seed: u32) -> Result<SimCore, JsError> {
        let text = if vehicle.trim().is_empty() {
            DEFAULT_VEHICLE
        } else {
            vehicle
        };
        let spec = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
        let session = Session::new_world(spec, seed as u64, parse_mode(mode))
            .map_err(|e| JsError::new(&e))?;
        let track = load_track("").map_err(|e| JsError::new(&e))?;
        Ok(SimCore {
            session,
            track,
            ticks: 0,
            log: std::collections::VecDeque::new(),
        })
    }

    /// Driver inputs. `clutch` below 0 leaves the clutch to the automatic clutch. Shift requests are one-shot.
    #[allow(clippy::too_many_arguments)]
    pub fn set_controls(
        &mut self,
        throttle: f64,
        brake: f64,
        steer: f64,
        handbrake: f64,
        clutch: f64,
        shift_up: bool,
        shift_down: bool,
    ) {
        self.session.set_controls(Controls {
            throttle: throttle.clamp(0.0, 1.0),
            brake: brake.clamp(0.0, 1.0),
            steer: steer.clamp(-1.0, 1.0),
            handbrake: handbrake.clamp(0.0, 1.0),
            clutch: (clutch >= 0.0).then(|| clutch.min(1.0)),
            shift_up,
            shift_down,
        });
    }

    pub fn step(&mut self, dt: f64) {
        self.session.step(dt);
    }

    /// Step one online tick ([`online::TICK`]) with a packed input (see [`online::pack`]).
    pub fn step_input(&mut self, input: u32) {
        self.log.push_back((self.ticks, self.session.save(), input));
        if self.log.len() > ROLLBACK_TICKS {
            self.log.pop_front();
        }
        self.session.step_packed(input);
        self.ticks += 1;
    }

    /// Online: start from this place on the grid (see [`Session::grid_slot`]), as the server does.
    pub fn grid_slot(&mut self, slot: usize) {
        self.session.grid_slot(slot);
    }

    /// Online ticks stepped so far.
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    /// The server found our car touching another after `tick` ticks: wind back to that moment, apply the same
    /// push (9 numbers, see `apex_sim::contact::Kick`), and replay our inputs since, so we stay in step with the
    /// server's copy. Answers false if the tick is too old to wind back to (the push is then applied now).
    pub fn kick(&mut self, tick: u32, kick: &[f64]) -> bool {
        let Some(k) = apex_sim::Kick::from_slice(kick) else {
            return false;
        };
        if tick >= self.ticks {
            self.session.apply_kick(&k);
            return true;
        }
        let Some(at) = self.log.iter().position(|e| e.0 == tick) else {
            self.session.apply_kick(&k);
            return false;
        };
        let entries: Vec<(u32, session::SessionSnapshot, u32)> = self.log.drain(at..).collect();
        // The first entry holds the state after `tick` ticks, before the next one.
        self.session.restore(&entries[0].1);
        self.ticks = tick;
        self.session.apply_kick(&k);
        for (_, _, input) in entries {
            self.step_input(input);
        }
        true
    }

    /// See [`Session::state`] for the layout.
    pub fn state(&self) -> Vec<f32> {
        self.session.state().to_vec()
    }

    /// How busy Endless mode's road is: a share of the usual traffic (0 none).
    pub fn set_traffic_density(&mut self, density: f64) {
        if let Some(t) = self.session.traffic_mut() {
            t.density = density.clamp(0.0, 2.0);
        }
    }

    /// Something just set up on the endless road ahead ("COWS ON THE ROAD AHEAD"...), once; "" when nothing new.
    pub fn take_news(&mut self) -> String {
        self.session.take_news().unwrap_or("").to_string()
    }

    /// Endless mode's road traffic for the renderer (see [`traffic::Traffic::state`]); empty on a circuit.
    pub fn traffic_state(&self) -> Vec<f32> {
        self.session.traffic_state()
    }

    pub fn reset_to_track(&mut self) {
        self.session.reset_to_track();
    }

    /// The open world: fast travel to the road nearest `(x, y)`, m. False when there is none.
    pub fn travel(&mut self, x: f64, y: f64) -> bool {
        self.session.travel(x, y)
    }

    /// Endless mode: decide junction `id`, taking its right-hand branch if `branch`.
    pub fn choose_fork(&mut self, id: i32, branch: bool) -> bool {
        self.session.choose_fork(id as i64, branch)
    }

    pub fn set_mode(&mut self, mode: &str) {
        self.session.set_mode(parse_mode(mode));
    }

    /// Full telemetry (per-wheel loads and slip, the energy ledger) as JSON, for the telemetry screen.
    pub fn telemetry_json(&self) -> String {
        let world = self.session.world();
        let v = &world.vehicles()[0];
        let mut t = serde_json::to_value(v.telemetry()).unwrap_or_default();
        if let Some(o) = t.as_object_mut() {
            // How far the energy books are from closing, J. Should stay near zero.
            o.insert(
                "balance_error_j".into(),
                v.energy_balance_error(&world.env).into(),
            );
            o.insert(
                "engine_efficiency".into(),
                v.energy.engine_efficiency().into(),
            );
        }
        t.to_string()
    }

    /// What the engine sound needs: pulse timing, banks and exhaust character (see [`sound::SoundProfile`]).
    pub fn sound_profile_json(&self) -> String {
        sound::SoundProfile::from_spec(self.session.spec())
            .map(|p| p.to_json().to_string())
            .unwrap_or_default()
    }

    /// The track centreline as `[x0, y0, x1, y1, ...]`, about every 8 m, for the minimap.
    pub fn centreline(&self) -> Vec<f32> {
        self.session
            .centreline()
            .iter()
            .step_by(4)
            .flat_map(|p| [p.pos[0] as f32, p.pos[1] as f32])
            .collect()
    }

    /// The racing line for this car as `[x, y, speed m/s, phase, ...]`, about every 2 m. Phase is 1 accelerate,
    /// 0 hold (at the cornering limit), -1 brake. Empty if the car's limits can't be measured.
    pub fn racing_line(&self) -> Vec<f32> {
        use apex_sim::racing_line::{racing_line, CarLimits, Phase};
        if self.session.road_distance().is_some() {
            return Vec::new();
        }
        let Ok(limits) = CarLimits::from_spec(self.session.spec()) else {
            return Vec::new();
        };
        racing_line(&self.track, &limits)
            .iter()
            .flat_map(|p| {
                let phase = match p.phase {
                    Phase::Accelerate => 1.0,
                    Phase::Hold => 0.0,
                    Phase::Brake => -1.0,
                };
                [p.pos[0] as f32, p.pos[1] as f32, p.speed as f32, phase]
            })
            .collect()
    }

    /// Completed lap times in seconds; negative means the lap didn't count (left the track or reset).
    pub fn laps(&self) -> Vec<f64> {
        self.session.completed_laps().to_vec()
    }

    /// Start a race on this session's track (`config` is a [`race::RaceConfig`] as JSON). Answers what the
    /// computer drivers learned in practice ([`race::Learned`] as JSON), for the page to keep and pass back as
    /// `learned` next time on the same track and car.
    pub fn start_race(&mut self, config: &str) -> Result<String, JsError> {
        let cfg: race::RaceConfig =
            serde_json::from_str(config).map_err(|e| JsError::new(&e.to_string()))?;
        let learned = self.session.start_race(cfg).map_err(|e| JsError::new(&e))?;
        Ok(serde_json::to_string(&learned).unwrap_or_default())
    }

    /// The race's numbers for the HUD (see [`race::Race::state`]); empty without a race.
    pub fn race_state(&self) -> Vec<f32> {
        self.session.race_state()
    }

    /// The race standings as JSON (see [`race::Race::results_json`]); `null` without a race.
    pub fn race_json(&self) -> String {
        self.session.race_json()
    }

    /// Driver aids over the mode's own ([`race::Assists`] as JSON); empty restores the mode's.
    /// Water on the road, 0 dry to 1 soaked (rain). Before `start_race`, so the field plans for it.
    pub fn set_wetness(&mut self, wetness: f64) {
        self.session.set_wetness(wetness);
    }

    pub fn set_assists(&mut self, json: &str) -> Result<(), JsError> {
        let a = if json.trim().is_empty() {
            None
        } else {
            Some(serde_json::from_str(json).map_err(|e| JsError::new(&e.to_string()))?)
        };
        self.session.set_assists(a);
        Ok(())
    }
}

/// Pack driver inputs for an online tick: see [`online::pack`].
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn pack_input(
    throttle: f64,
    brake: f64,
    steer: f64,
    handbrake: f64,
    up: bool,
    down: bool,
    reset: bool,
) -> u32 {
    online::pack(throttle, brake, steer, handbrake, up, down, reset)
}

/// A track file (empty means the test loop), refused if it has problems.
pub fn load_track(text: &str) -> Result<apex_spec::Track, String> {
    let text = if text.trim().is_empty() {
        TEST_LOOP
    } else {
        text
    };
    let track = apex_spec::parse_track(text).map_err(|e| e.to_string())?;
    let problems = track.problems();
    if problems.is_empty() {
        Ok(track)
    } else {
        Err(problems.join("; "))
    }
}

/// Check a track file for the editor. Answers JSON: `ok`, `problems` (readable messages) and `length_m`.
pub fn check_track(text: &str) -> serde_json::Value {
    match apex_spec::parse_track(text) {
        Err(e) => serde_json::json!({ "ok": false, "problems": [e.to_string()], "length_m": 0.0 }),
        Ok(t) => {
            let problems = t.problems();
            let length = if problems.is_empty() { t.length() } else { 0.0 };
            serde_json::json!({ "ok": problems.is_empty(), "problems": problems, "length_m": length })
        }
    }
}

/// See [`check_track`].
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn check_track_json(text: &str) -> String {
    check_track(text).to_string()
}

/// An event's challenge: `kind` "daily" with a day number (days since 1970-01-01 UTC), or "weekly" with a week
/// number. See [`daily::event`].
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn event_json(kind: &str, id: u32) -> Result<String, JsError> {
    daily::event(kind, id)
        .map(|c| c.to_json().to_string())
        .ok_or_else(|| JsError::new("no such event"))
}

/// Time an event run from its packed inputs exactly as the server will (see [`daily::judge`]):
/// `{ok: true, time, laps}` or `{ok: false, error}`.
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn event_judge_json(kind: &str, id: u32, inputs: &[u32]) -> String {
    let r = daily::event(kind, id)
        .ok_or_else(|| "no such event".to_string())
        .and_then(|c| daily::judge(&c, inputs));
    match r {
        Ok(r) => serde_json::json!({ "ok": true, "time": r.time, "laps": r.laps }).to_string(),
        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
    }
}

/// The ghost of an event run, replayed from its packed inputs (see [`daily::run_ghost`]): flat
/// `[time, x, y, z, qx, qy, qz, qw]` samples.
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn event_ghost(kind: &str, id: u32, inputs: &[u32]) -> Result<Vec<f32>, JsError> {
    let c = daily::event(kind, id).ok_or_else(|| JsError::new("no such event"))?;
    daily::run_ghost(&c, inputs).map_err(|e| JsError::new(&e))
}

/// The built-in tracks, as a JSON array of track files.
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn stock_tracks_json() -> String {
    let mut all = vec![TEST_LOOP, HILL_LOOP, PROVING_GROUND];
    all.extend_from_slice(REAL_TRACKS);
    format!("[{}]", all.join(","))
}

/// The stock cars, as a JSON array of vehicle files.
#[wasm_bindgen]
pub fn stock_cars_json() -> String {
    format!("[{}]", STOCK_CARS.join(","))
}

/// What a part changes on a vehicle (empty means the standard car): see [`garage::part_changes`].
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn part_changes_json(vehicle: &str, part: &str) -> Result<String, JsError> {
    let base = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    garage::part_changes(base, part)
        .map(|v| v.to_string())
        .map_err(|e| JsError::new(&e))
}

/// The upgrades made for a car (by vehicle id), as a JSON array of upgrade files.
#[wasm_bindgen]
pub fn upgrades_json(car_id: &str) -> String {
    serde_json::Value::Array(garage::upgrades_for(car_id)).to_string()
}

/// Every built-in part file, as a JSON array.
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn parts_catalogue_json() -> String {
    format!("[{}]", garage::CATALOGUE.join(","))
}

/// Check an uploaded part file. Answers a report as JSON: `ok`, `errors`, `warnings`, and the part's id, name and
/// slot when it could be read.
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn check_part_json(text: &str) -> String {
    garage::check_part(text).to_string()
}

/// The upload checker's test drive: fit one part to a vehicle (empty means the standard car), drive both, and
/// check the physics still holds. See [`garage::test_drive`].
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn test_drive_json(vehicle: &str, part: &str) -> String {
    let base = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    garage::test_drive(base, part).to_string()
}

/// Fit parts (a JSON array of part files) to a vehicle (empty means the standard car) and answer the finished
/// vehicle file as JSON.
#[wasm_bindgen]
pub fn build_vehicle_json(base: &str, parts: &str) -> Result<String, JsError> {
    let base = if base.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        base
    };
    let car = garage::build_vehicle(base, parts).map_err(|e| JsError::new(&e))?;
    serde_json::to_string(&car).map_err(|e| JsError::new(&e.to_string()))
}

/// The garage's comparison figures for a vehicle file (empty means the standard car), as JSON.
#[wasm_bindgen]
pub fn performance_json(vehicle: &str) -> Result<String, JsError> {
    let text = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    let car = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
    garage::performance(&car)
        .map(|v| v.to_string())
        .map_err(|e| JsError::new(&e.to_string()))
}

/// The dawn garage's test-strip figures for a vehicle file (empty means the standard car), as JSON.
#[wasm_bindgen]
pub fn strip_performance_json(vehicle: &str) -> Result<String, JsError> {
    let text = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    let car = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
    garage::strip_performance(&car)
        .map(|v| v.to_string())
        .map_err(|e| JsError::new(&e.to_string()))
}

/// The drag strip's computer driver launching a car (empty means the standard car) in `mode` over `distance_m`:
/// `[t, d, kmh, t, d, kmh, ...]` every 50 ms from the moment it is on the throttle (see
/// [`apex_sim::validation::launch_trace`]).
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn drag_run(vehicle: &str, mode: &str, distance_m: f64) -> Result<Vec<f32>, JsError> {
    let text = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    let car = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
    let trace = apex_sim::validation::launch_trace(
        &car,
        parse_mode(mode),
        distance_m.clamp(10.0, 2000.0),
        0.05,
    )
    .map_err(|e| JsError::new(&e.to_string()))?;
    Ok(trace.iter().flatten().map(|&x| x as f32).collect())
}

/// The dyno sheet for a vehicle file (empty means the standard car): see [`garage::dyno`].
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn dyno_json(vehicle: &str) -> Result<String, JsError> {
    let text = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    let car = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
    garage::dyno(&car)
        .map(|v| v.to_string())
        .map_err(|e| JsError::new(&e.to_string()))
}

/// The NEDC drive cycle for a vehicle file (empty means the standard car): fuel per distance and where the
/// energy went. See [`apex_sim::cycle`]. Takes about a second.
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn cycle_json(vehicle: &str) -> Result<String, JsError> {
    let text = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    let car = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
    garage::efficiency(&car)
        .map(|v| v.to_string())
        .map_err(|e| JsError::new(&e))
}

/// A vehicle file's performance class (empty means the standard car): see [`garage::class_of`].
#[cfg(feature = "full-catalog")]
#[wasm_bindgen]
pub fn class_json(vehicle: &str) -> Result<String, JsError> {
    let text = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    let car = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
    let report = apex_spec::validate_vehicle(&car);
    let errors: Vec<String> = report
        .errors()
        .map(|i| format!("{}: {}", i.path, i.message))
        .collect();
    if !errors.is_empty() {
        return Err(JsError::new(&format!(
            "this car has problems: {}",
            errors.join("; ")
        )));
    }
    garage::class_of(&car)
        .map(|v| v.to_string())
        .map_err(|e| JsError::new(&e.to_string()))
}

/// Bake the engine sound for a vehicle file (empty means the standard car): see [`bake::Bank::to_flat`].
/// Empty if the car has no engine.
#[wasm_bindgen]
pub fn bake_engine_sound(vehicle: &str) -> Result<Vec<f32>, JsError> {
    let text = if vehicle.trim().is_empty() {
        DEFAULT_VEHICLE
    } else {
        vehicle
    };
    let car = apex_spec::parse_vehicle(text).map_err(|e| JsError::new(&e.to_string()))?;
    Ok(sound::SoundProfile::from_spec(&car)
        .map(|p| bake::bake(&p).to_flat())
        .unwrap_or_default())
}
