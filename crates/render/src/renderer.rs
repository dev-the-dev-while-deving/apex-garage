//! The GPU renderer: multi-pass WebGL2 + WebGPU compatible pixel-art pipeline.
//!
//! 0. Shadow map: 1024x1024 directional depth pass with texel-snapped frustum (skipped in showroom or when disabled).
//! 1. Scene: the 3D world at screen size divided by the pixel size, into colour plus a small G-buffer.
//! 2. Bloom: half low-res emissive & sun-glint extract + two rounds of separable Gaussian blur (a tight core and
//!    a wide halo).
//! 3. Exposure: one 1x1 pass that meters the scene and eases the eye's adaptation towards it.
//! 4. Pixel pass: screen-space traced reflections, ambient occlusion and bounce light, sky dome with drifting
//!    clouds, dark-indigo ink outlines, bloom composite, exposure and HDR tone mapping, colour grade, and 32^3
//!    perceptual OKLab palette LUT with ordered dithering.
//! 5. Upscale: the low-resolution image blown up to the screen with crisp square pixels (and, on an HDR display,
//!    lights pushed past paper white).
//!
//! HDR: the scene, G-buffer and bloom are half-float (`Rgba16Float`) where the device can draw into it, so lights
//! keep their real brightness (several times white) until the tone map rolls them off. Where it can't (some WebGL2
//! devices) they stay 8-bit and everything still works, clipped at white as before.
//!
//! Only features that also work on WebGL2 are used (no compute, no storage buffers), so the same renderer runs on
//! WebGPU and the WebGL2 fallback.

use std::sync::OnceLock;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::mesh::{MeshData, Vertex};
use crate::scene::{Camera, MeshId, Scene};
use crate::style::{parse_hex, StyleDials, MAX_PALETTE};

const LOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The scene, G-buffer and bloom targets when the device can draw into half floats.
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// How much brighter than white an unlit emissive (neon, lamps, brake lights) is drawn in HDR.
const EMISSIVE_GAIN: f32 = 2.6;
/// The scene brightness (geometric mean luminance of what is drawn, sky left out) the Night Run look was made at:
/// the auto exposure leaves a scene this bright as it is and only adapts away from it.
const EXPOSURE_KEY: f32 = 0.065;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SHADOW_SIZE: u32 = 1024;
const SHADOW_RADIUS: f32 = 58.0;
const LUT_DIM: u32 = 32;
const LUT_WIDTH: u32 = LUT_DIM * LUT_DIM;
const LUT_HEIGHT: u32 = LUT_DIM;
const LUT_VOXELS: usize = (LUT_DIM * LUT_DIM * LUT_DIM) as usize;
/// Maximum dynamic palette entries appended after the static base palette (12 `EXTRA_PALETTE` + 3 sky colours).
const MAX_DYNAMIC_SUFFIX: usize = 15;

/// Maximum headlights (player + extra_lamps) and brake bounce glows supported per frame.
const MAX_LAMPS: usize = 6;
const MAX_BRAKE_GLOWS: usize = 4;
use crate::street::MAX_STREET_LIGHTS;

