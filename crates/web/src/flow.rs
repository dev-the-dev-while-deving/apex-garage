//! The flow meter: driving close to the traffic at speed fills it, cruising drains it, a crash empties it. It has
//! no score screen and no fail state; the city answers it by burning brighter. Near misses (passing a vehicle with
//! a small gap, oncoming ones worth more) give a jump; slipstreaming close behind one fills it steadily.
//! Pure logic on positions, so it is tested here and the page only shows what it reports.

use glam::Vec3;

/// Slowest the player counts at, m/s (about 70 km/h).
const MIN_SPEED: f32 = 19.5;
/// Centre-to-centre side distance for a near miss, m: closer than this (but not touching) counts.
const NEAR: f32 = 3.3;
/// Closer than this to the side, and within [`TOUCH_ALONG`] along, is a crash, m.
const TOUCH_SIDE: f32 = 1.7;
const TOUCH_ALONG: f32 = 3.0;
/// How far back a slipstream reaches, m.
const DRAFT: f32 = 20.0;

/// What happened this frame, for the page to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A near miss: how close it was (0 just inside the range, 1 a whisker), and whether it was oncoming.
    NearMiss { close: f32, oncoming: bool },
    /// The car touched a vehicle: the meter empties.
    Crash,
}

#[derive(Default)]
pub struct Flow {
    /// The meter, 0 to 1.
    pub level: f32,
    /// Near misses since the meter last emptied.
    pub streak: u32,
    /// Best streak this run.
    pub best: u32,
    /// Whether the car is in a slipstream now.
    pub drafting: bool,
    /// Seconds since the last near miss or slipstream.
    quiet: f32,
    /// Seconds of grace after a crash, so one touch is counted once.
    cooldown: f32,
    /// Last frame's traffic: position and which side of the car it was (along the car, m).
    last: Vec<(Vec3, f32)>,
}

