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

/// What the player picked: an hour of the day (`None`: the look as authored) and the weather. While the weather
/// is changing, `fading` of the old weather `was` still shows (1 all of it, 0 none), so a new sky rolls in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Conditions {
    pub hour: Option<f32>,
    pub weather: Weather,
    pub was: Weather,
    pub fading: f32,
    /// A journey's own clock (hours, 0-24): the endless night runs from dusk to dawn, so this overrides even a
    /// look's fixed hour, which `hour` does not.
    pub clock: Option<f32>,
    /// Weather as amounts instead (clear, cloudy, rain, fog; they need not add to 1): the sky is all of them
    /// mixed, so a storm's edge or a mist over rain rolls in smoothly. Overrides `weather`, `was` and `fading`.
    pub mix: Option<[f32; 4]>,
}

impl Conditions {
    /// Settled conditions, with no weather change under way.
    pub fn new(hour: Option<f32>, weather: Weather) -> Self {
        Self {
            hour,
            weather,
            was: weather,
            fading: 0.0,
            clock: None,
            mix: None,
        }
    }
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
    /// How bright the headlights are, 0 off to 1 full: they come on through dusk rather than all at once.
    pub lamps: f32,
    /// How much of the edge between two light steps is dithered (0 crisp, 1 the whole step), so light that
    /// changes with the clock moves pixel by pixel.
    pub step_dither: f32,
    /// Procedural sky cloud density, 0 clear to 1 overcast.
    pub cloud_cover: f32,
    /// How brightly the streetlights burn, 0 off to 1: the look's streetlight dial, lit as the sky darkens.
    pub street: f32,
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
            lamps: 0.0,
            step_dither: 0.0,
            cloud_cover: 0.25,
            street: 0.0,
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

/// Per-channel quantization step (out of 255) for dynamically blended sky/night palette entries.
/// Bounded below a 32^3 LUT voxel (8.23/255) and Bayer dithering spread so slow fades stay smooth
/// without triggering per-frame LUT rebuilds on 1/255 clock or weather drift.
const DYNAMIC_PALETTE_QUANT_STEP: u8 = 4;

fn to_hex(c: [f32; 3]) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

fn to_hex_quantized(c: [f32; 3], step: u8) -> String {
    let s = step.max(1) as u16;
    let b = |v: f32| {
        let raw = (v.clamp(0.0, 1.0) * 255.0).round() as u16;
        (((raw + s / 2) / s) * s).min(255) as u8
    };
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

/// What a kind of weather does to the sky, the light and the road.
#[derive(Clone, Copy)]
struct Sky {
    top: [f32; 3],
    horizon: [f32; 3],
    light: [f32; 3],
    ambient: f32,
    saturation: f32,
    fog: f32,
    disc: f32,
    wet: f32,
    rain: f32,
    /// Cloud cover, 0 clear to 1: hides the stars and brings in the grey colours.
    cloud: f32,
    /// Visual sky cloud density, 0 clear to 1 overcast.
    cloud_cover: f32,
    /// Headlights wanted for the weather alone.
    lamps: f32,
}

/// Weather on top of the clock's sky: clouds grey the sky and soften the light, rain darkens it more and wets
/// the road, fog closes in.
fn weathered(w: Weather, day: &Sky) -> Sky {
    let overcast = |c: [f32; 3], amount: f32, dim: f32| {
        let g = grey(c) * dim;
        mix(c, [g * 0.97, g, g * 1.04], amount)
    };
    let mut s = Sky { ..*day };
    match w {
        Weather::Clear => {
            s.cloud_cover = 0.25;
        }
        Weather::Cloudy => {
            s.top = overcast(day.top, 0.7, 0.9);
            s.horizon = overcast(day.horizon, 0.6, 0.92);
            s.light = scale(day.light, 0.5);
            s.ambient += (1.0 - s.ambient) * 0.25;
            s.disc = 0.0;
            s.saturation *= 0.9;
            s.cloud = 1.0;
            s.cloud_cover = 0.75;
        }
        Weather::Rain => {
            s.top = overcast(day.top, 0.85, 0.62);
            s.horizon = overcast(day.horizon, 0.8, 0.7);
            s.light = scale(day.light, 0.35);
            s.ambient += (1.0 - s.ambient) * 0.2;
            s.disc = 0.0;
            s.wet = 1.0;
            s.rain = 1.0;
            s.fog = s.fog.max(0.007);
            s.saturation *= 0.82;
            s.cloud = 1.0;
            s.cloud_cover = 0.92;
            s.lamps = 1.0;
        }
        Weather::Fog => {
            let g = grey(day.horizon).max(0.25);
            s.horizon = mix(day.horizon, [g, g * 1.01, g * 1.03], 0.85);
            s.top = mix(day.top, s.horizon, 0.92);
            s.light = scale(day.light, 0.55);
            s.ambient += (1.0 - s.ambient) * 0.3;
            s.disc = day.disc.min(0.15);
            s.fog = s.fog.max(0.016);
            s.saturation *= 0.85;
            s.cloud = 1.0;
            s.cloud_cover = 0.55;
            s.lamps = 1.0;
        }
    }
    s
}

/// The sky under `c`'s weather over the bare sky `day`; `q` steps the blend weights (the palette quantizes them).
fn weather_sky(c: &Conditions, day: &Sky, q: impl Fn(f32) -> f32) -> Sky {
    if let Some(w) = c.mix {
        let kinds = [Weather::Clear, Weather::Cloudy, Weather::Rain, Weather::Fog];
        let total: f32 = w.iter().map(|v| v.max(0.0)).sum();
        if total <= 0.0 {
            return weathered(Weather::Clear, day);
        }
        // A weighted mean, built up one weather at a time.
        let (mut acc, mut so_far) = (weathered(Weather::Clear, day), 0.0f32);
        for (k, kind) in kinds.iter().enumerate() {
            let v = w[k].max(0.0) / total;
            if v <= 0.0 {
                continue;
            }
            so_far += v;
            acc = blend(&acc, &weathered(*kind, day), q(v / so_far));
        }
        return acc;
    }
    let now = weathered(c.weather, day);
    if c.fading > 0.0 && c.was != c.weather {
        blend(&now, &weathered(c.was, day), q(c.fading.clamp(0.0, 1.0)))
    } else {
        now
    }
}

fn blend(a: &Sky, b: &Sky, t: f32) -> Sky {
    let f = |x: f32, y: f32| x + (y - x) * t;
    Sky {
        top: mix(a.top, b.top, t),
        horizon: mix(a.horizon, b.horizon, t),
        light: mix(a.light, b.light, t),
        ambient: f(a.ambient, b.ambient),
        saturation: f(a.saturation, b.saturation),
        fog: f(a.fog, b.fog),
        disc: f(a.disc, b.disc),
        wet: f(a.wet, b.wet),
        rain: f(a.rain, b.rain),
        cloud: f(a.cloud, b.cloud),
        cloud_cover: f(a.cloud_cover, b.cloud_cover),
        lamps: f(a.lamps, b.lamps),
    }
}

/// The palette colour nearest `c`, weighted as the shader weighs them.
fn nearest(palette: &[[f32; 3]], c: [f32; 3]) -> [f32; 3] {
    let d = |p: &[f32; 3]| {
        let e = [c[0] - p[0], c[1] - p[1], c[2] - p[2]];
        0.3 * e[0] * e[0] + 0.59 * e[1] * e[1] + 0.11 * e[2] * e[2]
    };
    palette
        .iter()
        .copied()
        .min_by(|a, b| d(a).total_cmp(&d(b)))
        .unwrap_or(c)
}

/// The look's dials under these conditions, and what else to draw.
pub fn apply(base: &StyleDials, c: &Conditions) -> (StyleDials, Atmosphere) {
    let mut s = base.clone();
    let mut a = Atmosphere {
        disc_color: parse_hex(&base.sun_color).unwrap_or([1.0; 3]),
        ..Default::default()
    };
    let hex = |h: &str, f: [f32; 3]| parse_hex(h).unwrap_or(f);
    let mut day = Sky {
        top: hex(&base.sky_top, [0.23, 0.44, 0.69]),
        horizon: hex(&base.sky_horizon, [0.84, 0.93, 0.99]),
        light: hex(&base.sun_color, [1.0, 0.96, 0.86]),
        ambient: base.ambient,
        saturation: base.saturation,
        fog: base.fog_density,
        disc: 1.0,
        wet: 0.0,
        rain: 0.0,
        cloud: 0.0,
        cloud_cover: 0.25,
        lamps: 0.0,
    };
    // How far from the look's own day the clock has taken the sky (0 midday colours, 1 night), and how dark it is.
    let (mut dusk, mut dark) = (0.0, 0.0);
    let mut sun_elev: Option<f32> = None;

    // A look with its own clock (a night look) keeps it, whatever the race's time of day, unless a journey's clock
    // (the endless night, dusk to dawn) moves it.
    if let Some(hour) = c.clock.or(base.hour).or(c.hour) {
        let e = sun_elevation(hour);
        sun_elev = Some(e);
        let (t, h, l, amb) = sky_at(e, (day.top, day.horizon, day.light, base.ambient));
        (day.top, day.horizon, day.ambient) = (t, h, amb);
        // The sun crosses the sky from the east (90°) at dawn, through the look's own azimuth at midday.
        let az = base.sun_azimuth_deg + (hour.rem_euclid(24.0) - 13.0) * 15.0;
        // Sunlight fades out as the sun sets and moonlight fades in as the sky darkens; both are nothing just
        // after sunset, where the light swaps from one to the other, so nothing jumps.
        let sun = smoothstep(-2.0, 8.0, e);
        let moon = smoothstep(-2.0, -10.0, e);
        if sun >= moon {
            s.sun_elevation_deg = e.max(2.0);
            s.sun_azimuth_deg = az;
            day.light = scale(l, sun);
            day.disc = smoothstep(-2.0, 2.0, e);
            a.disc_color = mix(
                [1.0, 0.55, 0.3],
                hex(&base.sun_color, [1.0; 3]),
                smoothstep(0.0, 20.0, e),
            );
        } else {
            // Moonlight from high in the opposite sky.
            s.sun_elevation_deg = 40.0;
            s.sun_azimuth_deg = az + 180.0;
            day.light = scale(l, moon * 0.55);
            day.disc = moon;
            a.disc_color = [0.85, 0.88, 0.95];
        }
        a.night = smoothstep(-1.0, -9.0, e);
        a.step_dither = 0.6;
        // Headlights come on as the sun goes down, full by the end of dusk.
        day.lamps = smoothstep(3.0, -4.0, e);
        dusk = 1.0 - smoothstep(14.0, 24.0, e);
        dark = 1.0 - smoothstep(2.0, 14.0, e);
    }

    // The weather, rolling from the old to the new while it changes (or mixed by amounts).
    let sky = weather_sky(c, &day, |t| t);
    a.wet = sky.wet.max(base.wet.clamp(0.0, 1.0));
    a.rain = sky.rain;
    a.disc = sky.disc;
    a.cloud_cover = sky.cloud_cover;
    a.lamps = sky.lamps.max(day.lamps);
    a.headlights = a.lamps > 0.02;
    // Streetlights come on with the headlights, and a lit city hazes the horizon orange-purple.
    a.street = base.street_lamps.clamp(0.0, 1.0) * a.lamps;
    let haze = 0.55 * a.street * a.night;
    let sky = Sky {
        horizon: mix(sky.horizon, parse_hex("#3b2442").unwrap_or([0.0; 3]), haze),
        top: mix(
            sky.top,
            parse_hex("#0a0a1c").unwrap_or([0.0; 3]),
            haze * 0.6,
        ),
        ..sky
    };
    // Stars, only through a clear sky.
    a.stars = a.night * (1.0 - sky.cloud);
    s.sky_top = to_hex(sky.top);
    s.sky_horizon = to_hex(sky.horizon);
    s.sun_color = to_hex(sky.light);
    s.ambient = sky.ambient.clamp(0.0, 1.0);
    s.saturation = sky.saturation;
    s.fog_density = sky.fog;

    // A palette needs the colours of the evening, the night and grey skies. Each extra colour slides in from a
    // copy of the palette's nearest colour (which changes nothing) as the sky turns, so pixels move to it bit
    // by bit instead of the whole picture snapping when a colour appears. The sky's own colours come too, so
    // a sunset glows in its real colours rather than the nearest of the day's.
    //
    // Quantize the palette's blend inputs (sun elevation, weather fade, and mix weights) in lockstep alongside a
    // bounded per-channel step so all 15 dynamic palette entries step together instead of triggering staggered
    // LUT rebuilds on 1/255 clock or fade drift, while continuous sky_top / sky_horizon / sun_color stay smooth.
    let quant_unit = |a: f32| (a.clamp(0.0, 1.0) * 48.0).round() / 48.0;
    let grey_in = dark.max(sky.cloud);
    let sky_in = dusk.max(sky.cloud);
    if !s.palette.is_empty() && (grey_in > 0.0 || sky_in > 0.0) {
        let own = base.palette_rgb();
        let (top0, horizon0, light0) = (
            hex(&base.sky_top, [0.23, 0.44, 0.69]),
            hex(&base.sky_horizon, [0.84, 0.93, 0.99]),
            hex(&base.sun_color, [1.0, 0.96, 0.86]),
        );
        let mut p_day = Sky {
            top: top0,
            horizon: horizon0,
            light: light0,
            ambient: base.ambient,
            saturation: base.saturation,
            fog: base.fog_density,
            disc: 1.0,
            wet: 0.0,
            rain: 0.0,
            cloud: 0.0,
            cloud_cover: 0.25,
            lamps: 0.0,
        };
        let (mut p_dusk, mut p_dark, mut p_night) = (0.0f32, 0.0f32, 0.0f32);
        if let Some(e) = sun_elev {
            let ep = (e * 4.0).round() * 0.25;
            let (pt, ph, _, pamb) =
                sky_at(ep, (p_day.top, p_day.horizon, p_day.light, base.ambient));
            (p_day.top, p_day.horizon, p_day.ambient) = (pt, ph, pamb);
            p_day.lamps = smoothstep(3.0, -4.0, ep);
            p_night = smoothstep(-1.0, -9.0, ep);
            p_dusk = 1.0 - smoothstep(14.0, 24.0, ep);
            p_dark = 1.0 - smoothstep(2.0, 14.0, ep);
        }
        let p_sky = weather_sky(c, &p_day, quant_unit);
        let p_lamps = p_sky.lamps.max(p_day.lamps);
        let p_street = base.street_lamps.clamp(0.0, 1.0) * p_lamps;
        let p_haze = 0.55 * p_street * p_night;
        let pal_horizon = mix(
            p_sky.horizon,
            parse_hex("#3b2442").unwrap_or([0.0; 3]),
            p_haze,
        );
        let pal_top = mix(
            p_sky.top,
            parse_hex("#0a0a1c").unwrap_or([0.0; 3]),
            p_haze * 0.6,
        );
        let q_grey = quant_unit(p_dark.max(p_sky.cloud));
        let q_sky = quant_unit(p_dusk.max(p_sky.cloud));
        let mid = |t: [f32; 3], h: [f32; 3]| mix(t, h, 0.5);
        // Each extra colour starts on the palette colour nearest where it starts (a grey or night colour where it
        // is, a sky colour where the look's own sky is), so it stays put while the sky it follows moves.
        let extra = EXTRA_PALETTE
            .iter()
            .map(|h| {
                let c = parse_hex(h).unwrap_or([0.0; 3]);
                (c, c, grey_in > 0.0, q_grey)
            })
            .chain([
                (pal_horizon, horizon0, sky_in > 0.0, q_sky),
                (
                    mid(pal_top, pal_horizon),
                    mid(top0, horizon0),
                    sky_in > 0.0,
                    q_sky,
                ),
                (pal_top, top0, sky_in > 0.0, q_sky),
            ]);
        for (colour, from, active, amount) in extra {
            if s.palette.len() >= MAX_PALETTE {
                break;
            }
            if active {
                s.palette.push(to_hex_quantized(
                    mix(nearest(&own, from), colour, amount),
                    DYNAMIC_PALETTE_QUANT_STEP,
                ));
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
        let (s, a) = apply(&base, &Conditions::new(Some(1.0), Weather::Clear));
        let sky = parse_hex(&s.sky_top).unwrap();
        assert!(grey(sky) < 0.06, "night sky {}", s.sky_top);
        let light = parse_hex(&s.sun_color).unwrap();
        assert!(grey(light) < 0.45, "moonlight {}", s.sun_color);
        assert!(a.night > 0.95 && a.stars > 0.95 && a.headlights);
        assert!(s.palette.len() > base.palette.len(), "night colours added");
        // Midday with a time set is the look's own day.
        let (noon, a) = apply(&base, &Conditions::new(Some(13.0), Weather::Clear));
        assert_eq!(noon.sky_top, base.sky_top);
        assert_eq!(a.night, 0.0);
    }

    #[test]
    fn dusk_glows_warm_on_the_horizon() {
        let (s, _) = apply(&arcade(), &Conditions::new(Some(19.6), Weather::Clear));
        let h = parse_hex(&s.sky_horizon).unwrap();
        assert!(h[0] > h[2] + 0.2, "warm horizon {}", s.sky_horizon);
    }

    #[test]
    fn rain_wets_the_road_greys_the_sky_and_hides_the_sun() {
        let base = arcade();
        let (s, a) = apply(&base, &Conditions::new(None, Weather::Rain));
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
        let (s, a) = apply(&arcade(), &Conditions::new(Some(10.0), Weather::Fog));
        assert!(s.fog_density >= 0.016);
        assert!(a.headlights && a.wet == 0.0);
    }

    /// The biggest change of any sky, light or palette colour channel between two conditions.
    fn jump(a: &(StyleDials, Atmosphere), b: &(StyleDials, Atmosphere)) -> f32 {
        let c = |h: &str| parse_hex(h).unwrap();
        let mut d = 0.0f32;
        for (x, y) in [
            (&a.0.sky_top, &b.0.sky_top),
            (&a.0.sky_horizon, &b.0.sky_horizon),
            (&a.0.sun_color, &b.0.sun_color),
        ] {
            let (x, y) = (c(x), c(y));
            d = d.max((0..3).map(|i| (x[i] - y[i]).abs()).fold(0.0, f32::max));
        }
        // The palette is a set of colours pixels snap to: a colour appearing far from any that were there is a
        // jump, one that moves a little or appears on top of an old one is not.
        let pa: Vec<[f32; 3]> = a.0.palette.iter().map(|h| c(h)).collect();
        let pb: Vec<[f32; 3]> = b.0.palette.iter().map(|h| c(h)).collect();
        for (from, to) in [(&pa, &pb), (&pb, &pa)] {
            for &x in to.iter() {
                let y = nearest(from, x);
                d = d.max((0..3).map(|k| (x[k] - y[k]).abs()).fold(0.0, f32::max));
            }
        }
        d.max((a.0.ambient - b.0.ambient).abs())
            .max((a.1.lamps - b.1.lamps).abs())
            // The sun's disc sinks out of sight over a quarter of an hour or so: half the weight.
            .max((a.1.disc - b.1.disc).abs() * 0.5)
    }

    #[test]
    fn the_evening_and_the_morning_never_jump() {
        for look in ["arcade", "sunset", "handheld", "clean"] {
            let base = StyleDials::preset(look).unwrap();
            let mut last = apply(&base, &Conditions::new(Some(12.0), Weather::Clear));
            // A minute of the clock at a time, through the evening, the night and the next morning.
            for m in 1..=(20 * 60) {
                let hour = 12.0 + m as f32 / 60.0;
                let now = apply(&base, &Conditions::new(Some(hour), Weather::Clear));
                let d = jump(&last, &now);
                assert!(d < 0.05, "{look} jumps by {d} at {hour:.2} h");
                last = now;
            }
        }
    }

    #[test]
    fn midday_with_the_clock_running_draws_the_look_as_authored() {
        let base = arcade();
        let (s, a) = apply(&base, &Conditions::new(Some(13.0), Weather::Clear));
        let mut own = base.palette.clone();
        own.sort();
        let mut now = s.palette.clone();
        now.sort();
        now.dedup();
        own.dedup();
        assert_eq!(now, own, "no new colours at midday");
        assert_eq!(a.lamps, 0.0);
    }

    #[test]
    fn headlights_come_on_through_dusk() {
        let at = |h: f32| apply(&arcade(), &Conditions::new(Some(h), Weather::Clear)).1;
        assert!(!at(18.0).headlights);
        let dusk = at(20.0);
        assert!(
            dusk.headlights && dusk.lamps > 0.2 && dusk.lamps < 0.9,
            "lamps {}",
            dusk.lamps
        );
        assert!(at(21.0).lamps > 0.99);
    }

    #[test]
    fn weather_amounts_mix_smoothly_and_rain_with_mist_works() {
        let base = arcade();
        let at = |w: [f32; 4]| {
            apply(
                &base,
                &Conditions {
                    mix: Some(w),
                    ..Conditions::new(Some(11.0), Weather::Clear)
                },
            )
        };
        let pure = |w| apply(&base, &Conditions::new(Some(11.0), w));
        assert_eq!(
            at([1.0, 0.0, 0.0, 0.0]).0.sky_top,
            pure(Weather::Clear).0.sky_top
        );
        assert_eq!(at([0.0, 0.0, 1.0, 0.0]).1.rain, 1.0);
        // Rain and mist together: some rain, and fog thicker than rain alone.
        let both = at([0.0, 0.0, 0.5, 0.5]);
        assert!(both.1.rain > 0.3 && both.0.fog_density > pure(Weather::Rain).0.fog_density);
        // Any path through the amounts moves the sky a little at a time.
        let path = |t: f32| at([(1.0 - t) * 0.6, 0.4 * (1.0 - t), t * 0.7, t * t * 0.3]);
        let mut last = path(0.0);
        for k in 0..=200 {
            let now = path(k as f32 / 200.0);
            assert!(jump(&last, &now) < 0.04, "step {k}");
            last = now;
        }
    }

    #[test]
    fn a_change_of_weather_rolls_in() {
        let base = arcade();
        let clear = apply(&base, &Conditions::new(Some(11.0), Weather::Clear));
        let rain = apply(&base, &Conditions::new(Some(11.0), Weather::Rain));
        let mut last = clear.clone();
        for k in 0..=100 {
            let c = Conditions {
                hour: Some(11.0),
                weather: Weather::Rain,
                was: Weather::Clear,
                fading: 1.0 - k as f32 / 100.0,
                clock: None,
                mix: None,
            };
            let now = apply(&base, &c);
            assert!(jump(&last, &now) < 0.04, "step {k}");
            last = now;
        }
        assert_eq!(last.0.sky_top, rain.0.sky_top);
        assert_eq!(last.1.rain, 1.0);
        let start = apply(
            &base,
            &Conditions {
                hour: Some(11.0),
                weather: Weather::Rain,
                was: Weather::Clear,
                fading: 1.0,
                clock: None,
                mix: None,
            },
        );
        assert_eq!(start.0.sky_top, clear.0.sky_top);
    }

    #[test]
    fn the_night_look_follows_a_journey_clock_from_dusk_to_dawn() {
        let night = StyleDials::preset("nightrun").unwrap();
        let journey = |h: f32| {
            apply(
                &night,
                &Conditions {
                    clock: Some(h),
                    ..Conditions::new(None, Weather::Clear)
                },
            )
        };
        let own = apply(&night, &Conditions::new(Some(12.0), Weather::Clear));
        // Without a journey clock the look keeps its own midnight, whatever the hour asked for.
        assert_eq!(own, journey(23.5));
        let (dusk, midnight, dawn) = (journey(19.0), journey(0.5), journey(6.5));
        assert!(dusk.0.ambient > midnight.0.ambient && dawn.0.ambient > midnight.0.ambient);
        assert!(midnight.1.street > 0.99 && midnight.1.night > 0.99);
        // Golden hour before sunset and after sunrise: the streetlights are off.
        assert!(
            dusk.1.street < 0.05 && dawn.1.street < 0.05,
            "{} {}",
            dusk.1.street,
            dawn.1.street
        );
    }

    #[test]
    fn dynamic_palette_updates_are_quantized_while_sky_dials_stay_smooth() {
        let night = StyleDials::preset("nightrun").unwrap();
        let mut prev_pal: Vec<String> = Vec::new();
        let mut prev_sky = (String::new(), String::new(), String::new());
        let mut pal_changes = 0usize;
        let mut sky_changes = 0usize;

        // Sweep through dusk (19:00 to 21:00) in 1,200 fine steps.
        for k in 0..=1200 {
            let hour = 19.0 + 2.0 * (k as f32 / 1200.0);
            let (s, _) = apply(
                &night,
                &Conditions {
                    clock: Some(hour),
                    ..Conditions::new(None, Weather::Clear)
                },
            );
            if s.palette != prev_pal {
                pal_changes += 1;
                prev_pal = s.palette;
            }
            let sky = (s.sky_top, s.sky_horizon, s.sun_color);
            if sky != prev_sky {
                sky_changes += 1;
                prev_sky = sky;
            }
        }
        // Continuous sky dials update smoothly (~300+ distinct values), while palette rebuilds stay infrequent.
        assert!(
            sky_changes > 200,
            "expected smooth sky dials, got only {sky_changes} changes"
        );
        assert!(
            pal_changes < 120,
            "expected quantized dynamic palette updates, got {pal_changes} changes"
        );
        assert!(
            sky_changes > pal_changes * 2,
            "expected sky dials ({sky_changes}) to update much more finely than palette ({pal_changes})"
        );
    }
}
