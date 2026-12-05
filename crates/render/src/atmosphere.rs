//! Time of day and weather, applied on top of a look's dials: where the sun (or moon) is, the sky and fog
//! colours, how much light there is, and the extras the renderer draws for them (stars, headlights, a wet road).
//!
//! A look's preset is its midday: with no time set, the preset is drawn exactly as authored. With a time set,
//! the sun follows the clock and the sky blends from the preset's own colours through golden hour and dusk to
//! night, so every look keeps its character at any hour.

use crate::style::{parse_hex, StyleDials, MAX_PALETTE};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    #[default]
    Clear,
    Cloudy,
    Rain,
    Fog,
}

impl Weather {
    pub fn from_name(name: &str) -> Self {
        match name {
            "cloudy" => Weather::Cloudy,
            "rain" => Weather::Rain,
            "fog" => Weather::Fog,
            _ => Weather::Clear,
        }
    }

    /// Water on the road it leaves, 0 dry to 1 soaked.
    pub fn wetness(self) -> f32 {
        if self == Weather::Rain {
            1.0
        } else {
            0.0
        }
    }
}

/// What the player picked: an hour of the day (`None`: the look as authored) and the weather.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Conditions {
    pub hour: Option<f32>,
    pub weather: Weather,
}

/// What the renderer draws beyond the dials.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    /// 0 day to 1 full night: stars, and cars running with their lights on.
    pub night: f32,
    /// Stars in the sky, 0 to 1.
    pub stars: f32,
    /// Shine on wet surfaces, 0 to 1.
    pub wet: f32,
    /// Rain falling, 0 to 1.
    pub rain: f32,
    /// How visible the sun's (or moon's) disc is, 0 to 1, and its colour.
    pub disc: f32,
    pub disc_color: [f32; 3],
    /// Cars use their headlights.
    pub headlights: bool,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self {
            night: 0.0,
            stars: 0.0,
            wet: 0.0,
            rain: 0.0,
            disc: 1.0,
            disc_color: [1.0, 0.96, 0.86],
            headlights: false,
        }
    }
}

/// The sun's height above the horizon at `hour`, degrees: rising at 6, highest (62°) at 13, setting at 20
/// (a summer's day at mid latitudes, when people race).
pub fn sun_elevation(hour: f32) -> f32 {
    let h = hour.rem_euclid(24.0);
    // Daylight from 6 to 20, peaking at 13; the same curve below the horizon overnight.
    let day = (h - 6.0) / 14.0;
    if (0.0..=1.0).contains(&day) {
        62.0 * (day * std::f32::consts::PI).sin()
    } else {
        let night = ((h - 20.0).rem_euclid(24.0)) / 10.0;
        -30.0 * (night * std::f32::consts::PI).sin()
    }
}

/// Sky top, horizon, light colour and ambient at a sun elevation (degrees), from night through dusk and golden
/// hour to the look's own day colours.
fn sky_at(e: f32, day: ([f32; 3], [f32; 3], [f32; 3], f32)) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
    let hex = |h: &str| parse_hex(h).unwrap_or([0.0; 3]);
    let night = (hex("#060914"), hex("#151d38"), hex("#6a7aa8"), 0.2);
    let dusk = (hex("#1f2550"), hex("#b8605a"), hex("#c79a8a"), 0.3);
    let golden = (hex("#45518c"), hex("#f2a65a"), hex("#ffb870"), 0.38);
    let keys = [(-10.0, night), (-3.0, dusk), (6.0, golden), (24.0, day)];
    if e <= keys[0].0 {
        return keys[0].1;
    }
    for w in keys.windows(2) {
        let ((e0, a), (e1, b)) = (w[0], w[1]);
        if e <= e1 {
            let t = (e - e0) / (e1 - e0);
            return (
                mix(a.0, b.0, t),
                mix(a.1, b.1, t),
                mix(a.2, b.2, t),
                a.3 + (b.3 - a.3) * t,
            );
        }
    }
    day
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn grey(a: [f32; 3]) -> f32 {
    0.299 * a[0] + 0.587 * a[1] + 0.114 * a[2]
}

