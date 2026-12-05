//! The daily challenge: one stock car, one built-in track and one mode a day, the same for everyone. A run is a
//! standing start and [`LAPS`] clean laps, timed in fixed online ticks ([`crate::online::TICK`]), so the server can
//! replay the inputs a player sends through [`judge`] and time the run itself: nothing the browser says about the
//! time is trusted.

use crate::online::TICK;
use crate::{load_track, parse_mode, Session, HILL_LOOP, PROVING_GROUND, STOCK_CARS, TEST_LOOP};
use serde_json::json;

/// Laps in a daily run.
pub const LAPS: usize = 2;
/// Longest run the server replays: ten minutes of ticks.
pub const MAX_TICKS: usize = 60_000;

/// Built-in tracks the challenge picks from: (id, file).
const TRACKS: &[(&str, &str)] = &[
    ("test-loop", TEST_LOOP),
    ("hill-loop", HILL_LOOP),
    ("proving-ground", PROVING_GROUND),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Challenge {
    /// Days since 1970-01-01 (UTC).
    pub day: u32,
    pub track_id: &'static str,
    pub track: &'static str,
    pub track_name: String,
    pub car_id: String,
    pub car_name: String,
    pub vehicle: &'static str,
    pub mode: &'static str,
    pub laps: usize,
}

fn mix(mut z: u64) -> u64 {
    // splitmix64: a good spread from consecutive days.
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn field(text: &str, key: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.get(key).and_then(|s| s.as_str()).map(str::to_string))
        .unwrap_or_default()
}

/// The challenge of day `day`. Consecutive days never repeat the same track and car together.
pub fn challenge(day: u32) -> Challenge {
    let pick = |d: u32| {
        let h = mix(u64::from(d) ^ 0x00a9_e8c4);
        (
            (h % TRACKS.len() as u64) as usize,
            ((h >> 16) % STOCK_CARS.len() as u64) as usize,
            (h >> 40) & 1 == 1,
        )
    };
    let (mut t, c, realistic) = pick(day);
    if day > 0 {
        let (pt, pc, _) = pick(day - 1);
        if (pt, pc) == (t, c) {
            t = (t + 1) % TRACKS.len();
        }
    }
    let (track_id, track) = TRACKS[t];
    let vehicle = STOCK_CARS[c];
    let car_id = field(vehicle, "id");
    // The single-seater is only offered with the aids on.
    let mode = if realistic && !car_id.starts_with("f1") {
        "realistic"
    } else {
        "fun"
    };
    Challenge {
        day,
        track_id,
        track,
        track_name: field(track, "name"),
        car_name: field(vehicle, "name"),
        car_id,
        vehicle,
        mode,
        laps: LAPS,
    }
}

impl Challenge {
    /// For the browser: `{day, track_id, track_name, track, car_id, car_name, vehicle, mode, laps}`.
    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "day": self.day, "track_id": self.track_id, "track_name": self.track_name, "track": self.track,
            "car_id": self.car_id, "car_name": self.car_name, "vehicle": self.vehicle, "mode": self.mode,
            "laps": self.laps,
        })
    }

    /// A fresh session on the grid, as the browser starts one.
    pub fn session(&self) -> Result<Session, String> {
        let spec = apex_spec::parse_vehicle(self.vehicle).map_err(|e| e.to_string())?;
        let track = load_track(self.track)?;
        let mut s = Session::new(spec, &track, parse_mode(self.mode))?;
        s.grid_slot(0);
        Ok(s)
    }
}

/// A judged run.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// From the start to crossing the line after the last lap, s.
    pub time: f64,
    /// Each lap's time, s.
    pub laps: Vec<f64>,
}

/// Replay a run's packed inputs (one per tick from the start) and time it. Refused if it is too long, doesn't
/// finish, or a lap wasn't clean (off the track or put back on it). Inputs after the finish are ignored (the
/// browser may step a tick or two past the line before it notices).
pub fn judge(c: &Challenge, inputs: &[u32]) -> Result<Run, String> {
    if inputs.len() > MAX_TICKS {
        return Err("the run is longer than ten minutes".into());
    }
    let mut s = c.session()?;
    for (i, &input) in inputs.iter().enumerate() {
        s.step_packed(input);
        let done = s.completed_laps();
        if done.len() >= c.laps {
            if let Some(n) = done.iter().position(|&t| t <= 0.0) {
                return Err(format!("lap {} was not clean", n + 1));
            }
            return Ok(Run {
                time: (i + 1) as f64 * TICK,
                laps: done[..c.laps].to_vec(),
            });
        }
    }
    Err("the run did not finish".into())
}

/// Today's day number from a Unix time in milliseconds.
pub fn day_of(unix_ms: f64) -> u32 {
    (unix_ms / 86_400_000.0).floor().max(0.0) as u32
}
