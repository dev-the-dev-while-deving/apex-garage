// Pass 3: meter the scene for the auto exposure, into a 1x1 target.
// The light meter averages the log of the scene's brightness over a grid of samples (the sky left out, as it is
// drawn later), then eases last frame's reading towards it, the way an eye adapts coming out of a tunnel.
// The reading is stored as r = (log2(luminance) + 12) / 16, so an 8-bit target holds it as well as a float one;
// g = 1 marks a reading as made (a fresh target is 0 and snaps straight to the scene).

struct ExtractUniform {
    inv_view_proj: mat4x4f,
    camera_pos: vec4f,
    sun_dir: vec4f,
    sun_color: vec4f,
    info: vec4f, // x = low_w, y = low_h, z = far distance, w = seconds since the last frame (0 = snap)
};

@group(0) @binding(0) var<uniform> ex: ExtractUniform;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var gbuf_tex: texture_2d<f32>;
@group(0) @binding(3) var prev_tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let size = vec2f(ex.info.x, ex.info.y);
    var sum = 0.0;
    var n = 0.0;
    // 12 x 8 samples, centre-weighted: what is in the middle of the screen (the road ahead) counts double.
    for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 12; x++) {
            let uv = (vec2f(f32(x), f32(y)) + 0.5) / vec2f(12.0, 8.0);
            let q = vec2i(uv * size);
            let col = textureLoad(color_tex, q, 0);
            let hi = round(col.a * 255.0);
            let lo = round(textureLoad(gbuf_tex, q, 0).a * 255.0);
            if ((hi * 256.0 + lo) >= 65535.0 * 0.999) {
                continue;
            }
            // Lights count as white at most, so a few hot neon pixels don't darken the whole street.
            let lum = min(dot(col.rgb, vec3f(0.2126, 0.7152, 0.0722)), 1.0);
            let d = length((uv - 0.5) * vec2f(1.0, 0.75));
            let w = mix(2.0, 1.0, smoothstep(0.1, 0.45, d));
            sum += log2(max(lum, 1e-3)) * w;
            n += w;
        }
    }
    let prev = textureLoad(prev_tex, vec2i(0, 0), 0);
    if (n < 1.0) {
        // All sky: hold the last reading.
        return prev;
    }
    let now = clamp((sum / n + 12.0) / 16.0, 0.0, 1.0);
    let dt = ex.info.w;
    if (dt <= 0.0 || prev.g < 0.5) {
        return vec4f(now, 1.0, 0.0, 1.0);
    }
    // Eyes open up to the dark more slowly than they close down to the bright.
    let rate = select(1.1, 2.6, now > prev.r);
    return vec4f(mix(prev.r, now, 1.0 - exp(-dt * rate)), 1.0, 0.0, 1.0);
}
