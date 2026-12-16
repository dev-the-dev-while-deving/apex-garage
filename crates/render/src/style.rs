//! The style dials: every visual choice of the pixel look, tunable live. A preset is a saved set of dials.

use serde::{Deserialize, Serialize};

/// Most palette entries the renderer accepts (baked into a perceptual OKLab LUT).
pub const MAX_PALETTE: usize = 128;

/// Every dial that shapes the look. Changing any of them takes effect on the next frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleDials {
    pub name: String,
    /// Size of one game pixel, in screen pixels. The 3D world renders at screen size divided by this.
    pub pixel_size: u32,
    /// Colours every pixel snaps to, as `#rrggbb`. Empty means no palette (full colour).
    pub palette: Vec<String>,
    /// Ordered dithering strength between palette colours, 0 (hard bands) to 1.
    pub dither: f32,
    /// Dither pattern size: 4 (coarse, chunky) or 8 (finer).
    pub dither_size: u32,
    /// Outline thickness in game pixels: 0 (off), 1 or 2.
    pub outline: u32,
    /// How dark outlines are, 0 (invisible) to 1 (black).
    pub outline_strength: f32,
    /// Distinct brightness steps for lit surfaces. 0 gives smooth shading.
    pub light_steps: u32,
    /// Light reaching surfaces facing away from the sun, 0 to 1.
    pub ambient: f32,
    /// Sun height above the horizon, degrees.
    pub sun_elevation_deg: f32,
    /// Sun direction around the horizon, degrees (0 = from +x, 90 = from +y).
    pub sun_azimuth_deg: f32,
    pub sun_color: String,
    pub sky_top: String,
    pub sky_horizon: String,
    /// Distance fog: 0 is none; 0.004 hides the far end of a 500 m view.
    pub fog_density: f32,
    pub saturation: f32,
    pub contrast: f32,
    /// Vertical field of view, degrees.
    pub fov_deg: f32,
    /// A fixed clock for the look (hours, 0-24): a night look keeps its night whatever the race's time of day.
    /// None follows the race's clock.
    pub hour: Option<f32>,
    /// Least wetness of the road, 0 dry to 1 soaked: a wet sheen whatever the weather (looks only, no grip change).
    pub wet: f32,
    /// Streetlights along the road after dark, 0 off to 1 full: lamp posts and orange sodium pools of light.
    pub street_lamps: f32,
    /// Lights smeared into long streaks on wet tarmac, 0 off to 1.
    pub streaks: f32,
    /// Light trails: lights streak across the screen as the camera moves fast, 0 off to 1.
    pub trails: f32,
    /// Film grain, 0 off to 1.
    pub grain: f32,
    /// Darkened corners, 0 off to 1.
    pub vignette: f32,
    /// God rays, 0 off to 1: shafts of light from a low sun or the moon past trees, buildings and ridges, and
    /// streetlight and headlight beams hanging in wet or misty air.
    pub shafts: f32,
}

/// Plain values used for any dial a preset file leaves out: full colour, soft outlines, stepped light.
/// The game's starting look is the `arcade` preset, not this.
impl Default for StyleDials {
    fn default() -> Self {
        Self {
            name: "Custom".into(),
            pixel_size: 4,
            palette: Vec::new(),
            dither: 0.35,
            dither_size: 4,
            outline: 1,
            outline_strength: 0.75,
            light_steps: 4,
            ambient: 0.45,
            sun_elevation_deg: 40.0,
            sun_azimuth_deg: 210.0,
            sun_color: "#fff4dc".into(),
            sky_top: "#3a6fb0".into(),
            sky_horizon: "#d6eefc".into(),
            fog_density: 0.0025,
            saturation: 1.0,
            contrast: 1.0,
            fov_deg: 55.0,
            hour: None,
            wet: 0.0,
            street_lamps: 0.0,
            streaks: 0.0,
            trails: 0.0,
            grain: 0.0,
            vignette: 0.0,
            shafts: 0.0,
        }
    }
}

/// Built-in presets, as editable JSON files in `crates/render/presets/`.
pub const PRESETS: [(&str, &str); 5] = [
    ("arcade", include_str!("../presets/arcade.json")),
    ("handheld", include_str!("../presets/handheld.json")),
    ("sunset", include_str!("../presets/sunset.json")),
    ("clean", include_str!("../presets/clean.json")),
    ("nightrun", include_str!("../presets/nightrun.json")),
];

impl StyleDials {
    pub fn preset(name: &str) -> Option<Self> {
        PRESETS
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, json)| serde_json::from_str(json).ok())
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// The palette as linear 0-1 RGB triples (in the display's gamma space), at most [`MAX_PALETTE`] entries.
    /// Entries that aren't valid `#rrggbb` are skipped.
    pub fn palette_rgb(&self) -> Vec<[f32; 3]> {
        self.palette
            .iter()
            .filter_map(|h| parse_hex(h))
            .take(MAX_PALETTE)
            .collect()
    }

    /// Unit vector pointing towards the sun.
    pub fn sun_dir(&self) -> [f32; 3] {
        let (e, a) = (
            self.sun_elevation_deg.to_radians(),
            self.sun_azimuth_deg.to_radians(),
        );
        [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]
    }

    /// Clamp every dial to the range the renderer supports.
    pub fn sanitized(&self) -> Self {
        let mut s = self.clone();
        s.pixel_size = s.pixel_size.clamp(1, 16);
        s.dither = s.dither.clamp(0.0, 1.0);
        s.dither_size = if s.dither_size >= 8 { 8 } else { 4 };
        s.outline = s.outline.min(2);
        s.outline_strength = s.outline_strength.clamp(0.0, 1.0);
        s.light_steps = s.light_steps.min(16);
        s.ambient = s.ambient.clamp(0.0, 1.0);
        s.fog_density = s.fog_density.clamp(0.0, 0.05);
        s.saturation = s.saturation.clamp(0.0, 3.0);
        s.contrast = s.contrast.clamp(0.2, 3.0);
        s.fov_deg = s.fov_deg.clamp(20.0, 110.0);
        s.hour = s.hour.filter(|h| h.is_finite()).map(|h| h.rem_euclid(24.0));
        for v in [
            &mut s.wet,
            &mut s.street_lamps,
            &mut s.streaks,
            &mut s.trails,
            &mut s.grain,
            &mut s.vignette,
            &mut s.shafts,
        ] {
            *v = v.clamp(0.0, 1.0);
        }
        s
    }
}

/// `#rrggbb` (or `rrggbb`) to 0-1 RGB.
pub fn parse_hex(hex: &str) -> Option<[f32; 3]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let c = |i: usize| {
        u8::from_str_radix(&h[i..i + 2], 16)
            .ok()
            .map(|v| v as f32 / 255.0)
    };
    Some([c(0)?, c(2)?, c(4)?])
}
