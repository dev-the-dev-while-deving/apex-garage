// Pass 3: the pixel finishing pass at low resolution.
// Stylized sky dome with drifting chunky clouds, solar halo & moon (or studio showroom backdrop),
// clean view-space depth/normal dark-indigo ink outlines, additive emissive bloom, colour grade,
// and 32^3 perceptual OKLab palette LUT with ordered Bayer dithering.

struct Post {
    inv_view_proj: mat4x4f,
    camera_pos: vec4f,  // xyz, w = time_s
    sky_top: vec4f,     // rgb, w = cloud_cover (0..1)
    sky_horizon: vec4f, // rgb, w = night (0..1)
    sun_dir: vec4f,     // xyz towards sun/moon, w = disc visibility
    sun_color: vec4f,   // rgb disc color, w = showroom flag (1 = studio)
    outline: vec4f,     // x = thickness (px), y = strength, z = far distance, w = fog density
    grade: vec4f,       // x = saturation, y = contrast, z = dither, w = dither size
    info: vec4f,        // x = palette count, y = low-res width, z = low-res height, w = stars
    bloom_info: vec4f,  // x = bloom strength, y = road wetness, z = rain, w = city sky glow
    // Film look (cinematic shots only; every part is skipped at zero strength).
    prev_view_proj: mat4x4f,
    film: vec4f,   // x = flare, y = focus distance (m), z = depth of field, w = motion blur
    lift: vec4f,   // grade: shadows lifted towards this
    gain: vec4f,   // grade: highlights multiplied by this
    sun_px: vec4f, // the sun's place on the low-res image (xy), w = 1 when it is in front of the camera
    // Night look: x = wet streaks, y = light trails, z = film grain, w = vignette (all 0 = off).
    night: vec4f,
    // Far mountain ranges: x = height, y = snow, z = flat tops, w = sharp ridges (all 0 = none).
    range: vec4f,
};

@group(0) @binding(0) var<uniform> p: Post;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var gbuf_tex: texture_2d<f32>;
@group(0) @binding(3) var bloom_tex: texture_2d<f32>;
@group(0) @binding(4) var bloom_smp: sampler;
@group(0) @binding(5) var lut_tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn clamp_px(c: vec2i) -> vec2i {
    return clamp(c, vec2i(0), vec2i(i32(p.info.y) - 1, i32(p.info.z) - 1));
}

// Linear view-space depth in metres, rebuilt from the 16 bits split across the two targets.
fn depth_from_alpha(hi_a: f32, lo_a: f32) -> f32 {
    let hi = round(hi_a * 255.0);
    let lo = round(lo_a * 255.0);
    return (hi * 256.0 + lo) / 65535.0 * p.outline.z;
}

fn depth_at(c: vec2i) -> f32 {
    let q = clamp_px(c);
    return depth_from_alpha(textureLoad(color_tex, q, 0).a, textureLoad(gbuf_tex, q, 0).a);
}

fn normal_at(c: vec2i) -> vec3f {
    let raw = textureLoad(gbuf_tex, clamp_px(c), 0).rgb * 2.0 - 1.0;
    return raw / max(length(raw), 1e-4);
}

fn bayer(c: vec2i, size: f32) -> f32 {
    let x = u32(c.x);
    let y = u32(c.y);
    if (size > 6.0) {
        let a = (x ^ y) & 7u;
        let b = y & 7u;
        let v = ((a & 1u) << 5u) | ((b & 1u) << 4u) | ((a & 2u) << 2u) | ((b & 2u) << 1u) | ((a & 4u) >> 1u) | ((b & 4u) >> 2u);
        return (f32(v) + 0.5) / 64.0;
    }
    let a = (x ^ y) & 3u;
    let b = y & 3u;
    let v = ((a & 1u) << 3u) | ((b & 1u) << 2u) | (a & 2u) | ((b & 2u) >> 1u);
    return (f32(v) + 0.5) / 16.0;
}