/// Headlight brightness on a surface they face, at the lamp (fading to nothing at [`LAMP_RANGE`] m).
const LAMP_STRENGTH: f32 = 1.4;
const LAMP_RANGE: f32 = 70.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadowUniform {
    light_vp: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    light_vp: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_top: [f32; 4],
    fog: [f32; 4],
    extra: [f32; 4],
    lamp_pos: [[f32; 4]; MAX_LAMPS],
    lamp_dir: [[f32; 4]; MAX_LAMPS],
    brake_glow: [[f32; 4]; MAX_BRAKE_GLOWS],
    street_pos: [[f32; 4]; MAX_STREET_LIGHTS],
    street_col: [[f32; 4]; MAX_STREET_LIGHTS],
    liveries: [crate::livery::LiveryGpu; crate::livery::MAX_LIVERIES],
    /// HDR: x = emissive gain (1 without HDR), y = clock, z = rain, w unused.
    hdr: [f32; 4],
    /// The wave square round the car (see [`crate::waves::Waves::window`]).
    wave: [f32; 4],
    /// Valley mist (see [`crate::scene::Scene::mist`]).
    mist: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ExtractUniform {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    info: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurUniform {
    dir: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sky_top: [f32; 4],
    sky_horizon: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    outline: [f32; 4],
    grade: [f32; 4],
    info: [f32; 4],
    bloom_info: [f32; 4],
    /// The film look (see `Film`): last frame's view-projection for motion blur, then x = flare, y = focus m,
    /// z = depth of field, w = motion blur; the lift (w: sun on screen, 0 or 1) and gain (w unused); and the
    /// sun's place on screen in low-res pixels.
    prev_view_proj: [[f32; 4]; 4],
    film: [f32; 4],
    lift: [f32; 4],
    gain: [f32; 4],
    sun_px: [f32; 4],
    /// Night look: wet streaks, light trails, film grain, vignette.
    night: [f32; 4],
    /// Far mountain ranges on the horizon (see [`crate::scene::Scene::range`]).
    range: [f32; 4],
    /// This frame's view-projection (for tracing rays across the screen).
    view_proj: [[f32; 4]; 4],
    /// Screen-space tracing: x = reflection steps (0 = off), y = occlusion taps (0 = off), z = bounce light (0 = off),
    /// w = reflections on dry ground (0 to 1).
    trace: [f32; 4],
    /// HDR: x = metering key (scene brightness the look was made for), y = how far the eye adapts (0 = fixed,
    /// 1 = fully), z = lowest exposure, w = highest exposure.
    exposure: [f32; 4],
    /// HDR: x = 1 with an HDR scene, y = tone-map knee (below it colours pass unchanged), z = raindrops on the lens
    /// (0 = none), w = speed blur at the edges of the view (0 = off).
    hdr: [f32; 4],
    /// God rays: x = sun/moon shaft strength (0 = off), y = taps towards the sun, z = air thickness for lamp light
    /// (0 = off), w = how many streetlights scatter.
    shafts: [f32; 4],
    /// The streetlights nearest the camera, and the headlights, for light scattered in the air.
    haze_pos: [[f32; 4]; HAZE_LIGHTS],
    haze_col: [[f32; 4]; HAZE_LIGHTS],
    beam_pos: [[f32; 4]; MAX_LAMPS],
    beam_dir: [[f32; 4]; MAX_LAMPS],
}

/// Streetlights whose light scatters in the air (the nearest to the camera); the rest only light the ground.
const HAZE_LIGHTS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UpUniform {
    info: [f32; 4],
    /// x = how far past white the brightest lights go on an HDR display (0 = SDR), yzw unused.
    hdr: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    color: [f32; 4],
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    /// A sphere around every vertex (centre, radius), in the mesh's own space: for skipping what is off screen.
    bounds: (Vec3, f32),
}

/// A sphere holding every vertex: the middle of the box around them, out to the farthest one.
fn bounding_sphere(vertices: &[Vertex]) -> (Vec3, f32) {
    if vertices.is_empty() {
        return (Vec3::ZERO, 0.0);
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for v in vertices {
        let p = Vec3::from(v.pos);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let c = (lo + hi) * 0.5;
    let r = vertices
        .iter()
        .map(|v| Vec3::from(v.pos).distance_squared(c))
        .fold(0.0f32, f32::max)
        .sqrt();
    (c, r)
}

/// Extract normalized view-frustum planes (left, right, bottom, top, reversed-depth far) once per frame.
fn extract_frustum(view_proj: &Mat4) -> [Vec4; 5] {
    let r = view_proj.row(3);
    let raw = [
        r + view_proj.row(0),
        r - view_proj.row(0),
        r + view_proj.row(1),
        r - view_proj.row(1),
        // Reversed depth: the far plane is where clip z reaches 0.
        view_proj.row(2),
    ];
    raw.map(|pl| {
        let len = pl.truncate().length();
        if len > 0.0 {
            pl / len
        } else {
            Vec4::ZERO
        }
    })
}

/// Extract 6 normalized orthographic frustum planes for shadow caster culling.
fn extract_ortho_frustum(vp: &Mat4) -> [Vec4; 6] {
    let r = vp.row(3);
    let raw = [
        r + vp.row(0),
        r - vp.row(0),
        r + vp.row(1),
        r - vp.row(1),
        vp.row(2),
        r - vp.row(2),
    ];
    raw.map(|pl| {
        let len = pl.truncate().length();
        if len > 0.0 {
            pl / len
        } else {
            Vec4::ZERO
        }
    })
}

fn sphere_in_planes(planes: &[Vec4], centre: Vec3, radius: f32) -> bool {
    let p = centre.extend(1.0);
    planes.iter().all(|pl| pl.dot(p) >= -radius)
}

/// Whether a sphere (world space) is at least partly inside the view: tested against the four side planes and
/// the far plane of `view_proj` (the near plane is left out: a car right at the lens still has to draw).
pub fn sphere_in_view(view_proj: &Mat4, centre: Vec3, radius: f32) -> bool {
    let planes = extract_frustum(view_proj);
    sphere_in_planes(&planes, centre, radius)
}

/// Low-resolution pixels drawn beyond each edge of the screen, so the upscale can slide the image by a
/// fraction of a pixel without showing a gap.
fn pixel_border(pixel_size: u32) -> u32 {
    u32::from(pixel_size > 1)
}

/// Stable pixels: the camera's aim is snapped to whole low-resolution pixels (one pixel is an angle of
/// 1/focal radians at the centre of the view), so turning never makes the image crawl and shimmer. The
/// remainder comes back as a shift, in low-resolution pixels, that the upscale slides the finished image
/// by, so motion stays smooth at full resolution. The projection covers the border pixels too.
fn stable_view_proj(
    cam: &Camera,
    fov_deg: f32,
    width: u32,
    height: u32,
    pixel_size: u32,
    tex: (u32, u32),
) -> (Mat4, [f32; 2]) {
    let ps = pixel_size as f32;
    let (w, h) = (width as f32 / ps, height as f32 / ps);
    let half = ((fov_deg * cam.fov_scale).clamp(10.0, 130.0).to_radians() * 0.5).tan();
    let focal = h * 0.5 / half;
    let to = cam.target - cam.eye;
    let dist = to.length().max(1e-4);
    let dir = to / dist;
    let yaw = dir.y.atan2(dir.x);
    let pitch = dir.z.clamp(-0.999, 0.999).asin();
    let snap = |a: f32| (a * focal).round() / focal;
    let (yaw_q, pitch_q) = (snap(yaw), snap(pitch));
    let shift = [(yaw - yaw_q) * focal, (pitch - pitch_q) * focal];
    let dir_q = Vec3::new(
        yaw_q.cos() * pitch_q.cos(),
        yaw_q.sin() * pitch_q.cos(),
        pitch_q.sin(),
    );
    let snapped = Camera {
        target: cam.eye + dir_q * dist,
        ..*cam
    };
    // Off-centre projection in texel units: the view centre lands on the screen centre plus the border.
    let b = pixel_border(pixel_size) as f32;
    let (tw, th) = (tex.0 as f32, tex.1 as f32);
    let (cx, cy) = (w * 0.5 + b, h * 0.5 + b);
    let mut proj = Mat4::perspective_rh(2.0 * half.atan(), 1.0, cam.far, cam.near);
    proj.x_axis.x = 2.0 * focal / tw;
    proj.y_axis.y = 2.0 * focal / th;
    proj.z_axis.x = -(2.0 * cx / tw - 1.0);
    proj.z_axis.y = -(1.0 - 2.0 * cy / th);
    (proj * snapped.view(), shift)
}

/// Texel-snapped directional shadow map matrix centered ahead of the camera target.
fn shadow_view_proj(cam: &Camera, sun: Vec3, radius: f32) -> Mat4 {
    let light_dir = if sun.z < 0.22 {
        Vec3::new(sun.x, sun.y, 0.22).normalize_or(Vec3::Z)
    } else {
        sun.normalize_or(Vec3::Z)
    };
    let fwd_xy =
        Vec3::new(cam.target.x - cam.eye.x, cam.target.y - cam.eye.y, 0.0).normalize_or(Vec3::X);
    let anchor = cam.target + fwd_xy * 14.0;
    let world_up = if light_dir.z.abs() > 0.99 {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let view = Mat4::look_at_rh(Vec3::ZERO, -light_dir, world_up);
    let p_ls = view.transform_point3(anchor);
    let texel = (2.0 * radius) / SHADOW_SIZE as f32;
    let sx = (p_ls.x / texel).floor() * texel;
    let sy = (p_ls.y / texel).floor() * texel;
    let near = -p_ls.z - 140.0;
    let far = -p_ls.z + 140.0;
    Mat4::orthographic_rh(
        sx - radius,
        sx + radius,
        sy - radius,
        sy + radius,
        near,
        far,
    ) * view
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_rgb_to_oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Precomputed OKLab coordinates for all 32^3 LUT lattice points in `g * LUT_WIDTH + b * LUT_DIM + r` order.
fn voxel_oklab_table() -> &'static [[f32; 3]] {
    static TABLE: OnceLock<Vec<[f32; 3]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut lin = [0.0f32; LUT_DIM as usize];
        for (i, slot) in lin.iter_mut().enumerate() {
            *slot = srgb_to_linear(i as f32 / (LUT_DIM - 1) as f32);
        }
        let mut voxels = Vec::with_capacity(LUT_VOXELS);
        for &gl in &lin {
            for &bl in &lin {
                for &rl in &lin {
                    voxels.push(linear_rgb_to_oklab(rl, gl, bl));
                }
            }
        }
        voxels
    })
}

fn palette_to_oklab(palette: &[[f32; 3]]) -> Vec<([f32; 3], [u8; 4])> {
    palette
        .iter()
        .map(|&c| {
            let lab = linear_rgb_to_oklab(
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
            );
            let rgba = [
                (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                255,
            ];
            (lab, rgba)
        })
        .collect()
}

fn build_base_lut(
    pal: &[([f32; 3], [u8; 4])],
    best_d: &mut Vec<f32>,
    best_rgba: &mut Vec<[u8; 4]>,
) {
    if pal.is_empty() {
        return;
    }
    let voxels = voxel_oklab_table();
    best_d.resize(LUT_VOXELS, f32::MAX);
    best_rgba.resize(LUT_VOXELS, pal[0].1);
    for (i, &lab) in voxels.iter().enumerate() {
        let mut d_min = f32::MAX;
        let mut rgba_min = pal[0].1;
        for &(plab, rgba) in pal {
            let dl = lab[0] - plab[0];
            let da = lab[1] - plab[1];
            let db = lab[2] - plab[2];
            let d = dl * dl + da * da + db * db;
            if d < d_min {
                d_min = d;
                rgba_min = rgba;
            }
        }
        best_d[i] = d_min;
        best_rgba[i] = rgba_min;
    }
}

fn apply_suffix_lut(
    suffix: &[([f32; 3], [u8; 4])],
    base_d: &[f32],
    base_rgba: &[[u8; 4]],
    out: &mut Vec<u8>,
) {
    out.resize(LUT_VOXELS * 4, 255);
    if suffix.is_empty() {
        out.copy_from_slice(bytemuck::cast_slice(base_rgba));
        return;
    }
    let voxels = voxel_oklab_table();
    for (i, &lab) in voxels.iter().enumerate() {
        let mut d_min = base_d[i];
        let mut rgba_min = base_rgba[i];
        for &(plab, rgba) in suffix {
            let dl = lab[0] - plab[0];
            let da = lab[1] - plab[1];
            let db = lab[2] - plab[2];
            let d = dl * dl + da * da + db * db;
            if d < d_min {
                d_min = d;
                rgba_min = rgba;
            }
        }
        let idx = i * 4;
        out[idx..idx + 4].copy_from_slice(&rgba_min);
    }
}

#[derive(Default)]
struct PaletteLutCache {
    cached_palette: Vec<String>,
    cached_palette_count: usize,
    base_palette: Vec<[f32; 3]>,
    base_best_d: Vec<f32>,
    base_best_rgba: Vec<[u8; 4]>,
    lut_buf: Vec<u8>,
}

impl PaletteLutCache {
    fn update_rgb(&mut self, rgb: &[[f32; 3]]) -> bool {
        if rgb.is_empty() {
            return false;
        }
        let base_len = self.base_palette.len();
        let suffix_matches = base_len > 0
            && rgb.len() >= base_len
            && rgb.len() - base_len <= MAX_DYNAMIC_SUFFIX
            && rgb[..base_len] == self.base_palette[..];
        if suffix_matches {
            let suffix = palette_to_oklab(&rgb[base_len..]);
            apply_suffix_lut(
                &suffix,
                &self.base_best_d,
                &self.base_best_rgba,
                &mut self.lut_buf,
            );
            return true;
        }

        let common = self
            .base_palette
            .iter()
            .zip(rgb.iter())
            .take_while(|(a, b)| a == b)
            .count();
        if common > 0 && rgb.len() - common <= MAX_DYNAMIC_SUFFIX {
            self.base_palette.clear();
            self.base_palette.extend_from_slice(&rgb[..common]);
            let base_pal = palette_to_oklab(&self.base_palette);
            build_base_lut(&base_pal, &mut self.base_best_d, &mut self.base_best_rgba);
            let suffix = palette_to_oklab(&rgb[common..]);
            apply_suffix_lut(
                &suffix,
                &self.base_best_d,
                &self.base_best_rgba,
                &mut self.lut_buf,
            );
        } else {
            self.base_palette.clear();
            self.base_palette.extend_from_slice(rgb);
            let base_pal = palette_to_oklab(&self.base_palette);
            build_base_lut(&base_pal, &mut self.base_best_d, &mut self.base_best_rgba);
            apply_suffix_lut(
                &[],
                &self.base_best_d,
                &self.base_best_rgba,
                &mut self.lut_buf,
            );
        }
        true
    }

    fn ensure(&mut self, palette: &[String]) -> (usize, bool) {
        if palette.is_empty() {
            return (0, false);
        }
        if self.cached_palette.as_slice() == palette {
            return (self.cached_palette_count, false);
        }
        let rgb: Vec<[f32; 3]> = palette
            .iter()
            .filter_map(|h| parse_hex(h))
            .take(MAX_PALETTE)
            .collect();
        self.cached_palette.clear();
        self.cached_palette.extend_from_slice(palette);
        self.cached_palette_count = rgb.len();
        let updated = self.update_rgb(&rgb);
        (self.cached_palette_count, updated)
    }
}

#[cfg(test)]
fn build_oklab_lut(palette: &[[f32; 3]], out: &mut Vec<u8>) {
    let pal = palette_to_oklab(palette);
    if pal.is_empty() {
        return;
    }
    let voxels = voxel_oklab_table();
    out.resize(LUT_VOXELS * 4, 255);
    for (i, &lab) in voxels.iter().enumerate() {
        let mut best_d = f32::MAX;
        let mut best_rgba = pal[0].1;
        for &(plab, rgba) in &pal {
            let dl = lab[0] - plab[0];
            let da = lab[1] - plab[1];
            let db = lab[2] - plab[2];
            let d = dl * dl + da * da + db * db;
            if d < best_d {
                best_d = d;
                best_rgba = rgba;
            }
        }
        let idx = i * 4;
        out[idx..idx + 4].copy_from_slice(&best_rgba);
    }
}

struct Targets {
    width: u32,
    height: u32,
    pixel_size: u32,
    low: (u32, u32),
    bloom_size: (u32, u32),
    color: wgpu::TextureView,
    gbuf: wgpu::TextureView,
    depth: wgpu::TextureView,
    bloom_a: wgpu::TextureView,
    bloom_b: wgpu::TextureView,
    finished: wgpu::TextureView,
    bloom_extract_bind: wgpu::BindGroup,
    bloom_h_bind: wgpu::BindGroup,
    bloom_v_bind: wgpu::BindGroup,
    bloom_h2_bind: wgpu::BindGroup,
    bloom_v2_bind: wgpu::BindGroup,
    /// The eye's adaptation, ping-ponged between two 1x1 targets: frame n reads one and writes the other.
    exposure: [wgpu::TextureView; 2],
    exposure_bind: [wgpu::BindGroup; 2],
    /// Pixel pass bind groups, one per exposure target it reads.
    post_bind: [wgpu::BindGroup; 2],
    up_bind: wgpu::BindGroup,
}

/// Frame statistics, for tests and the debug overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameInfo {
    /// Resolution the 3D world was drawn at.
    pub low_res: (u32, u32),
    /// Stable-pixel slide of the low-resolution image, in its pixels (see `stable_view_proj`).
    pub pixel_shift: [f32; 2],
    pub draw_calls: u32,
    pub instances: u32,
}

pub struct Renderer {
    output_format: wgpu::TextureFormat,
    /// The scene, G-buffer and bloom targets' format: [`HDR_FORMAT`], or 8-bit where the device can't draw floats.
    scene_format: wgpu::TextureFormat,
    exposure_pipeline: wgpu::RenderPipeline,
    exposure_layout: wgpu::BindGroupLayout,
    bloom_h2_uniform: wgpu::Buffer,
    bloom_v2_uniform: wgpu::Buffer,
    /// Which exposure target this frame writes (the other one holds last frame's).
    exposure_flip: usize,
    /// Seconds since the last frame, for the eye's adaptation (0 = snap straight to the scene, as for stills).
    frame_dt: f32,
    /// Waves round the car on open water.
    waves: crate::waves::Waves,
    /// Screen-space tracing quality: 0 off, 1 light, 2 full.
    trace_level: u32,
    /// How far past white lights go on the display (0 = an SDR display).
    hdr_display: f32,
    shadow_pipeline: wgpu::RenderPipeline,
    scene_pipeline: wgpu::RenderPipeline,
    bloom_extract_pipeline: wgpu::RenderPipeline,
    bloom_blur_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    up_pipeline: wgpu::RenderPipeline,
    bloom_extract_layout: wgpu::BindGroupLayout,
    bloom_blur_layout: wgpu::BindGroupLayout,
    post_layout: wgpu::BindGroupLayout,
    up_layout: wgpu::BindGroupLayout,
    shadow_view: wgpu::TextureView,
    shadow_uniform: wgpu::Buffer,
    shadow_bind: wgpu::BindGroup,
    globals: wgpu::Buffer,
    globals_bind: wgpu::BindGroup,
    extract_uniform: wgpu::Buffer,
    bloom_h_uniform: wgpu::Buffer,
    bloom_v_uniform: wgpu::Buffer,
    bloom_sampler: wgpu::Sampler,
    post_uniform: wgpu::Buffer,
    up_uniform: wgpu::Buffer,
    lut_texture: wgpu::Texture,
    lut_view: wgpu::TextureView,
    lut_cache: PaletteLutCache,
    meshes: Vec<Option<GpuMesh>>,
    free_meshes: Vec<u32>,
    instances: wgpu::Buffer,
    instance_capacity: u64,
    shadow_instances: wgpu::Buffer,
    shadow_instance_capacity: u64,
    order_scratch: Vec<usize>,
    data_scratch: Vec<Instance>,
    ranges_scratch: Vec<(MeshId, u32, u32)>,
    shadow_order_scratch: Vec<usize>,
    shadow_data_scratch: Vec<Instance>,
    shadow_ranges_scratch: Vec<(MeshId, u32, u32)>,
    targets: Option<Targets>,
    film: crate::film::Film,
    /// Speed blur at the edges of the view (0 = off, 1 = full; see [`Renderer::set_speed_blur`]).
    speed_blur: f32,
    prev_view_proj: Option<Mat4>,
    box_mesh: MeshId,
    wheel_mesh: MeshId,
    cone_mesh: MeshId,
}

fn uniform_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn depth_texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn comparison_sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
        count: None,
    }
}

fn upload_mesh(device: &wgpu::Device, data: &MeshData) -> GpuMesh {
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh vertices"),
        contents: bytemuck::cast_slice(&data.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh indices"),
        contents: bytemuck::cast_slice(&data.indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    GpuMesh {
        vertices,
        indices,
        count: data.indices.len() as u32,
        bounds: bounding_sphere(&data.vertices),
    }
}

impl Renderer {
    /// Create a renderer that draws into textures of `output_format` (the surface format in the browser).
    pub fn new(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        Self::with_scene_format(device, output_format, HDR_FORMAT)
    }

    /// Whether `adapter` can draw the HDR scene (half-float targets it can render into, blend-free, and filter).
    pub fn hdr_supported(adapter: &wgpu::Adapter) -> bool {
        let f = adapter.get_texture_format_features(HDR_FORMAT);
        f.allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING)
            && f.flags
                .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
    }

    /// Like [`Renderer::new`], with the scene drawn into `scene_format`: [`HDR_FORMAT`] for HDR, or
    /// `Rgba8Unorm` where the device can't draw into floats.
    pub fn with_scene_format(
        device: &wgpu::Device,
        output_format: wgpu::TextureFormat,
        scene_format: wgpu::TextureFormat,
    ) -> Self {
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shadow"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/shadow.wgsl").into()),
        });
        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/scene.wgsl").into()),
        });
        let bloom_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bloom"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/bloom.wgsl").into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let up_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("upscale"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/upscale.wgsl").into()),
        });
        let exposure_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("exposure"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/exposure.wgsl").into()),
        });

        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow map"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());

        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow compare"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let lut_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("palette oklab lut"),
            size: wgpu::Extent3d {
                width: LUT_WIDTH,
                height: LUT_HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LOW_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let lut_view = lut_texture.create_view(&Default::default());

        let bloom_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bloom linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX)],
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                depth_texture_entry(1),
                comparison_sampler_entry(2),
                texture_entry(3, true),
                sampler_entry(4),
            ],
        });
        let bloom_extract_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bloom extract"),
                entries: &[
                    uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                    texture_entry(1, false),
                    texture_entry(2, false),
                ],
            });
        let bloom_blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom blur"),
            entries: &[
                uniform_entry(3, wgpu::ShaderStages::FRAGMENT),
                texture_entry(4, true),
                sampler_entry(5),
            ],
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, false),
                texture_entry(2, false),
                texture_entry(3, true),
                sampler_entry(4),
                texture_entry(5, false),
                texture_entry(6, false),
            ],
        });
        let exposure_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("exposure"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, false),
                texture_entry(2, false),
                texture_entry(3, false),
            ],
        });
        let up_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("upscale"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, false),
            ],
        });

        let mk_uniform = |label: &str, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let shadow_uniform = mk_uniform("shadow", std::mem::size_of::<ShadowUniform>());
        let shadow_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_uniform.as_entire_binding(),
            }],
        });
        let globals = mk_uniform("globals", std::mem::size_of::<Globals>());
        let waves = crate::waves::Waves::new(device, scene_format == HDR_FORMAT);
        let globals_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(waves.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&bloom_sampler),
                },
            ],
        });
        let extract_uniform = mk_uniform("bloom extract", std::mem::size_of::<ExtractUniform>());
        let bloom_h_uniform = mk_uniform("bloom h", std::mem::size_of::<BlurUniform>());
        let bloom_v_uniform = mk_uniform("bloom v", std::mem::size_of::<BlurUniform>());
        let bloom_h2_uniform = mk_uniform("bloom h2", std::mem::size_of::<BlurUniform>());
        let bloom_v2_uniform = mk_uniform("bloom v2", std::mem::size_of::<BlurUniform>());
        let post_uniform = mk_uniform("post", std::mem::size_of::<PostUniform>());
        let up_uniform = mk_uniform("upscale", std::mem::size_of::<UpUniform>());

        let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let instance_attrs = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
            7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4
        ];
        let buffers = [
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertex_attrs,
            },
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instance_attrs,
            },
        ];

        let shadow_vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3];
        let shadow_instance_attrs = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4
        ];
        let shadow_buffers = [
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &shadow_vertex_attrs,
            },
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &shadow_instance_attrs,
            },
        ];
        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow"),
            bind_group_layouts: &[Some(&shadow_bgl)],
            immediate_size: 0,
        });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &shadow_buffers.map(Some),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 1,
                    slope_scale: 1.5,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let low_target = Some(wgpu::ColorTargetState {
            format: scene_format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let scene_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &scene_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &buffers.map(Some),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &scene_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[low_target.clone(), low_target.clone()],
            }),
            multiview_mask: None,
            cache: None,
        });

        let fullscreen = |label: &str,
                          shader: &wgpu::ShaderModule,
                          fs_entry: &str,
                          layout: &wgpu::BindGroupLayout,
                          format: wgpu::TextureFormat| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs_entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let bloom_extract_pipeline = fullscreen(
            "bloom extract",
            &bloom_shader,
            "fs_extract",
            &bloom_extract_layout,
            scene_format,
        );
        let bloom_blur_pipeline = fullscreen(
            "bloom blur",
            &bloom_shader,
            "fs_blur",
            &bloom_blur_layout,
            scene_format,
        );
        let exposure_pipeline = fullscreen(
            "exposure",
            &exposure_shader,
            "fs",
            &exposure_layout,
            scene_format,
        );
        let post_pipeline = fullscreen("post", &post_shader, "fs", &post_layout, LOW_FORMAT);
        let up_pipeline = fullscreen("upscale", &up_shader, "fs", &up_layout, output_format);

        let instance_capacity = 1024;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: instance_capacity * std::mem::size_of::<Instance>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_instance_capacity = 1024;
        let shadow_instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow instances"),
            size: shadow_instance_capacity * std::mem::size_of::<Instance>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut r = Self {
            output_format,
            scene_format,
            exposure_pipeline,
            exposure_layout,
            bloom_h2_uniform,
            bloom_v2_uniform,
            exposure_flip: 0,
            frame_dt: 0.0,
            trace_level: 2,
            hdr_display: 0.0,
            shadow_pipeline,
            scene_pipeline,
            bloom_extract_pipeline,
            bloom_blur_pipeline,
            post_pipeline,
            up_pipeline,
            bloom_extract_layout,
            bloom_blur_layout,
            post_layout,
            up_layout,
            shadow_view,
            shadow_uniform,
            shadow_bind,
            globals,
            globals_bind,
            waves,
            extract_uniform,
            bloom_h_uniform,
            bloom_v_uniform,
            bloom_sampler,
            post_uniform,
            up_uniform,
            lut_texture,
            lut_view,
            lut_cache: PaletteLutCache::default(),
            meshes: Vec::new(),
            free_meshes: Vec::new(),
            instances,
            instance_capacity,
            shadow_instances,
            shadow_instance_capacity,
            order_scratch: Vec::new(),
            data_scratch: Vec::new(),
            ranges_scratch: Vec::new(),
            shadow_order_scratch: Vec::new(),
            shadow_data_scratch: Vec::new(),
            shadow_ranges_scratch: Vec::new(),
            targets: None,
            film: crate::film::Film::OFF,
            speed_blur: 0.0,
            prev_view_proj: None,
            box_mesh: MeshId(0),
            wheel_mesh: MeshId(0),
            cone_mesh: MeshId(0),
        };
        r.box_mesh = r.add_mesh(device, &MeshData::unit_box());
        r.wheel_mesh = r.add_mesh(device, &MeshData::wheel(12));
        r.cone_mesh = r.add_mesh(device, &MeshData::cone(7));
        r
    }

    /// Upload a mesh, reusing any previously freed mesh slot.
    pub fn add_mesh(&mut self, device: &wgpu::Device, data: &MeshData) -> MeshId {
        let gpu = upload_mesh(device, data);
        if let Some(idx) = self.free_meshes.pop() {
            self.meshes[idx as usize] = Some(gpu);
            MeshId(idx)
        } else {
            let idx = self.meshes.len() as u32;
            self.meshes.push(Some(gpu));
            MeshId(idx)
        }
    }

    /// Replace an uploaded mesh's contents (the old buffers are freed).
    pub fn replace_mesh(&mut self, device: &wgpu::Device, id: MeshId, data: &MeshData) {
        let gpu = upload_mesh(device, data);
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            if slot.is_none() {
                self.free_meshes.retain(|&f| f != id.0);
            }
            *slot = Some(gpu);
        }
    }

    /// Free an uploaded mesh's GPU buffers and return its slot to the free list.
    pub fn remove_mesh(&mut self, id: MeshId) {
        if id == self.box_mesh || id == self.wheel_mesh || id == self.cone_mesh {
            return;
        }
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            if slot.take().is_some() {
                self.free_meshes.push(id.0);
            }
        }
    }

    /// A 1 m cube centred on the origin.
    pub fn box_mesh(&self) -> MeshId {
        self.box_mesh
    }

    /// A wheel 1 m across and 1 m wide, its axle along y.
    pub fn wheel_mesh(&self) -> MeshId {
        self.wheel_mesh
    }

    /// A cone 1 m across and 1 m tall, standing on z = 0.
    pub fn cone_mesh(&self) -> MeshId {
        self.cone_mesh
    }

    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }

    /// Whether the scene is drawn in HDR (half floats), not clipped at white.
    pub fn hdr_scene(&self) -> bool {
        self.scene_format == HDR_FORMAT
    }

    /// Seconds since the last frame, so the eye adapts to dark and bright at a natural pace. 0 (the default)
    /// snaps it straight to each frame, which is what stills want.
    pub fn set_frame_dt(&mut self, dt: f32) {
        self.frame_dt = dt.max(0.0);
    }

    /// Screen-space tracing (reflections, ambient occlusion, bounce light): 0 off, 1 light, 2 full.
    pub fn set_trace_level(&mut self, level: u32) {
        self.trace_level = level.min(2);
    }

    pub fn trace_level(&self) -> u32 {
        self.trace_level
    }

    /// Draw into an HDR display's extra range: the brightest lights go up to `1 + headroom` times paper white
    /// (0 for an SDR display). Only meaningful when the output target is an extended-range float format.
    pub fn set_hdr_display(&mut self, headroom: f32) {
        self.hdr_display = headroom.clamp(0.0, 4.0);
    }

    /// Point the upscale at a new output format (when the canvas switches between SDR and HDR).
    pub fn set_output_format(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if format == self.output_format {
            return;
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("upscale"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/upscale.wgsl").into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("upscale"),
            bind_group_layouts: &[Some(&self.up_layout)],
            immediate_size: 0,
        });
        self.up_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("upscale"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.output_format = format;
    }

    fn ensure_palette_lut(&mut self, queue: &wgpu::Queue, palette: &[String]) -> usize {
        let (count, updated) = self.lut_cache.ensure(palette);
        if updated {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.lut_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &self.lut_cache.lut_buf,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(LUT_WIDTH * 4),
                    rows_per_image: Some(LUT_HEIGHT),
                },
                wgpu::Extent3d {
                    width: LUT_WIDTH,
                    height: LUT_HEIGHT,
                    depth_or_array_layers: 1,
                },
            );
        }
        count
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32, pixel_size: u32) {
        if let Some(t) = &self.targets {
            if t.width == width && t.height == height && t.pixel_size == pixel_size {
                return;
            }
        }
        let border = 2 * pixel_border(pixel_size);
        let low = (
            width.div_ceil(pixel_size).max(1) + border,
            height.div_ceil(pixel_size).max(1) + border,
        );
        let bloom_size = ((low.0 / 2).max(1), (low.1 / 2).max(1));
        let make = |label: &str, size: (u32, u32), format: wgpu::TextureFormat| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let hdr = self.scene_format;
        let color = make("low colour", low, hdr);
        let gbuf = make("low gbuffer", low, hdr);
        let depth = make("low depth", low, DEPTH_FORMAT);
        let bloom_a = make("bloom a", bloom_size, hdr);
        let bloom_b = make("bloom b", bloom_size, hdr);
        let finished = make("low finished", low, LOW_FORMAT);
        let exposure = [
            make("exposure a", (1, 1), hdr),
            make("exposure b", (1, 1), hdr),
        ];
        let exposure_bind = [0, 1].map(|k| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("exposure"),
                layout: &self.exposure_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.extract_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&gbuf),
                    },
                    // Frame writing target k reads the other one: last frame's adaptation.
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&exposure[1 - k]),
                    },
                ],
            })
        });
        let blur_bind = |label: &str, uniform: &wgpu::Buffer, src: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.bloom_blur_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::Sampler(&self.bloom_sampler),
                    },
                ],
            })
        };
        let bloom_h2_bind = blur_bind("bloom h2", &self.bloom_h2_uniform, &bloom_a);
        let bloom_v2_bind = blur_bind("bloom v2", &self.bloom_v2_uniform, &bloom_b);

        let bloom_extract_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom extract"),
            layout: &self.bloom_extract_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.extract_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&color),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&gbuf),
                },
            ],
        });
        let bloom_h_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom h"),
            layout: &self.bloom_blur_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.bloom_h_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&bloom_a),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.bloom_sampler),
                },
            ],
        });
        let bloom_v_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom v"),
            layout: &self.bloom_blur_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.bloom_v_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&bloom_b),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.bloom_sampler),
                },
            ],
        });
        let post_bind = [0, 1].map(|k| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("post"),
                layout: &self.post_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.post_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&gbuf),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&bloom_a),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.bloom_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&self.lut_view),
                    },
                    // The exposure this frame's metering pass wrote.
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&exposure[k]),
                    },
                ],
            })
        });
        let up_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("upscale"),
            layout: &self.up_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.up_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&finished),
                },
            ],
        });
        self.targets = Some(Targets {
            width,
            height,
            pixel_size,
            low,
            bloom_size,
            color,
            gbuf,
            depth,
            bloom_a,
            bloom_b,
            finished,
            bloom_extract_bind,
            bloom_h_bind,
            bloom_v_bind,
            bloom_h2_bind,
            bloom_v2_bind,
            exposure,
            exposure_bind,
            post_bind,
            up_bind,
        });
    }

    /// The film look for the next frames (`Film::OFF` for none). `cut`: the camera jumped to a new shot, so
    /// there is no movement since the last frame to blur.
    pub fn set_film(&mut self, film: crate::film::Film, cut: bool) {
        self.film = film;
        if cut {
            self.prev_view_proj = None;
        }
    }

    /// Speed blur for the next frames: the sides of the view smear outwards from the middle, as at real speed,
    /// while the middle (the road ahead and the car) stays sharp. 0 = off, 1 = full.
    pub fn set_speed_blur(&mut self, amount: f32) {
        self.speed_blur = amount.clamp(0.0, 1.0);
    }

    /// Draw a frame into `target`, a `width` x `height` texture of the renderer's output format.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
        scene: &Scene,
        style: &StyleDials,
    ) -> FrameInfo {
        // Clamp dials locally without cloning StyleDials or re-allocating palette Strings.
        let pixel_size = style.pixel_size.clamp(1, 16);
        let dither = style.dither.clamp(0.0, 1.0);
        let dither_size = if style.dither_size >= 8 { 8u32 } else { 4u32 };
        let outline = style.outline.min(2);
        let outline_strength = style.outline_strength.clamp(0.0, 1.0);
        let light_steps = style.light_steps.min(16);
        let ambient = style.ambient.clamp(0.0, 1.0);
        let fog_density = style.fog_density.clamp(0.0, 0.05);
        let saturation = style.saturation.clamp(0.0, 3.0);
        let contrast = style.contrast.clamp(0.2, 3.0);
        let fov_deg = style.fov_deg.clamp(20.0, 110.0);

        let atmo = scene.atmosphere;
        self.ensure_targets(device, width.max(1), height.max(1), pixel_size);
        let palette_count = self.ensure_palette_lut(queue, &style.palette);

        let cam = &scene.camera;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let (view_proj, pixel_shift) = match self.targets.as_ref() {
            Some(t) if pixel_size > 1 => {
                stable_view_proj(cam, fov_deg, width.max(1), height.max(1), pixel_size, t.low)
            }
            _ => (cam.view_proj(aspect, fov_deg), [0.0, 0.0]),
        };
        let inv_view_proj = view_proj.inverse();
        let sun = style.sun_dir();
        let sun_vec = Vec3::from(sun);
        let rgb = |h: &str, fallback: [f32; 3]| parse_hex(h).unwrap_or(fallback);
        let sun_color = rgb(&style.sun_color, [1.0; 3]);
        let horizon = rgb(&style.sky_horizon, [0.8, 0.9, 1.0]);
        let top = rgb(&style.sky_top, [0.3, 0.5, 0.8]);

        let shadows_active = scene.shadows && !scene.showroom;
        let light_vp = if shadows_active {
            shadow_view_proj(cam, sun_vec, SHADOW_RADIUS)
        } else {
            Mat4::IDENTITY
        };

        // Pack player lamp + up to 5 extra lamps.
        let mut lamp_pos = [[0.0f32; 4]; MAX_LAMPS];
        let mut lamp_dir = [[0.0, 0.0, -1.0, 1.0]; MAX_LAMPS];
        let mut lamp_i = 0usize;
        for l in scene.lamp.iter().chain(scene.extra_lamps.iter()) {
            if lamp_i >= MAX_LAMPS {
                break;
            }
            if l.strength > 0.0 {
                lamp_pos[lamp_i] = [
                    l.position.x,
                    l.position.y,
                    l.position.z,
                    LAMP_STRENGTH * l.strength,
                ];
                lamp_dir[lamp_i] = [l.direction.x, l.direction.y, l.direction.z, LAMP_RANGE];
                lamp_i += 1;
            }
        }
        let mut brake_glow = [[0.0f32; 4]; MAX_BRAKE_GLOWS];
        for (dst, &(pos, intensity)) in brake_glow.iter_mut().zip(&scene.brake_glows) {
            if intensity > 0.0 {
                *dst = [pos[0], pos[1], pos[2], intensity.clamp(0.0, 1.5)];
            }
        }

        if shadows_active {
            let su = ShadowUniform {
                light_vp: light_vp.to_cols_array_2d(),
            };
            queue.write_buffer(&self.shadow_uniform, 0, bytemuck::bytes_of(&su));
        }

        let showroom_f = if scene.showroom { 1.0 } else { 0.0 };
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            light_vp: light_vp.to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, cam.far],
            sun_dir: [sun[0], sun[1], sun[2], light_steps as f32],
            sun_color: [sun_color[0], sun_color[1], sun_color[2], ambient],
            sky_top: [top[0], top[1], top[2], showroom_f],
            fog: [horizon[0], horizon[1], horizon[2], fog_density],
            extra: [
                atmo.wet,
                atmo.night,
                atmo.step_dither,
                if shadows_active { 1.0 } else { 0.0 },
            ],
            lamp_pos,
            lamp_dir,
            brake_glow,
            street_pos: {
                let mut a = [[0.0; 4]; MAX_STREET_LIGHTS];
                for (dst, l) in a.iter_mut().zip(&scene.street_lights) {
                    *dst = l.position;
                }
                a
            },
            street_col: {
                let mut a = [[0.0, 0.0, 0.0, 1.0]; MAX_STREET_LIGHTS];
                for (dst, l) in a.iter_mut().zip(&scene.street_lights) {
                    *dst = l.color;
                }
                a
            },
            liveries: {
                let mut l = [[[0.0; 4]; 5]; crate::livery::MAX_LIVERIES];
                for (dst, src) in l.iter_mut().zip(&scene.liveries) {
                    *dst = *src;
                }
                l
            },
            hdr: [
                if self.hdr_scene() { EMISSIVE_GAIN } else { 1.0 },
                // Water's waves and rain rings: the clock (wrapped, so a long run keeps its precision) and rain.
                scene.time_s.rem_euclid(3600.0),
                atmo.rain,
                0.0,
            ],
            wave: self.waves.window(),
            mist: if scene.showroom { [0.0; 4] } else { scene.mist },
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        let targets = self.targets.as_ref().expect("targets");
        let low = targets.low;
        let bloom_size = targets.bloom_size;

        let extract_u = ExtractUniform {
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, 1.0],
            sun_dir: [sun[0], sun[1], sun[2], atmo.disc],
            sun_color: [
                atmo.disc_color[0],
                atmo.disc_color[1],
                atmo.disc_color[2],
                showroom_f,
            ],
            // w: seconds since the last frame for the eye's adaptation (0 snaps to this frame).
            info: [low.0 as f32, low.1 as f32, cam.far, self.frame_dt],
        };
        queue.write_buffer(&self.extract_uniform, 0, bytemuck::bytes_of(&extract_u));
        let bh = BlurUniform {
            dir: [
                1.0 / bloom_size.0 as f32,
                0.0,
                bloom_size.0 as f32,
                bloom_size.1 as f32,
            ],
        };
        let bv = BlurUniform {
            dir: [
                0.0,
                1.0 / bloom_size.1 as f32,
                bloom_size.0 as f32,
                bloom_size.1 as f32,
            ],
        };
        queue.write_buffer(&self.bloom_h_uniform, 0, bytemuck::bytes_of(&bh));
        queue.write_buffer(&self.bloom_v_uniform, 0, bytemuck::bytes_of(&bv));
        // The second round blurs the blurred glow again with taps twice as far apart: the wide halo round bright lights.
        let wide = |b: BlurUniform| BlurUniform {
            dir: [b.dir[0] * 2.0, b.dir[1] * 2.0, b.dir[2], b.dir[3]],
        };
        queue.write_buffer(&self.bloom_h2_uniform, 0, bytemuck::bytes_of(&wide(bh)));
        queue.write_buffer(&self.bloom_v2_uniform, 0, bytemuck::bytes_of(&wide(bv)));

        let bloom_strength = if scene.showroom { 0.45 } else { 0.68 }
            // HDR lights are several times brighter: the glow takes them at the same overall strength.
            * if self.hdr_scene() { 0.36 } else { 0.9 };
        let post = PostUniform {
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, scene.time_s],
            sky_top: [top[0], top[1], top[2], atmo.cloud_cover],
            sky_horizon: [horizon[0], horizon[1], horizon[2], atmo.night],
            sun_dir: [sun[0], sun[1], sun[2], atmo.disc],
            sun_color: [
                atmo.disc_color[0],
                atmo.disc_color[1],
                atmo.disc_color[2],
                showroom_f,
            ],
            outline: [outline as f32, outline_strength, cam.far, fog_density],
            grade: [saturation, contrast, dither, dither_size as f32],
            info: [palette_count as f32, low.0 as f32, low.1 as f32, atmo.stars],
            bloom_info: [
                bloom_strength,
                atmo.wet,
                atmo.rain,
                if scene.showroom { 0.0 } else { scene.sky_glow },
            ],
            prev_view_proj: self.prev_view_proj.unwrap_or(view_proj).to_cols_array_2d(),
            film: [
                self.film.flare * atmo.disc,
                self.film.focus.max(0.5),
                self.film.dof,
                self.film.blur,
            ],
            lift: [self.film.lift[0], self.film.lift[1], self.film.lift[2], 0.0],
            gain: [self.film.gain[0], self.film.gain[1], self.film.gain[2], 0.0],
            night: [
                style.streaks.clamp(0.0, 1.0) * atmo.wet,
                style.trails.clamp(0.0, 1.0),
                style.grain.clamp(0.0, 1.0),
                style.vignette.clamp(0.0, 1.0),
            ],
            range: if scene.showroom {
                [0.0; 4]
            } else {
                scene.range
            },
            view_proj: view_proj.to_cols_array_2d(),
            trace: match (self.trace_level, scene.showroom) {
                (_, true) | (0, _) => [0.0; 4],
                (1, _) => [12.0, 4.0, 0.0, 0.2],
                _ => [24.0, 8.0, 1.0, 0.2],
            },
            exposure: if self.hdr_scene() && !scene.showroom {
                [EXPOSURE_KEY, 0.45, 0.95, 1.6]
            } else {
                [EXPOSURE_KEY, 0.0, 1.0, 1.0]
            },
            hdr: [
                if self.hdr_scene() { 1.0 } else { 0.0 },
                0.62,
                // Raindrops on the lens (off on the lowest quality, where nothing is traced).
                if self.hdr_scene() && self.trace_level > 0 && !scene.showroom {
                    atmo.rain
                } else {
                    0.0
                },
                if scene.showroom { 0.0 } else { self.speed_blur },
            ],
            shafts: if scene.showroom || self.trace_level == 0 || style.shafts <= 0.0 {
                [0.0; 4]
            } else {
                let full = self.trace_level >= 2;
                // Shafts from a low sun are the strongest; the moon's are fainter; cloud and rain hide the disc.
                let low = 1.0 - smoothstep(0.12, 0.55, sun[2]);
                let sun_amount =
                    style.shafts * atmo.disc * (0.35 + 0.65 * low) * (1.0 - 0.6 * atmo.night);
                // The air: a faint haze on a clear night, thick in rain, thicker with more fog.
                let air = style.shafts
                    * (0.02 + 0.1 * atmo.rain + 6.0 * fog_density)
                    * atmo.night.max(atmo.lamps);
                [
                    sun_amount,
                    if full { 24.0 } else { 12.0 },
                    air,
                    if full { HAZE_LIGHTS as f32 } else { 8.0 },
                ]
            },
            haze_pos: [[0.0; 4]; HAZE_LIGHTS],
            haze_col: [[0.0; 4]; HAZE_LIGHTS],
            beam_pos: lamp_pos,
            beam_dir: lamp_dir,
            sun_px: {
                // Where the sun's disc lands on the low-res image (w 1 when it is in front of the camera).
                let far = cam.eye + Vec3::from(sun) * cam.far * 0.5;
                let c = view_proj * far.extend(1.0);
                if c.w > 0.0 {
                    let (x, y) = (c.x / c.w, c.y / c.w);
                    [
                        (x * 0.5 + 0.5) * low.0 as f32,
                        (0.5 - y * 0.5) * low.1 as f32,
                        0.0,
                        1.0,
                    ]
                } else {
                    [0.0; 4]
                }
            },
        };
        let mut post = post;
        if post.shafts[2] > 0.0 {
            // The streetlights nearest the camera (the scene's list is nearest the car, in no order).
            let mut near: Vec<&crate::street::StreetLight> = scene.street_lights.iter().collect();
            let d2 = |l: &crate::street::StreetLight| {
                let p = l.position;
                (p[0] - cam.eye.x).powi(2) + (p[1] - cam.eye.y).powi(2) + (p[2] - cam.eye.z).powi(2)
            };
            near.sort_by(|a, b| d2(a).total_cmp(&d2(b)));
            for (i, l) in near.iter().take(HAZE_LIGHTS).enumerate() {
                post.haze_pos[i] = l.position;
                post.haze_col[i] = l.color;
            }
        }
        self.prev_view_proj = Some(view_proj);
        queue.write_buffer(&self.post_uniform, 0, bytemuck::bytes_of(&post));
        let srgb = if self.output_format.is_srgb() {
            1.0
        } else {
            0.0
        };
        queue.write_buffer(
            &self.up_uniform,
            0,
            bytemuck::bytes_of(&UpUniform {
                info: [pixel_size as f32, srgb, pixel_shift[0], pixel_shift[1]],
                hdr: [
                    if self.output_format == HDR_FORMAT {
                        self.hdr_display
                    } else {
                        0.0
                    },
                    0.0,
                    0.0,
                    0.0,
                ],
            }),
        );

        // Frustum-cull & batch visible scene instances using reusable scratch buffers.
        let view_planes = extract_frustum(&view_proj);
        self.order_scratch.clear();
        for (i, it) in scene.items.iter().enumerate() {
            let Some(m) = self.meshes.get(it.mesh.0 as usize).and_then(Option::as_ref) else {
                continue;
            };
            let (c, r) = m.bounds;
            let scale = it
                .model
                .x_axis
                .truncate()
                .length()
                .max(it.model.y_axis.truncate().length())
                .max(it.model.z_axis.truncate().length());
            if sphere_in_planes(&view_planes, it.model.transform_point3(c), r * scale + 0.5) {
                self.order_scratch.push(i);
            }
        }
        self.order_scratch.sort_by_key(|&i| scene.items[i].mesh);
        self.data_scratch.clear();
        self.data_scratch.reserve(self.order_scratch.len());
        for &i in &self.order_scratch {
            let it = &scene.items[i];
            let n = Mat4::from_mat3(glam::Mat3::from_mat4(it.model).inverse().transpose());
            let nc = n.to_cols_array_2d();
            self.data_scratch.push(Instance {
                model: it.model.to_cols_array_2d(),
                normal: [nc[0], nc[1], nc[2]],
                color: it.color,
            });
        }
        if self.data_scratch.len() as u64 > self.instance_capacity {
            self.instance_capacity = (self.data_scratch.len() as u64).next_power_of_two();
            self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("instances"),
                size: self.instance_capacity * std::mem::size_of::<Instance>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !self.data_scratch.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.data_scratch));
        }
        self.ranges_scratch.clear();
        for (k, &i) in self.order_scratch.iter().enumerate() {
            let mesh = scene.items[i].mesh;
            match self.ranges_scratch.last_mut() {
                Some((m, _, end)) if *m == mesh => *end = k as u32 + 1,
                _ => self.ranges_scratch.push((mesh, k as u32, k as u32 + 1)),
            }
        }

        // Cull & batch shadow casters when shadows are enabled.
        self.shadow_order_scratch.clear();
        self.shadow_data_scratch.clear();
        self.shadow_ranges_scratch.clear();
        if shadows_active {
            let shadow_planes = extract_ortho_frustum(&light_vp);
            for (i, it) in scene.items.iter().enumerate() {
                // Only opaque lit surfaces and glossy car bodies/trim cast shadows.
                let a = it.color[3];
                let casts = (0.5..=1.5).contains(&a) || (3.5..=5.5).contains(&a) || a >= 9.5;
                if !casts {
                    continue;
                }
                let Some(m) = self.meshes.get(it.mesh.0 as usize).and_then(Option::as_ref) else {
                    continue;
                };
                let (c, r) = m.bounds;
                let scale = it
                    .model
                    .x_axis
                    .truncate()
                    .length()
                    .max(it.model.y_axis.truncate().length())
                    .max(it.model.z_axis.truncate().length());
                if sphere_in_planes(
                    &shadow_planes,
                    it.model.transform_point3(c),
                    r * scale + 1.0,
                ) {
                    self.shadow_order_scratch.push(i);
                }
            }
            self.shadow_order_scratch
                .sort_by_key(|&i| scene.items[i].mesh);
            self.shadow_data_scratch
                .reserve(self.shadow_order_scratch.len());
            for &i in &self.shadow_order_scratch {
                let it = &scene.items[i];
                self.shadow_data_scratch.push(Instance {
                    model: it.model.to_cols_array_2d(),
                    normal: [[0.0; 4]; 3],
                    color: it.color,
                });
            }
            if self.shadow_data_scratch.len() as u64 > self.shadow_instance_capacity {
                self.shadow_instance_capacity =
                    (self.shadow_data_scratch.len() as u64).next_power_of_two();
                self.shadow_instances = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("shadow instances"),
                    size: self.shadow_instance_capacity * std::mem::size_of::<Instance>() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            if !self.shadow_data_scratch.is_empty() {
                queue.write_buffer(
                    &self.shadow_instances,
                    0,
                    bytemuck::cast_slice(&self.shadow_data_scratch),
                );
            }
            for (k, &i) in self.shadow_order_scratch.iter().enumerate() {
                let mesh = scene.items[i].mesh;
                match self.shadow_ranges_scratch.last_mut() {
                    Some((m, _, end)) if *m == mesh => *end = k as u32 + 1,
                    _ => self
                        .shadow_ranges_scratch
                        .push((mesh, k as u32, k as u32 + 1)),
                }
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });

        // Pass 0: directional shadow map.
        if shadows_active {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_bind, &[]);
            pass.set_vertex_buffer(1, self.shadow_instances.slice(..));
            for &(mesh, start, end) in &self.shadow_ranges_scratch {
                // An empty mesh (a short town street can give one) has no buffer to bind.
                if let Some(m) = self.meshes[mesh.0 as usize]
                    .as_ref()
                    .filter(|m| m.count > 0)
                {
                    pass.set_vertex_buffer(0, m.vertices.slice(..));
                    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.count, 0, start..end);
                }
            }
        }

        let targets = self.targets.as_ref().expect("targets");

        // Waves round the car, stepped before the scene reads them.
        self.waves.step(
            queue,
            &mut encoder,
            scene.wave_centre,
            &scene.wakes,
            self.frame_dt,
        );

        // Pass 1: 3D scene at low resolution.
        {
            // Alpha 1 in both targets decodes to the far depth, which the pixel pass reads as sky.
            let clear = wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &targets.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &targets.gbuf,
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear,
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        // Reversed depth (near = 1, far = 0): float depth keeps its precision far away.
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.scene_pipeline);
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for &(mesh, start, end) in &self.ranges_scratch {
                // An empty mesh (a short town street can give one) has no buffer to bind.
                if let Some(m) = self.meshes[mesh.0 as usize]
                    .as_ref()
                    .filter(|m| m.count > 0)
                {
                    pass.set_vertex_buffer(0, m.vertices.slice(..));
                    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.count, 0, start..end);
                }
            }
        }

        // Fullscreen helper (LoadOp::Load avoids redundant clears on full-screen overwrite passes).
        let fullscreen_pass = |encoder: &mut wgpu::CommandEncoder,
                               label: &str,
                               view: &wgpu::TextureView,
                               pipeline: &wgpu::RenderPipeline,
                               bind: &wgpu::BindGroup| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        };

        // Pass 2: half-res emissive bloom extract + separable H/V Gaussian blur.
        fullscreen_pass(
            &mut encoder,
            "bloom extract",
            &targets.bloom_a,
            &self.bloom_extract_pipeline,
            &targets.bloom_extract_bind,
        );
        fullscreen_pass(
            &mut encoder,
            "bloom h",
            &targets.bloom_b,
            &self.bloom_blur_pipeline,
            &targets.bloom_h_bind,
        );
        fullscreen_pass(
            &mut encoder,
            "bloom v",
            &targets.bloom_a,
            &self.bloom_blur_pipeline,
            &targets.bloom_v_bind,
        );
        fullscreen_pass(
            &mut encoder,
            "bloom h2",
            &targets.bloom_b,
            &self.bloom_blur_pipeline,
            &targets.bloom_h2_bind,
        );
        fullscreen_pass(
            &mut encoder,
            "bloom v2",
            &targets.bloom_a,
            &self.bloom_blur_pipeline,
            &targets.bloom_v2_bind,
        );

        // Pass 3: meter the scene into this frame's exposure target (reading last frame's from the other).
        let k = self.exposure_flip;
        fullscreen_pass(
            &mut encoder,
            "exposure",
            &targets.exposure[k],
            &self.exposure_pipeline,
            &targets.exposure_bind[k],
        );

        // Pass 3 & 4: pixel pass (sky, clouds, outlines, bloom, grade, OKLab LUT) + upscale.
        fullscreen_pass(
            &mut encoder,
            "pixel pass",
            &targets.finished,
            &self.post_pipeline,
            &targets.post_bind[k],
        );
        fullscreen_pass(
            &mut encoder,
            "upscale",
            target,
            &self.up_pipeline,
            &targets.up_bind,
        );
        queue.submit([encoder.finish()]);
        self.exposure_flip = 1 - k;

        FrameInfo {
            low_res: (
                low.0 - 2 * pixel_border(pixel_size),
                low.1 - 2 * pixel_border(pixel_size),
            ),
            pixel_shift,
            draw_calls: self.shadow_ranges_scratch.len() as u32
                + self.ranges_scratch.len() as u32
                + 8,
            instances: self.data_scratch.len() as u32,
        }
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod cull_tests {
    use super::*;
    use crate::scene::Camera;

    #[test]
    fn stable_pixels_put_the_true_aim_back_on_the_screen_centre() {
        let (w, h, ps) = (960u32, 540u32, 4u32);
        let tex = (w / ps + 2, h / ps + 2);
        for k in 0..40 {
            let a = k as f32 * 0.137;
            let cam = Camera {
                eye: Vec3::new(3.0, -2.0, 1.5),
                target: Vec3::new(
                    3.0 + 20.0 * a.cos(),
                    -2.0 + 20.0 * a.sin(),
                    1.5 + (a * 3.0).sin() * 4.0,
                ),
                ..Default::default()
            };
            let (vp, shift) = stable_view_proj(&cam, 70.0, w, h, ps, tex);
            assert!(shift[0].abs() <= 0.5 + 1e-3 && shift[1].abs() <= 0.5 + 1e-3);
            let c = vp.project_point3(cam.target);
            // NDC -> texel, y down; then the upscale's mapping back to a screen position in low-res pixels.
            let tx = (c.x * 0.5 + 0.5) * tex.0 as f32;
            let ty = (0.5 - c.y * 0.5) * tex.1 as f32;
            let (sx, sy) = (tx - 1.0 + shift[0], ty - 1.0 + shift[1]);
            let (cx, cy) = (w as f32 / ps as f32 * 0.5, h as f32 / ps as f32 * 0.5);
            assert!(
                (sx - cx).abs() < 0.05 && (sy - cy).abs() < 0.05,
                "{k}: {sx},{sy}"
            );
        }
    }

    #[test]
    fn only_what_the_camera_can_see_is_drawn() {
        let cam = Camera {
            eye: Vec3::new(0.0, 0.0, 1.5),
            target: Vec3::new(10.0, 0.0, 1.5),
            ..Camera::default()
        };
        let vp = cam.view_proj(16.0 / 9.0, 60.0);
        // Ahead: drawn. Behind, far off to the side or past the far plane: skipped.
        assert!(sphere_in_view(&vp, Vec3::new(30.0, 0.0, 0.0), 1.0));
        assert!(!sphere_in_view(&vp, Vec3::new(-30.0, 0.0, 0.0), 1.0));
        assert!(!sphere_in_view(&vp, Vec3::new(5.0, 60.0, 0.0), 1.0));
        assert!(!sphere_in_view(
            &vp,
            Vec3::new(cam.far + 50.0, 0.0, 0.0),
            1.0
        ));
        // A big object whose middle is behind the camera but which reaches into view still draws.
        assert!(sphere_in_view(&vp, Vec3::new(-5.0, 0.0, 0.0), 20.0));
        // Right at the lens (the near plane is not tested).
        assert!(sphere_in_view(&vp, Vec3::new(0.05, 0.0, 1.5), 0.01));
    }

    #[test]
    fn depth_is_reversed() {
        let cam = Camera {
            eye: Vec3::ZERO,
            target: Vec3::X,
            ..Camera::default()
        };
        let vp = cam.view_proj(1.0, 60.0);
        let depth = |x: f32| {
            let c = vp * Vec3::new(x, 0.0, 0.0).extend(1.0);
            c.z / c.w
        };
        assert!(depth(1.0) > depth(10.0) && depth(10.0) > depth(200.0));
        assert!((depth(cam.near) - 1.0).abs() < 1e-4);
        assert!(depth(cam.far).abs() < 1e-4);
    }

    #[test]
    fn shadow_frustum_centers_on_camera_target_at_any_elevation() {
        let cam = Camera {
            eye: Vec3::new(400.0, -250.0, 185.0),
            target: Vec3::new(410.0, -250.0, 182.0),
            ..Camera::default()
        };
        let sun = Vec3::new(-0.5, -0.4, 0.7).normalize();
        let lvp = shadow_view_proj(&cam, sun, SHADOW_RADIUS);
        let clip = lvp * cam.target.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() < 0.5 && ndc.y.abs() < 0.5, "ndc {ndc:?}");
        assert!(ndc.z > 0.2 && ndc.z < 0.8, "ndc.z {}", ndc.z);
    }

    #[test]
    fn oklab_lut_maps_palette_entries_to_themselves() {
        let pal = [
            [0.05, 0.08, 0.14],
            [0.85, 0.20, 0.18],
            [0.20, 0.65, 0.30],
            [0.95, 0.95, 0.90],
        ];
        let mut buf = Vec::new();
        build_oklab_lut(&pal, &mut buf);
        assert_eq!(buf.len(), (LUT_WIDTH * LUT_HEIGHT * 4) as usize);
        for c in pal {
            let ri = (c[0] * 31.0).round() as usize;
            let gi = (c[1] * 31.0).round() as usize;
            let bi = (c[2] * 31.0).round() as usize;
            let idx = (gi * LUT_WIDTH as usize + bi * LUT_DIM as usize + ri) * 4;
            let got = &buf[idx..idx + 3];
            let exp = [
                (c[0] * 255.0).round() as u8,
                (c[1] * 255.0).round() as u8,
                (c[2] * 255.0).round() as u8,
            ];
            assert_eq!(got, exp);
        }
    }

    /// Reference implementation matching the original uncached `build_oklab_lut`.
    fn build_oklab_lut_reference(palette: &[[f32; 3]], out: &mut Vec<u8>) {
        let pal: Vec<([f32; 3], [u8; 4])> = palette
            .iter()
            .map(|&c| {
                let lab = linear_rgb_to_oklab(
                    srgb_to_linear(c[0]),
                    srgb_to_linear(c[1]),
                    srgb_to_linear(c[2]),
                );
                let rgba = [
                    (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    255,
                ];
                (lab, rgba)
            })
            .collect();
        if pal.is_empty() {
            return;
        }
        let mut lin = [0.0f32; LUT_DIM as usize];
        for (i, slot) in lin.iter_mut().enumerate() {
            *slot = srgb_to_linear(i as f32 / (LUT_DIM - 1) as f32);
        }
        out.resize((LUT_WIDTH * LUT_HEIGHT * 4) as usize, 255);
        for g in 0..LUT_DIM as usize {
            let gl = lin[g];
            let row_offset = g * LUT_WIDTH as usize;
            for b in 0..LUT_DIM as usize {
                let bl = lin[b];
                let slice_offset = row_offset + b * LUT_DIM as usize;
                for (r, &rl) in lin.iter().enumerate() {
                    let lab = linear_rgb_to_oklab(rl, gl, bl);
                    let mut best_d = f32::MAX;
                    let mut best_rgba = pal[0].1;
                    for &(plab, rgba) in &pal {
                        let dl = lab[0] - plab[0];
                        let da = lab[1] - plab[1];
                        let db = lab[2] - plab[2];
                        let d = dl * dl + da * da + db * db;
                        if d < best_d {
                            best_d = d;
                            best_rgba = rgba;
                        }
                    }
                    let idx = (slice_offset + r) * 4;
                    out[idx..idx + 4].copy_from_slice(&best_rgba);
                }
            }
        }
    }

    #[test]
    fn incremental_suffix_updates_are_bit_identical_to_reference_lut() {
        let nightrun = StyleDials::preset("nightrun").unwrap();
        let base_len = nightrun.palette.len();
        assert_eq!(base_len, 78);

        let mut cache = PaletteLutCache::default();
        let mut expected = Vec::new();

        // Start with the static base palette.
        let (count, updated) = cache.ensure(&nightrun.palette);
        assert_eq!(count, base_len);
        assert!(updated);
        assert_eq!(cache.base_palette.len(), base_len);
        build_oklab_lut_reference(&nightrun.palette_rgb(), &mut expected);
        assert_eq!(cache.lut_buf, expected);

        // Append 15 unquantized dynamic colors across several steps and verify bit-exactness.
        for step in 0..4 {
            let mut pal = nightrun.palette.clone();
            for i in 0..MAX_DYNAMIC_SUFFIX {
                let r = ((step * 37 + i * 13) % 256) as u8;
                let g = ((step * 53 + i * 19) % 256) as u8;
                let b = ((step * 71 + i * 29) % 256) as u8;
                pal.push(format!("#{r:02x}{g:02x}{b:02x}"));
            }
            let (count, updated) = cache.ensure(&pal);
            assert_eq!(count, base_len + MAX_DYNAMIC_SUFFIX);
            assert!(updated);
            // Base prefix must stay cached at 54 entries without invalidation.
            assert_eq!(cache.base_palette.len(), base_len);

            let rgb: Vec<[f32; 3]> = pal.iter().filter_map(|h| parse_hex(h)).collect();
            build_oklab_lut_reference(&rgb, &mut expected);
            assert_eq!(cache.lut_buf, expected, "mismatch on dynamic step {step}");
        }

        // Return to the base palette (empty suffix) and confirm exact match.
        let (count, updated) = cache.ensure(&nightrun.palette);
        assert_eq!(count, base_len);
        assert!(updated);
        assert_eq!(cache.base_palette.len(), base_len);
        build_oklab_lut_reference(&nightrun.palette_rgb(), &mut expected);
        assert_eq!(cache.lut_buf, expected);
    }

    #[test]
    fn switching_presets_or_shrinking_palette_invalidates_base_cache() {
        let nightrun = StyleDials::preset("nightrun").unwrap();
        let arcade = StyleDials::preset("arcade").unwrap();
        let mut cache = PaletteLutCache::default();
        let mut expected = Vec::new();

        // Warm cache on nightrun + dynamic suffix (first frame starts with 69, second frame shrinks base to 54).
        let mut nr_a = nightrun.palette.clone();
        let mut nr_b = nightrun.palette.clone();
        for i in 0..MAX_DYNAMIC_SUFFIX {
            nr_a.push(format!("#{:02x}2040", (i * 10) as u8));
            nr_b.push(format!("#{:02x}3050", (i * 10 + 5) as u8));
        }
        assert!(cache.ensure(&nr_a).1);
        assert!(cache.ensure(&nr_b).1);
        assert_eq!(cache.base_palette.len(), nightrun.palette.len());

        // Switch to arcade preset: base_palette must invalidate and match arcade exactly.
        let (count, updated) = cache.ensure(&arcade.palette);
        assert_eq!(count, arcade.palette.len());
        assert!(updated);
        assert_eq!(cache.base_palette.len(), arcade.palette.len());
        build_oklab_lut_reference(&arcade.palette_rgb(), &mut expected);
        assert_eq!(cache.lut_buf, expected);

        // Shrink to a small custom palette: base_palette must invalidate cleanly.
        let custom: Vec<String> = ["#101820", "#405060", "#d08040", "#f8f4e8"]
            .into_iter()
            .map(String::from)
            .collect();
        let (count, updated) = cache.ensure(&custom);
        assert_eq!(count, 4);
        assert!(updated);
        assert_eq!(cache.base_palette.len(), 4);
        let custom_rgb: Vec<[f32; 3]> = custom.iter().filter_map(|h| parse_hex(h)).collect();
        build_oklab_lut_reference(&custom_rgb, &mut expected);
        assert_eq!(cache.lut_buf, expected);
    }

    #[test]
    fn static_frames_reuse_cached_palette_count_without_rebuilding() {
        let mut cache = PaletteLutCache::default();
        let mut pal = StyleDials::preset("arcade").unwrap().palette;
        pal.push("not-a-valid-hex".to_string());
        let expected_valid = pal.len() - 1;

        let (c1, u1) = cache.ensure(&pal);
        assert_eq!((c1, u1), (expected_valid, true));

        // Identical slice hits cached_palette equality fast path without re-parsing or rebuilding.
        let (c2, u2) = cache.ensure(&pal);
        assert_eq!((c2, u2), (expected_valid, false));
        assert_eq!(cache.cached_palette_count, expected_valid);

        // Empty palette returns 0 without invalidating the cached LUT.
        assert_eq!(cache.ensure(&[]), (0, false));
        assert_eq!(cache.ensure(&pal), (expected_valid, false));
    }

    #[test]
    #[ignore = "benchmark"]
    fn bench_incremental_oklab_lut_speedup() {
        use std::time::Instant;

        let nightrun = StyleDials::preset("nightrun").unwrap();
        let mut pal_a = nightrun.palette_rgb();
        let mut pal_b = nightrun.palette_rgb();
        for i in 0..MAX_DYNAMIC_SUFFIX {
            pal_a.push([0.05 + i as f32 * 0.04, 0.1 + i as f32 * 0.03, 0.2]);
            pal_b.push([0.07 + i as f32 * 0.04, 0.12 + i as f32 * 0.03, 0.25]);
        }

        let mut ref_out = Vec::new();
        let mut base_times = Vec::new();
        for _ in 0..25 {
            let t0 = Instant::now();
            build_oklab_lut_reference(&pal_b, &mut ref_out);
            base_times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        base_times.sort_by(|a, b| a.total_cmp(b));
        let base_med = base_times[base_times.len() / 2];

        let mut cache = PaletteLutCache::default();
        // Prime base_palette (54 entries).
        cache.update_rgb(&nightrun.palette_rgb());
        let mut inc_times = Vec::new();
        for k in 0..50 {
            let p = if k % 2 == 0 { &pal_a } else { &pal_b };
            let t0 = Instant::now();
            cache.update_rgb(p);
            inc_times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        inc_times.sort_by(|a, b| a.total_cmp(b));
        let inc_med = inc_times[inc_times.len() / 2];
        let speedup = base_med / inc_med;
        println!(
            "OKLab LUT nightrun (54+15): baseline={base_med:.3} ms, incremental={inc_med:.3} ms, speedup={speedup:.2}x"
        );
        assert!(
            speedup >= 5.0,
            "expected >= 5x speedup, got {speedup:.2}x (baseline={base_med:.3} ms, inc={inc_med:.3} ms)"
        );
    }
}
