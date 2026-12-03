//! Custom renderer (wgpu: WebGPU with WebGL2 fallback). The 3D world is rendered at low
//! resolution and upscaled with crisp pixels. See `docs/PLAN.md`, Step 1.

/// The live-tunable style dials. Presets are saved sets of these.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleDials {
    /// Size of one on-screen pixel, in device pixels.
    pub pixel_size: u32,
    /// Number of colour palette entries (0 = unlimited).
    pub palette_size: u32,
    /// Dithering strength, 0.0 to 1.0.
    pub dither: f32,
    /// Outline thickness in render pixels (0 = off).
    pub outline: u32,
    /// Number of lighting steps (0 = smooth shading).
    pub light_steps: u32,
}

impl Default for StyleDials {
    fn default() -> Self {
        Self {
            pixel_size: 4,
            palette_size: 32,
            dither: 0.5,
            outline: 1,
            light_steps: 4,
        }
    }
}