fn hash2(c: vec2i) -> f32 {
    var h = (u32(c.x) * 0x8da6b343u) ^ (u32(c.y) * 0xd8163841u);
    h = (h ^ (h >> 13u)) * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

fn vnoise2(pos: vec2f) -> f32 {
    let i = vec2i(floor(pos));
    let f = fract(pos);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2i(1, 0));
    let c = hash2(i + vec2i(0, 1));
    let d = hash2(i + vec2i(1, 1));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm_cloud(pos: vec2f) -> f32 {
    var v = 0.0;
    var amp = 0.56;
    var q = pos;
    for (var k = 0; k < 3; k++) {
        v += vnoise2(q) * amp;
        q = q * 2.08 + vec2f(13.7, -7.3);
        amp *= 0.46;
    }
    return v;
}

// Ridge height (as the sine of its elevation) of one far range layer `k` at azimuth `a` seen from the camera.
// Layers sit at fixed distances, so as the car moves they slide past each other (parallax).
fn ridge(k: i32, a: f32) -> f32 {
    let dist = array<f32, 3>(26000.0, 12000.0, 5200.0)[k];
    let cam = p.camera_pos.xy;
    // The world point in this direction on the layer's circle, as the camera's offset moves it.
    let at = vec2f(cos(a), sin(a)) * dist + cam;
    let q = at / array<f32, 3>(9000.0, 4600.0, 2100.0)[k] + vec2f(f32(k) * 31.7, f32(k) * -17.3);
    var h = 0.0;
    var amp = 0.55;
    var f = q;
    for (var o = 0; o < 5; o++) {
        let n = vnoise2(f);
        // Sharp ridges fold the big shapes into crests; the fine octaves stay soft so peaks don't turn to needles.
        let r = 1.0 - abs(2.0 * n - 1.0);
        let sharp = select(0.0, p.range.w, o < 2);
        h += mix(n, r * r, sharp) * amp;
        f = f * 2.1 + vec2f(5.1, 9.7);
        amp *= 0.42;
    }
    // Flat tops: mesas cut off flat with steep sides.
    let mesa = smoothstep(0.44, 0.5, h) * 0.66;
    h = mix(h, mesa, p.range.z);
    let scale = array<f32, 3>(1.0, 0.7, 0.45)[k];
    // Normalised so the tallest peaks reach about `range.x`; every layer keeps a foot below the horizon.
    return max((h - 0.2) / 0.45, 0.0) * p.range.x * scale - 0.01;
}

// The far ranges in this direction: colour and cover (0 = sky). Far layers are paler (haze), near ones darker;
// snow on the high parts catches the moon (or sun) on the faces towards it, with a bright rim along the crest.
fn far_range(dir: vec3f) -> vec4f {
    if (p.range.x <= 0.0 || dir.z > p.range.x * 1.8 + 0.02 || dir.z < -0.05) {
        return vec4f(0.0);
    }
    let a = atan2(dir.y, dir.x);
    let night = p.sky_horizon.w;
    let light_az = atan2(p.sun_dir.y, p.sun_dir.x);
    let light_up = clamp(p.sun_dir.z * 4.0 + 0.6, 0.0, 1.0) * p.sun_dir.w;
    for (var k = 2; k >= 0; k--) {
        let h = ridge(k, a);
        if (dir.z < h) {
            // Slope along the ridge, and whether it faces the light.
            let e = 0.004;
            let slope = (ridge(k, a + e) - ridge(k, a - e)) / (2.0 * e);
            let side = sin(light_az - a);
            // Low-poly faces: the side towards the light lit, the other in shade, a soft step between.
            let lit = smoothstep(-0.05, 0.05, -slope * side) * light_up;
            let depth = f32(2 - k) / 2.0; // 0 near .. 1 far
            let rock_night = mix(vec3f(0.018, 0.022, 0.045), vec3f(0.06, 0.07, 0.12), depth);
            let rock_day = mix(vec3f(0.20, 0.23, 0.26), vec3f(0.42, 0.48, 0.58), depth);
            var col = mix(rock_day, rock_night, night);
            col += mix(p.sun_color.rgb * 0.16, vec3f(0.025, 0.03, 0.05), night) * lit;
            // Snow above the snowline (a share of the layer's height), banded so it reads as pixel art.
            let top = p.range.x * array<f32, 3>(1.0, 0.7, 0.45)[k];
            let snowline = mix(0.75, 0.5, p.range.y) * top;
            let snow = p.range.y * step(snowline + 0.006 * vnoise2(vec2f(a * 400.0, f32(k))), dir.z);
            let snow_lit = floor((0.2 + 0.8 * lit) * 3.0 + 0.5) / 3.0;
            let snow_col = mix(vec3f(0.80, 0.84, 0.90), vec3f(0.12, 0.15, 0.25), night)
                + mix(p.sun_color.rgb * 0.25, vec3f(0.42, 0.48, 0.6), night) * snow_lit;
            col = mix(col, snow_col * mix(1.0, 0.82, depth), snow * mix(0.55, 1.0, snow_lit));
            // Moonlit rim along the crest on the faces towards the light.
            let rim = smoothstep(0.004, 0.0, h - dir.z) * (0.3 + 0.7 * lit);
            col += mix(p.sun_color.rgb * 0.18, vec3f(0.22, 0.28, 0.40), night) * rim;
            // Haze: far layers and the feet of every layer fade into the horizon colour.
            let haze = clamp(depth * 0.55 + exp(-(dir.z + 0.02) * 60.0) * 0.6, 0.0, 0.85);
            col = mix(col, p.sky_horizon.rgb, haze);
            return vec4f(col, 1.0);
        }
    }
    return vec4f(0.0);
}

fn sky(frag: vec2f) -> vec3f {
    // Sleek dark studio backdrop with soft rim spotlight & vignette in showroom mode.
    if (p.sun_color.w > 0.5) {
        let uv = frag / vec2f(p.info.y, p.info.z);
        let radial = length((uv - vec2f(0.5, 0.48)) * vec2f(1.25, 1.0));
        let spot = exp(-radial * radial * 2.4);
        let base = mix(vec3f(0.05, 0.065, 0.095), vec3f(0.11, 0.145, 0.21), smoothstep(1.0, 0.12, uv.y));
        let studio = base + vec3f(0.09, 0.125, 0.18) * spot;
        return studio * (1.0 - 0.30 * smoothstep(0.45, 1.15, radial));
    }

    let ndc = vec2f(frag.x / p.info.y * 2.0 - 1.0, 1.0 - frag.y / p.info.z * 2.0);
    let w = p.inv_view_proj * vec4f(ndc, 1.0, 1.0);
    let dir = normalize(w.xyz / w.w - p.camera_pos.xyz);
    let elev = max(dir.z, 0.0);
    let night = p.sky_horizon.w;

    // Sky dome gradient + warm luminous horizon haze band.
    var c = mix(p.sky_horizon.rgb, p.sky_top.rgb, smoothstep(0.0, 0.50, elev));
    let haze = exp(-elev * 13.0) * (1.0 - night * 0.65);
    c = mix(c, mix(p.sky_horizon.rgb, p.sun_color.rgb, 0.24), haze * 0.38);

    // A city's sodium and neon light thrown up into the haze: an orange band low over the horizon.
    let glow = p.bloom_info.w * night;
    if (glow > 0.0) {
        let band = exp(-max(dir.z + 0.02, 0.0) * 6.0);
        c = mix(c, vec3f(0.62, 0.34, 0.2), clamp(band * glow * 0.8, 0.0, 0.75));
    }

    // Warm atmospheric solar halo / Mie scatter + crisp sun or moon disc.
    let s = dot(dir, p.sun_dir.xyz);
    let halo_wide = pow(max(s, 0.0), 5.0) * 0.26 * p.sun_dir.w * (1.0 - night * 0.78);
    let halo_tight = pow(max(s, 0.0), 42.0) * 0.44 * p.sun_dir.w * (1.0 - night * 0.55);
    c += p.sun_color.rgb * (halo_wide + halo_tight);

    // At night a soft glow round the moon, as it lights the haze.
    c += p.sun_color.rgb * pow(max(s, 0.0), 260.0) * 0.32 * night * p.sun_dir.w;
    let disc_r = select(0.9960, 0.9974, night > 0.5);
    let disc_m = smoothstep(disc_r, disc_r + 0.0014, s) * p.sun_dir.w;
    if (night > 0.5 && disc_m > 0.01) {
        // Crisp lit moon with subtle surface shading.
        // Maria and craters: darker patches at two scales.
        let m_tex = 0.8 + 0.12 * vnoise2(dir.xy * 90.0) + 0.1 * vnoise2(dir.xy * 260.0);
        c = mix(c, p.sun_color.rgb * m_tex * 1.12, disc_m);
    } else {
        c = mix(c, p.sun_color.rgb * 1.06, disc_m);
    }

    // Stars: fixed scatter over the sky dome (occluded naturally by clouds below).
    let stars = p.info.w;
    if (stars > 0.0 && dir.z > 0.03) {
        let q = floor(dir * 220.0);
        let h = fract(sin(dot(q, vec3f(12.9898, 78.233, 37.719))) * 43758.5453);
        if (h > 0.9962) {
            let phase = p.camera_pos.w * (1.4 + 2.0 * fract(h * 131.0)) + h * 62.8;
            let twinkle = 0.62 + 0.38 * (0.5 + 0.5 * sin(phase));
            let star_col = mix(vec3f(0.86, 0.92, 1.0), vec3f(1.0, 0.94, 0.84), fract(h * 419.0));
            c = mix(c, star_col, stars * twinkle * smoothstep(0.03, 0.24, dir.z));
        }
    }

    // Layered chunky stylized pixel clouds, drifting slowly with time_s.
    let cover = p.sky_top.w;
    if (cover > 0.02 && dir.z > 0.015) {
        let proj = dir.xy / (dir.z + 0.14);
        let drift = vec2f(p.camera_pos.w * 0.014, p.camera_pos.w * 0.005);
        let p1 = proj * 0.95 + drift;
        let p2 = proj * 2.15 + drift * 1.65 + vec2f(17.3, -9.1);
        let raw = fbm_cloud(p1) * 0.66 + fbm_cloud(p2) * 0.34;
        let thresh = mix(0.55, 0.23, clamp(cover, 0.0, 1.0));
        let density = smoothstep(thresh, thresh + 0.16, raw);
        if (density > 0.01) {
            // Sample towards the sun for warm sunlit cloud tops vs cool shaded undersides.
            let sun_step = p.sun_dir.xy * 0.18;
            let n_sun = fbm_cloud(p1 + sun_step) * 0.66 + fbm_cloud(p2 + sun_step * 1.7) * 0.34;
            let sun_lit = clamp(0.56 + (raw - n_sun) * 4.2 + pow(max(s, 0.0), 3.0) * 0.35, 0.0, 1.0);
            let lit_band = floor(sun_lit * 2.5 + 0.5) / 2.5;
            let day_top = mix(vec3f(1.0, 0.98, 0.94), p.sun_color.rgb, 0.40);
            let day_bot = mix(p.sky_top.rgb * 0.68 + vec3f(0.18, 0.22, 0.30), p.sky_horizon.rgb * 0.76, 0.38);
            // Keep night clouds cool navy-slate (G >= R) so palette quantization never drifts into violet.
            let h_lum = dot(p.sky_horizon.rgb, vec3f(0.299, 0.587, 0.114));
            let t_lum = dot(p.sky_top.rgb, vec3f(0.299, 0.587, 0.114));
            let night_top = vec3f(0.08, 0.12, 0.20) + vec3f(0.32, 0.46, 0.68) * h_lum;
            let night_bot = vec3f(0.035, 0.055, 0.10) + vec3f(0.28, 0.40, 0.60) * t_lum;
            let c_top = mix(day_top, night_top, night);
            let c_bot = mix(day_bot, night_bot, night);
            let overcast_dim = 1.0 - smoothstep(0.65, 0.95, cover) * 0.24;
            let cloud_col = mix(c_bot, c_top, lit_band) * overcast_dim;
            let horizon_fade = smoothstep(0.015, 0.11, dir.z);
            c = mix(c, cloud_col, density * horizon_fade * mix(0.90, 0.96, cover));
        }
    }

    // The far ranges stand in front of the sky, the stars and the clouds.
    let range = far_range(dir);
    c = mix(c, range.rgb, range.a);

    return clamp(c, vec3f(0.0), vec3f(1.0));
}

// The lit scene at a pixel: the sky where nothing was drawn.
fn scene_at(c: vec2i) -> vec3f {
    let q = clamp_px(c);
    if (depth_at(q) >= p.outline.z * 0.999) {
        return sky(vec2f(q) + 0.5);
    }
    return textureLoad(color_tex, q, 0).rgb;
}

// Where a point `d` m along this pixel's ray was on screen last frame, as a move in low-res pixels.
fn screen_motion(frag: vec2f, d: f32) -> vec2f {
    let size = vec2f(p.info.y, p.info.z);
    let ndc = vec2f(frag.x / size.x * 2.0 - 1.0, 1.0 - frag.y / size.y * 2.0);
    let w = p.inv_view_proj * vec4f(ndc, 1.0, 1.0);
    let dir = normalize(w.xyz / w.w - p.camera_pos.xyz);
    let mid = p.inv_view_proj * vec4f(0.0, 0.0, 1.0, 1.0);
    let ahead = normalize(mid.xyz / mid.w - p.camera_pos.xyz);
    let world = p.camera_pos.xyz + dir * (d / max(dot(dir, ahead), 0.1));
    let prev = p.prev_view_proj * vec4f(world, 1.0);
    if (prev.w <= 0.0) {
        return vec2f(0.0);
    }
    let was = vec2f((prev.x / prev.w * 0.5 + 0.5) * size.x, (0.5 - prev.y / prev.w * 0.5) * size.y);
    return frag - was;
}

// (Explicit-level samples: these run in per-pixel branches, where implicit-derivative samples are invalid WGSL
// and strict compilers such as Safari's reject the whole shader.)
// Wet tarmac mirrors the lights above it as long vertical streaks: gather the glow straight up the screen.
fn wet_streak(uv: vec2f) -> vec3f {
    let dy = 3.0 / p.info.z;
    var sum = vec3f(0.0);
    for (var k = 1; k <= 16; k++) {
        let f = f32(k);
        let w = 1.0 - f / 17.0;
        sum += textureSampleLevel(bloom_tex, bloom_smp, uv - vec2f(0.0, f * dy), 0.0).rgb * w;
    }
    return sum * 0.4;
}

// Check whether pixel `q` (in bounds) ends the flat road: non-horizontal surface or sky.
// Loads `gbuf_tex` once and checks the normal before loading `color_tex` so vertical geometry
// and cleared sky pixels (whose gbuf clears to 0, decoding to raw.z = -1) exit early.
fn is_mirror_hit(q: vec2i, far_thresh: f32) -> bool {
    let gbuf = textureLoad(gbuf_tex, q, 0);
    let raw = gbuf.rgb * 2.0 - 1.0;
    if (raw.z < 0.6 * max(length(raw), 1e-4)) {
        return true;
    }
    return depth_from_alpha(textureLoad(color_tex, q, 0).a, gbuf.a) >= far_thresh;
}

// Wet tarmac as a mirror: march up the screen to where the road ends behind this pixel (the foot of a wall, a
// car or the horizon) and take the colour as far above that foot as this pixel is below it, which is where a
// flat mirror would show it. Rain ripples the reflection sideways. Returns the colour and how much to show it.
fn wet_mirror(pc: vec2i, d: f32) -> vec4f {
    let far_thresh = p.outline.z * 0.999;
    var foot = 0;
    for (var s = 2; s <= 40; s += 2) {
        let q = pc - vec2i(0, s);
        if (q.y < 0) {
            let prev = pc - vec2i(0, s - 1);
            if (prev.y >= 0 && is_mirror_hit(prev, far_thresh)) {
                foot = s - 1;
            }
            break;
        }
        if (is_mirror_hit(q, far_thresh)) {
            let prev = pc - vec2i(0, s - 1);
            if (prev.y >= 0 && is_mirror_hit(prev, far_thresh)) {
                foot = s - 1;
            } else {
                foot = s;
            }
            break;
        }
    }
    if (foot == 0) {
        return vec4f(0.0);
    }
    let rain = p.bloom_info.z;
    let wobble = sin(f32(pc.y) * 1.7 + p.camera_pos.w * 9.0) + 0.5 * sin(f32(pc.y) * 3.1 - p.camera_pos.w * 13.0);
    let src = clamp_px(vec2i(pc.x + i32(round(wobble * (0.6 + 1.6 * rain))), pc.y - 2 * foot));
    let src_col = textureLoad(color_tex, src, 0);
    var col = src_col.rgb;
    if (depth_from_alpha(src_col.a, textureLoad(gbuf_tex, src, 0).a) >= far_thresh) {
        col = sky(vec2f(src) + 0.5);
    }
    // Strongest just below the foot, fading with the distance down from it and close to the camera.
    let fade = (1.0 - f32(foot) / 41.0) * smoothstep(2.0, 12.0, d);
    return vec4f(col, fade);
}

// Light trails: lights smear back along the way the camera has moved them across the screen.
fn light_trail(frag: vec2f, d: f32, uv: vec2f) -> vec3f {
    var v = screen_motion(frag, min(d, 25.0)) * 1.6;
    let len = length(v);
    if (len < 1.0) {
        return vec3f(0.0);
    }
    v = v * min(1.0, 16.0 / len);
    let size = vec2f(p.info.y, p.info.z);
    var sum = vec3f(0.0);
    for (var k = 1; k <= 6; k++) {
        let t = f32(k) / 6.0;
        sum += textureSampleLevel(bloom_tex, bloom_smp, uv + v * t / size, 0.0).rgb * (1.1 - t);
    }
    return sum * 0.22;
}

// Motion blur: where this pixel was on screen last frame, if the world held still and only the camera moved.
// Things at the focus distance (the car the camera follows) stay sharp: they moved with the camera.
fn motion_blur(pc: vec2i, frag: vec2f, d: f32, c: vec3f) -> vec3f {
    let size = vec2f(p.info.y, p.info.z);
    let ndc = vec2f(frag.x / size.x * 2.0 - 1.0, 1.0 - frag.y / size.y * 2.0);
    // Depth is view-space z: step along this pixel's ray until it is that far in front of the camera.
    let w = p.inv_view_proj * vec4f(ndc, 1.0, 1.0);
    let dir = normalize(w.xyz / w.w - p.camera_pos.xyz);
    let mid = p.inv_view_proj * vec4f(0.0, 0.0, 1.0, 1.0);
    let ahead = normalize(mid.xyz / mid.w - p.camera_pos.xyz);
    let world = p.camera_pos.xyz + dir * (min(d, p.outline.z * 0.98) / max(dot(dir, ahead), 0.1));
    let prev = p.prev_view_proj * vec4f(world, 1.0);
    if (prev.w <= 0.0) {
        return c;
    }
    let was = vec2f((prev.x / prev.w * 0.5 + 0.5) * size.x, (0.5 - prev.y / prev.w * 0.5) * size.y);
    let near_focus = smoothstep(p.film.y * 1.15, p.film.y * 1.9, d);
    var v = (frag - was) * p.film.w * near_focus;
    let len = length(v);
    if (len < 0.6) {
        return c;
    }
    v = v * min(1.0, 7.0 / len);
    var sum = c;
    for (var i = 1; i <= 5; i++) {
        sum += scene_at(pc - vec2i(round(v * f32(i) / 5.0)));
    }
    return sum / 6.0;
}

// Depth of field: a small disc blur that grows away from the focus distance (far more than near). Taps much
// nearer than this pixel are left out, so a sharp car doesn't bleed into the blurred land behind it.
fn depth_of_field(pc: vec2i, d: f32, c: vec3f) -> vec3f {
    let f = p.film.y;
    let coc = p.film.z * clamp(max((d - f) / (f * 3.0), (f * 0.5 - d) / (f * 0.5)), 0.0, 1.0);
    if (coc < 0.15) {
        return c;
    }
    let r = 2.0 * coc;
    var sum = c;
    var n = 1.0;
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.785398;
        let q = pc + vec2i(round(vec2f(cos(a), sin(a)) * r));
        if (depth_at(q) > d * 0.6) {
            sum += scene_at(q);
            n += 1.0;
        }
    }
    return sum / n;
}

