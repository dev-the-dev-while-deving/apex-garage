//! Lap timing for one car: where it is round the lap, its laps and times, and when it passed each timing mark
//! (every [`MARK`] centreline points), from which the race works out the gaps between cars.

use apex_spec::CentrePoint;

/// Centreline points between timing marks (50 m at the 2 m spacing).
pub const MARK: usize = 25;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LapClock {
    /// Nearest centreline point.
    pub index: usize,
    /// Current lap: 0 before the first crossing of the line.
    pub lap: u32,
    pub lap_start: f64,
    pub best: Option<f64>,
    pub last: Option<f64>,
    /// Completed lap times; negative means the lap didn't count.
    pub laps: Vec<f64>,
    pub valid: bool,
    /// Time the car passed each timing mark since the first crossing, s (mark `k` is `k * MARK` points into the
    /// race distance).
    pub marks: Vec<f64>,
    /// Backed over the line (a car put back behind it, or reversing): the start of the lap that was undone, so
    /// crossing again resumes it rather than counting an extra lap.
    pub rewound: Option<f64>,
}

/// What a step of the clock saw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Crossing {
    None,
    /// Crossed the line forwards: a new lap began. Carries the lap just completed (signed as in `laps`), if any.
    Line(Option<f64>),
}

impl LapClock {
    pub fn new(index: usize) -> Self {
        Self {
            index,
            valid: true,
            ..Default::default()
        }
    }

    /// Distance into the race in centreline points: negative before the first crossing.
    pub fn progress(&self, n: usize) -> i64 {
        (self.lap as i64 - 1) * n as i64 + self.index as i64
    }

    /// Follow a car at `(x, y)` along `line` at time `now`: laps are timed at the start line, and a lap stops
    /// counting if the car goes more than 4 m past the edge (`half_width` from the centre).
    pub fn update(
        &mut self,
        x: f64,
        y: f64,
        line: &[CentrePoint],
        half_width: f64,
        now: f64,
    ) -> Crossing {
        let n = line.len();
        let dist = |i: usize| {
            let q = line[i % n].pos;
            (q[0] - x).hypot(q[1] - y)
        };
        let before = self.index;
        let mut best = before;
        for k in 1..40 {
            for i in [before + k, before + n - k] {
                if dist(i) < dist(best) {
                    best = i;
                }
            }
        }
        let best = best % n;
        self.index = best;
        if dist(best) > half_width + 4.0 {
            self.valid = false;
        }
        let mut out = Crossing::None;
        // Crossing the line forwards: the index wraps from the end of the lap to its start.
        if before > n * 3 / 4 && best < n / 4 && self.rewound.is_some() {
            // Back over the line after backing over it: the same lap as before, not a new one.
            self.lap_start = self.rewound.take().unwrap_or(now);
            self.lap += 1;
        } else if before > n * 3 / 4 && best < n / 4 {
            let mut done = None;
            if self.lap > 0 {
                let t = now - self.lap_start;
                self.last = Some(t);
                let signed = if self.valid { t } else { -t };
                self.laps.push(signed);
                done = Some(signed);
                if self.valid && self.best.is_none_or(|b| t < b) {
                    self.best = Some(t);
                }
            }
            self.lap += 1;
            self.lap_start = now;
            self.valid = true;
            out = Crossing::Line(done);
        } else if before < n / 4 && best > n * 3 / 4 && self.lap > 0 {
            // Reversed over the line: back in the lap before (which no longer counts), until it crosses again.
            self.valid = false;
            self.lap -= 1;
            self.rewound = Some(self.lap_start);
        }
        if self.lap > 0 {
            let p = self.progress(n);
            while p >= 0 && (self.marks.len() as i64) <= p / MARK as i64 {
                self.marks.push(now);
            }
        }
        out
    }

    /// Time this car is behind `ahead` at the last mark both have passed, s (`None` if they share none).
    pub fn gap_to(&self, ahead: &LapClock) -> Option<f64> {
        let k = self.marks.len().min(ahead.marks.len()).checked_sub(1)?;
        Some(self.marks[k] - ahead.marks[k])
    }
}