impl Flow {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Move on by `dt` s. `pos`, `fwd` (unit, flat) and `speed` (m/s) are the player's car; `cars` the traffic
    /// as `(position, heading in radians)`; `off_road` whether the car is off the tarmac.
    pub fn update(
        &mut self,
        dt: f32,
        pos: Vec3,
        fwd: Vec3,
        speed: f32,
        cars: &[(Vec3, f32)],
        off_road: bool,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        let left = Vec3::new(-fwd.y, fwd.x, 0.0);
        self.cooldown = (self.cooldown - dt).max(0.0);
        self.quiet += dt;
        self.drafting = false;
        let fast = speed >= MIN_SPEED;
        let mut now = Vec::with_capacity(cars.len());
        for &(c, heading) in cars {
            let rel = c - pos;
            let (along, side) = (rel.dot(fwd), rel.dot(left).abs());
            now.push((c, along));
            if side < TOUCH_SIDE && along.abs() < TOUCH_ALONG {
                if self.cooldown == 0.0 {
                    events.push(Event::Crash);
                    self.level = 0.0;
                    self.streak = 0;
                    self.cooldown = 2.0;
                }
                continue;
            }
            let towards = Vec3::new(heading.cos(), heading.sin(), 0.0).dot(fwd) < 0.0;
            // Slipstream: close behind a vehicle going the same way.
            if fast && !towards && side < 1.3 && along > 4.0 && along < DRAFT {
                self.drafting = true;
                let close = 1.0 - (along - 4.0) / (DRAFT - 4.0);
                self.level += (0.04 + 0.08 * close) * dt;
                self.quiet = 0.0;
            }
            // A near miss when a vehicle crosses from one side of the car's middle to the other this frame.
            let Some(&(_, was)) = self
                .last
                .iter()
                .filter(|(p, _)| p.distance(c) < 5.0)
                .min_by(|a, b| a.0.distance(c).total_cmp(&b.0.distance(c)))
            else {
                continue;
            };
            if fast && self.cooldown == 0.0 && side < NEAR && (was > 0.0) != (along > 0.0) {
                let close = ((NEAR - side) / (NEAR - TOUCH_SIDE)).clamp(0.0, 1.0);
                let gain = (0.08 + 0.14 * close) * if towards { 1.5 } else { 1.0 };
                self.level += gain;
                self.streak += 1;
                self.best = self.best.max(self.streak);
                self.quiet = 0.0;
                events.push(Event::NearMiss {
                    close,
                    oncoming: towards,
                });
            }
        }
        self.last = now;
        // Draining: slowly while it flows, faster once it has gone quiet, fast when slow or off the road.
        let drain = if off_road {
            0.35
        } else if !fast {
            0.15
        } else if self.quiet > 4.0 {
            0.07
        } else {
            0.02
        };
        self.level = (self.level - drain * dt).clamp(0.0, 1.0);
        if self.level == 0.0 && self.quiet > 4.0 {
            self.streak = 0;
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    /// Drive the car along +x at `speed` past one vehicle at `side` m to the left, `ahead` m in front at the
    /// start, going `their` m/s (negative: oncoming) for `secs`.
    fn pass(
        flow: &mut Flow,
        speed: f32,
        side: f32,
        ahead: f32,
        their: f32,
        secs: f32,
    ) -> Vec<Event> {
        let mut all = Vec::new();
        let steps = (secs / DT) as usize;
        for k in 0..steps {
            let t = k as f32 * DT;
            let me = Vec3::new(speed * t, 0.0, 0.0);
            let heading = if their < 0.0 {
                std::f32::consts::PI
            } else {
                0.0
            };
            let car = Vec3::new(ahead + their * t, side, 0.0);
            all.extend(flow.update(DT, me, Vec3::X, speed, &[(car, heading)], false));
        }
        all
    }

    #[test]
    fn a_close_pass_at_speed_fills_the_meter_and_counts_once() {
        let mut f = Flow::default();
        let ev = pass(&mut f, 40.0, 2.4, 30.0, 20.0, 3.0);
        assert_eq!(ev.len(), 1, "{ev:?}");
        assert!(matches!(
            ev[0],
            Event::NearMiss {
                oncoming: false,
                ..
            }
        ));
        assert!(f.level > 0.1 && f.streak == 1);
    }

    #[test]
    fn oncoming_is_worth_more_and_a_wide_pass_nothing() {
        let mut same = Flow::default();
        pass(&mut same, 40.0, 2.4, 30.0, 20.0, 3.0);
        let mut oncoming = Flow::default();
        pass(&mut oncoming, 40.0, 2.4, 60.0, -20.0, 3.0);
        assert!(oncoming.level > same.level);
        let mut wide = Flow::default();
        assert!(pass(&mut wide, 40.0, 6.0, 30.0, 20.0, 3.0).is_empty());
        let mut slow = Flow::default();
        assert!(pass(&mut slow, 12.0, 2.4, 10.0, 2.0, 3.0).is_empty());
    }

    #[test]
    fn a_crash_empties_it_and_cruising_drains_it() {
        let mut f = Flow {
            level: 0.8,
            streak: 5,
            ..Default::default()
        };
        let ev = pass(&mut f, 40.0, 0.5, 30.0, 20.0, 3.0);
        assert!(ev.contains(&Event::Crash));
        assert_eq!(ev.iter().filter(|e| **e == Event::Crash).count(), 1);
        assert_eq!(f.streak, 0);
        let mut g = Flow {
            level: 0.8,
            ..Default::default()
        };
        for _ in 0..(10.0 / DT) as usize {
            g.update(DT, Vec3::ZERO, Vec3::X, 40.0, &[], false);
        }
        assert!(g.level < 0.5 && g.level > 0.0, "{}", g.level);
    }

    #[test]
    fn slipstream_fills_it_steadily() {
        let mut f = Flow::default();
        // Sitting 8 m behind a car going the same speed.
        for k in 0..(4.0 / DT) as usize {
            let t = k as f32 * DT;
            let me = Vec3::new(40.0 * t, 0.0, 0.0);
            f.update(DT, me, Vec3::X, 40.0, &[(me + Vec3::X * 8.0, 0.0)], false);
        }
        assert!(f.drafting && f.level > 0.25, "{}", f.level);
    }
}
