//! The daily challenge: one stock car, one built-in track and one mode a day, the same for everyone; and the weekly
//! event: one stock car on one real circuit for a week (Monday to Sunday, UTC). A run is a standing start and
//! [`LAPS`] clean laps ([`WEEKLY_LAPS`] for the weekly), timed in fixed online ticks ([`crate::online::TICK`]), so the server can
//! replay the inputs a player sends through [`judge`] and time the run itself: nothing the browser says about the
//! time is trusted.

use crate::online::TICK;
use crate::{
    load_track, parse_mode, Session, HILL_LOOP, PROVING_GROUND, REAL_TRACKS, STOCK_CARS, TEST_LOOP,
};
use serde_json::json;

/// Laps in a daily run.
pub const LAPS: usize = 2;
/// Laps in a weekly run: one standing-start lap of a real circuit.
pub const WEEKLY_LAPS: usize = 1;
/// Pose samples for a run's ghost, every this many ticks (20 a second).
pub const GHOST_EVERY: usize = 5;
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
    /// "daily" or "weekly".
    pub kind: &'static str,
    /// Days since 1970-01-01 (UTC); for a weekly event, the Monday it starts.
    pub day: u32,
    /// Weeks since the Monday before 1970-01-01 (see [`week_of_day`]); 0 for a daily challenge.
    pub week: u32,
    pub track_id: String,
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
        kind: "daily",
        day,
        week: 0,
        track_id: track_id.to_string(),
        track,
        track_name: field(track, "name"),
        car_name: field(vehicle, "name"),
        car_id,
        vehicle,
        mode,
        laps: LAPS,
    }
}

/// The week a day falls in: weeks run Monday to Sunday (1970-01-01 was a Thursday, so it is in week 0).
pub fn week_of_day(day: u32) -> u32 {
    (day + 3) / 7
}

/// The weekly event of week `week`: a stock car on a real circuit, one standing-start lap. Consecutive weeks never
/// use the same circuit.
pub fn weekly(week: u32) -> Challenge {
    let h = mix(u64::from(week) ^ 0x0057_ee4c);
    // Step through the circuits three at a time: every circuit comes round once in each run of eight weeks, and
    // never two weeks running.
    let t = (week as usize * 3) % REAL_TRACKS.len();
    let c = ((h >> 16) % STOCK_CARS.len() as u64) as usize;
    let realistic = (h >> 40) & 3 != 0;
    let track = REAL_TRACKS[t];
    let vehicle = STOCK_CARS[c];
    let car_id = field(vehicle, "id");
    let mode = if realistic && !car_id.starts_with("f1") {
        "realistic"
    } else {
        "fun"
    };
    Challenge {
        kind: "weekly",
        day: (week * 7).saturating_sub(3),
        week,
        track_id: field(track, "id"),
        track_name: field(track, "name"),
        track,
        car_name: field(vehicle, "name"),
        car_id,
        vehicle,
        mode,
        laps: WEEKLY_LAPS,
    }
}

/// The challenge of an event: `kind` "daily" with a day number, or "weekly" with a week number.
pub fn event(kind: &str, id: u32) -> Option<Challenge> {
    match kind {
        "daily" => Some(challenge(id)),
        "weekly" => Some(weekly(id)),
        _ => None,
    }
}

impl Challenge {
    /// For the browser: `{kind, day, week, track_id, track_name, track, car_id, car_name, vehicle, mode, laps}`.
    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "kind": self.kind, "week": self.week,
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
    let mut j = Judging::new(c, inputs.to_vec())?;
    loop {
        if let Some(r) = j.step(usize::MAX) {
            return r;
        }
    }
}

/// A run being judged a slice at a time, so a server with a small CPU allowance per request can replay it over
/// many requests (see `server/src/objects.ts`).
pub struct Judging {
    session: Session,
    inputs: Vec<u32>,
    laps: usize,
    next: usize,
    /// Set once the replay has a result (then `step` keeps answering it).
    done: Option<Result<Run, String>>,
}

impl Judging {
    pub fn new(c: &Challenge, inputs: Vec<u32>) -> Result<Judging, String> {
        if inputs.len() > MAX_TICKS {
            return Err("the run is longer than ten minutes".into());
        }
        Ok(Judging {
            session: c.session()?,
            inputs,
            laps: c.laps,
            next: 0,
            done: None,
        })
    }

    /// Ticks replayed so far, and in all.
    pub fn progress(&self) -> (usize, usize) {
        (self.next, self.inputs.len())
    }

    /// Replay up to `ticks` more ticks. Answers the result once there is one.
    pub fn step(&mut self, ticks: usize) -> Option<Result<Run, String>> {
        if self.done.is_none() {
            self.done = self.advance(ticks);
        }
        self.done.clone()
    }

    fn advance(&mut self, ticks: usize) -> Option<Result<Run, String>> {
        let end = self.inputs.len().min(self.next.saturating_add(ticks));
        while self.next < end {
            let i = self.next;
            self.session.step_packed(self.inputs[i]);
            self.next += 1;
            let done = self.session.completed_laps();
            if done.len() >= self.laps {
                if let Some(n) = done.iter().position(|&t| t <= 0.0) {
                    return Some(Err(format!("lap {} was not clean", n + 1)));
                }
                return Some(Ok(Run {
                    time: (i + 1) as f64 * TICK,
                    laps: done[..self.laps].to_vec(),
                }));
            }
        }
        (self.next >= self.inputs.len()).then(|| Err("the run did not finish".into()))
    }
}

/// A run's ghost: the car's pose every [`GHOST_EVERY`] ticks from the start until it finishes, as
/// `[time, x, y, z, qx, qy, qz, qw]` (the browser's ghost samples, `web/src/ghost.ts`), flattened.
pub fn run_ghost(c: &Challenge, inputs: &[u32]) -> Result<Vec<f32>, String> {
    let mut s = c.session()?;
    let mut out = Vec::with_capacity(inputs.len() / GHOST_EVERY * 8 + 8);
    let mut push = |s: &Session, t: f64| {
        let p = s.state();
        out.push(t as f32);
        out.extend_from_slice(&p[..7]);
    };
    push(&s, 0.0);
    for (i, &input) in inputs.iter().take(MAX_TICKS).enumerate() {
        s.step_packed(input);
        let t = (i + 1) as f64 * TICK;
        if (i + 1) % GHOST_EVERY == 0 {
            push(&s, t);
        }
        if s.completed_laps().len() >= c.laps {
            if (i + 1) % GHOST_EVERY != 0 {
                push(&s, t);
            }
            break;
        }
    }
    Ok(out)
}

/// Today's day number from a Unix time in milliseconds.
pub fn day_of(unix_ms: f64) -> u32 {
    (unix_ms / 86_400_000.0).floor().max(0.0) as u32
}