// Lens flare from the sun: a soft glow round it and a few rings strung along the line through the centre.
fn flare(frag: vec2f) -> vec3f {
    let size = vec2f(p.info.y, p.info.z);
    let sun = p.sun_px.xy;
    let on = vec2i(round(sun));
    // Hidden when the sun is off screen or behind something.
    if (p.sun_px.w < 0.5 || any(on < vec2i(0)) || any(on >= vec2i(size)) || depth_at(on) < p.outline.z * 0.999) {
        return vec3f(0.0);
    }
    let unit = size.y;
    let edge = 1.0 - smoothstep(0.35, 0.5, max(abs(sun.x / size.x - 0.5), abs(sun.y / size.y - 0.5)));
    var glow = p.sun_color.rgb * 0.35 * exp(-length(frag - sun) / (unit * 0.12));
    let centre = size * 0.5;
    let ghosts = array<vec4f, 4>(
        vec4f(0.55, 0.030, 1.0, 0.75),
        vec4f(-0.25, 0.055, 0.7, 1.0),
        vec4f(-0.70, 0.020, 1.0, 0.55),
        vec4f(-1.05, 0.085, 0.55, 0.9),
    );
    for (var i = 0; i < 4; i++) {
        let g = ghosts[i];
        let at = centre + (sun - centre) * g.x;
        let r = length(frag - at) / unit;
        let disc = 1.0 - smoothstep(g.y * 0.8, g.y, r);
        glow += vec3f(g.z, 0.85, g.w) * p.sun_color.rgb * disc * 0.12;
    }
    return glow * edge * p.film.x;
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let pc = vec2i(frag.xy);
    let far = p.outline.z;
    let center_col = textureLoad(color_tex, pc, 0);
    let center_gbuf = textureLoad(gbuf_tex, pc, 0);
    let dc_raw = depth_from_alpha(center_col.a, center_gbuf.a);
    var c = center_col.rgb;
    let is_sky = dc_raw >= far * 0.999;
    if (is_sky) {
        c = sky(frag.xy);
    }
    let nc_raw = center_gbuf.rgb * 2.0 - 1.0;
    let nc = nc_raw / max(length(nc_raw), 1e-4);

    // Outlines: silhouettes from view-space inverse-depth kinks (mathematically flat on grazing
    // asphalt) and distance-attenuated normal creases, tinted toward deep cool-indigo ink.
    let thickness = i32(p.outline.x);
    if (thickness > 0 && !is_sky) {
        let dc = max(dc_raw, 1e-4);
        let ic = 1.0 / dc;
        let crease_fade = 1.0 - smoothstep(22.0, 90.0, dc);
        var edge = 0.0;
        for (var t = 1; t <= thickness; t++) {
            var offs = array<vec2i, 2>(vec2i(t, 0), vec2i(0, t));
            for (var k = 0; k < 2; k++) {
                let o = offs[k];
                let da = max(depth_at(pc + o), 1e-4);
                let db = max(depth_at(pc - o), 1e-4);
                let kink = abs(1.0 / da + 1.0 / db - 2.0 * ic) / ic;
                if (kink > 0.26 && dc < max(da, db) - 0.05) {
                    edge = 1.0;
                }
                if (t == 1 && crease_fade > 0.01 && dot(nc, normal_at(pc + o)) < 0.42 && abs(da - dc) < dc * 0.08) {
                    edge = max(edge, 0.56 * crease_fade);
                }
            }
        }
        // Fade outlines smoothly into distance fog (skip fog fade in showroom).
        let fog_fade = select(exp(-2.0 * p.outline.w * dc), 1.0, p.sun_color.w > 0.5);
        edge *= fog_fade;
        let ink_tint = mix(vec3f(0.08, 0.11, 0.22), p.sky_top.rgb * 0.26, 0.40);
        let ink = min(c * 0.24, c * 0.15 + ink_tint * 0.34);
        c = mix(c, ink, edge * p.outline.y);
    }

    // Subtle additive emissive bloom (brake lights, headlights, sun disc & clearcoat glints),
    // blended before colour grade and palette quantization.
    let uv = frag.xy / vec2f(p.info.y, p.info.z);
    let bloom = textureSample(bloom_tex, bloom_smp, uv).rgb;
    c = clamp(c + bloom * p.bloom_info.x, vec3f(0.0), vec3f(1.0));

    // Night look: wet streaks under the lights and light trails at speed, added like the bloom.
    if (p.night.x > 0.0 && !is_sky && nc.z > 0.8) {
        let wet = p.bloom_info.y;
        if (wet > 0.0 && dc_raw > 2.0) {
            // Only grey surfaces (tarmac, paving) mirror; grass and sand keep their colour.
            let grey = 1.0 - clamp((max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b))) * 8.0, 0.0, 1.0);
            if (grey > 0.001) {
                let m = wet_mirror(pc, dc_raw);
                c = mix(c, max(c, m.rgb * 0.9), min(m.a * wet * p.night.x * 0.85, 0.75) * grey);
            }
        }
        c = clamp(c + wet_streak(uv) * p.night.x, vec3f(0.0), vec3f(1.0));
    }
    if (p.night.y > 0.0) {
        c = clamp(c + light_trail(frag.xy, select(dc_raw, 60.0, is_sky), uv) * p.night.y, vec3f(0.0), vec3f(1.0));
    }

    // Film look: blur, flare and grade before the palette, so they snap to its colours like everything else.
    if (p.film.w > 0.0 && !is_sky) {
        c = motion_blur(pc, frag.xy, dc_raw, c);
    }
    if (p.film.z > 0.0 && !is_sky) {
        c = depth_of_field(pc, dc_raw, c);
    }
    if (p.film.x > 0.0) {
        c += flare(frag.xy);
    }
    c = p.lift.rgb + c * (p.gain.rgb - p.lift.rgb);

    // Colour grade.
    let l = dot(c, vec3f(0.299, 0.587, 0.114));
    c = mix(vec3f(l), c, p.grade.x);
    c = clamp((c - 0.5) * p.grade.y + 0.5, vec3f(0.0), vec3f(1.0));

    // Vignette and film grain (grain changes every frame; the palette's dither turns it into pixel noise).
    if (p.night.w > 0.0) {
        let q = frag.xy / vec2f(p.info.y, p.info.z) - 0.5;
        c *= 1.0 - p.night.w * smoothstep(0.25, 0.75, length(q * vec2f(1.0, 0.8)));
    }
    if (p.night.z > 0.0) {
        let frame = i32(p.camera_pos.w * 24.0);
        let n = hash2(pc + vec2i(frame * 37, frame * 101)) - 0.5;
        c = clamp(c + n * p.night.z * 0.12, vec3f(0.0), vec3f(1.0));
    }

    // 32^3 Perceptual OKLab Palette LUT lookup with ordered Bayer dithering.
    let count = i32(p.info.x);
    if (count > 0) {
        let spread = p.grade.z * 0.58 / pow(f32(count), 1.0 / 3.0);
        let q = clamp(c + (bayer(pc, p.grade.w) - 0.5) * spread, vec3f(0.0), vec3f(1.0));
        let ri = i32(round(q.r * 31.0));
        let gi = i32(round(q.g * 31.0));
        let bi = i32(round(q.b * 31.0));
        c = textureLoad(lut_tex, vec2i(bi * 32 + ri, gi), 0).rgb;
    }
    return vec4f(c, 1.0);
}