fn to_hex(c: [f32; 3]) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Colours added to a palette for dark and grey skies, so night and rain don't snap to the day's colours.
const EXTRA_PALETTE: [&str; 12] = [
    "#05070f", "#0b1022", "#141c36", "#22305a", "#3a4a78", "#5a6a96", "#3c4048", "#5a5f69",
    "#7c828c", "#a2a8b1", "#ffe6a8", "#fff6dc",
];

/// The look's dials under these conditions, and what else to draw.
pub fn apply(base: &StyleDials, c: &Conditions) -> (StyleDials, Atmosphere) {
    let mut s = base.clone();
    let mut a = Atmosphere {
        disc_color: parse_hex(&base.sun_color).unwrap_or([1.0; 3]),
        ..Default::default()
    };
    let hex = |h: &str, f: [f32; 3]| parse_hex(h).unwrap_or(f);
    let mut top = hex(&base.sky_top, [0.23, 0.44, 0.69]);
    let mut horizon = hex(&base.sky_horizon, [0.84, 0.93, 0.99]);
    let mut light = hex(&base.sun_color, [1.0, 0.96, 0.86]);
    let mut ambient = base.ambient;

    if let Some(hour) = c.hour {
        let e = sun_elevation(hour);
        let (t, h, l, amb) = sky_at(e, (top, horizon, light, base.ambient));
        (top, horizon, ambient) = (t, h, amb);
        // The sun crosses the sky from the east (90°) at dawn, through the look's own azimuth at midday.
        let az = base.sun_azimuth_deg + (hour.rem_euclid(24.0) - 13.0) * 15.0;
        if e > 0.0 {
            // Sunlight fades as the sun sets, so swapping to the moon below the horizon doesn't pop.
            s.sun_elevation_deg = e.max(2.0);
            s.sun_azimuth_deg = az;
            light = scale(l, smoothstep(-1.0, 8.0, e).max(0.08));
            a.disc_color = mix(
                [1.0, 0.55, 0.3],
                hex(&base.sun_color, [1.0; 3]),
                smoothstep(0.0, 20.0, e),
            );
        } else {
            // Moonlight from high in the opposite sky.
            s.sun_elevation_deg = 40.0;
            s.sun_azimuth_deg = az + 180.0;
            light = scale(l, smoothstep(1.0, -8.0, e).max(0.08) * 0.55);
            a.disc_color = [0.85, 0.88, 0.95];
        }
        a.night = smoothstep(-1.0, -9.0, e);
    }

    // Weather: clouds grey the sky and soften the light, rain darkens it more and wets the road, fog closes in.
    let overcast = |c: [f32; 3], amount: f32, dim: f32| {
        let g = grey(c) * dim;
        mix(c, [g * 0.97, g, g * 1.04], amount)
    };
    match c.weather {
        Weather::Clear => {}
        Weather::Cloudy => {
            top = overcast(top, 0.7, 0.9);
            horizon = overcast(horizon, 0.6, 0.92);
            light = scale(light, 0.5);
            ambient += (1.0 - ambient) * 0.25;
            a.disc = 0.0;
            s.saturation *= 0.9;
        }
        Weather::Rain => {
            top = overcast(top, 0.85, 0.62);
            horizon = overcast(horizon, 0.8, 0.7);
            light = scale(light, 0.35);
            ambient += (1.0 - ambient) * 0.2;
            a.disc = 0.0;
            a.wet = 1.0;
            a.rain = 1.0;
            s.fog_density = s.fog_density.max(0.007);
            s.saturation *= 0.82;
        }
        Weather::Fog => {
            let g = grey(horizon).max(0.25);
            horizon = mix(horizon, [g, g * 1.01, g * 1.03], 0.85);
            top = mix(top, horizon, 0.92);
            light = scale(light, 0.55);
            ambient += (1.0 - ambient) * 0.3;
            a.disc = 0.15;
            s.fog_density = s.fog_density.max(0.016);
            s.saturation *= 0.85;
        }
    }
    a.headlights = a.night > 0.3 || matches!(c.weather, Weather::Rain | Weather::Fog);
    // Stars, only through a clear sky.
    a.stars = if c.weather == Weather::Clear {
        a.night
    } else {
        0.0
    };
    s.sky_top = to_hex(top);
    s.sky_horizon = to_hex(horizon);
    s.sun_color = to_hex(light);
    s.ambient = ambient.clamp(0.0, 1.0);
    let dark = c.hour.is_some_and(|h| sun_elevation(h) < 8.0);
    if !s.palette.is_empty() && (dark || c.weather != Weather::Clear) {
        for h in EXTRA_PALETTE {
            if s.palette.len() >= MAX_PALETTE {
                break;
            }
            if !s.palette.iter().any(|p| p.eq_ignore_ascii_case(h)) {
                s.palette.push(h.into());
            }
        }
    }
    (s, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arcade() -> StyleDials {
        StyleDials::preset("arcade").unwrap()
    }

    #[test]
    fn no_time_and_clear_skies_keep_the_look_as_authored() {
        let (s, a) = apply(&arcade(), &Conditions::default());
        assert_eq!(s.sky_top, arcade().sky_top);
        assert_eq!(s.sun_elevation_deg, arcade().sun_elevation_deg);
        assert_eq!(s.palette, arcade().palette);
        assert_eq!(a.night, 0.0);
        assert!(!a.headlights);
    }

    #[test]
    fn the_sun_rises_peaks_and_sets() {
        assert!(sun_elevation(6.0).abs() < 0.5);
        assert!((sun_elevation(13.0) - 62.0).abs() < 0.5);
        assert!(sun_elevation(20.0).abs() < 0.5);
        assert!(sun_elevation(1.0) < -20.0);
        assert!(sun_elevation(9.0) > 25.0 && sun_elevation(9.0) < 50.0);
    }

    #[test]
    fn night_is_dark_with_stars_and_headlights() {
        let base = arcade();
        let (s, a) = apply(
            &base,
            &Conditions {
                hour: Some(1.0),
                weather: Weather::Clear,
            },
        );
        let sky = parse_hex(&s.sky_top).unwrap();
        assert!(grey(sky) < 0.06, "night sky {}", s.sky_top);
        let light = parse_hex(&s.sun_color).unwrap();
        assert!(grey(light) < 0.45, "moonlight {}", s.sun_color);
        assert!(a.night > 0.95 && a.stars > 0.95 && a.headlights);
        assert!(s.palette.len() > base.palette.len(), "night colours added");
        // Midday with a time set is the look's own day.
        let (noon, a) = apply(
            &base,
            &Conditions {
                hour: Some(13.0),
                weather: Weather::Clear,
            },
        );
        assert_eq!(noon.sky_top, base.sky_top);
        assert_eq!(a.night, 0.0);
    }

    #[test]
    fn dusk_glows_warm_on_the_horizon() {
        let (s, _) = apply(
            &arcade(),
            &Conditions {
                hour: Some(19.6),
                weather: Weather::Clear,
            },
        );
        let h = parse_hex(&s.sky_horizon).unwrap();
        assert!(h[0] > h[2] + 0.2, "warm horizon {}", s.sky_horizon);
    }

    #[test]
    fn rain_wets_the_road_greys_the_sky_and_hides_the_sun() {
        let base = arcade();
        let (s, a) = apply(
            &base,
            &Conditions {
                hour: None,
                weather: Weather::Rain,
            },
        );
        assert_eq!(a.wet, 1.0);
        assert!(a.rain > 0.0 && a.headlights && a.disc == 0.0);
        let top = parse_hex(&s.sky_top).unwrap();
        assert!((top[2] - top[0]).abs() < 0.1, "grey sky {}", s.sky_top);
        assert!(s.fog_density > base.fog_density);
        assert_eq!(Weather::Rain.wetness(), 1.0);
        assert_eq!(Weather::Cloudy.wetness(), 0.0);
    }

    #[test]
    fn fog_closes_in() {
        let (s, a) = apply(
            &arcade(),
            &Conditions {
                hour: Some(10.0),
                weather: Weather::Fog,
            },
        );
        assert!(s.fog_density >= 0.016);
        assert!(a.headlights && a.wet == 0.0);
    }
}
