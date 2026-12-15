// Emissive bloom extract (half-res) and separable Gaussian blur passes (WebGL2 + WebGPU safe).

struct ExtractUniform {
    inv_view_proj: mat4x4f,
    camera_pos: vec4f,
    sun_dir: vec4f,    // xyz towards sun, w = disc visibility
    sun_color: vec4f,  // rgb disc color, w = showroom flag
    info: vec4f,       // x = low_w, y = low_h, z = far distance, w = 0
};

@group(0) @binding(0) var<uniform> ex: ExtractUniform;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var gbuf_tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn sample_extract(q: vec2i, dims: vec2i) -> vec3f {
    let c = clamp(q, vec2i(0), dims - vec2i(1));
    let col = textureLoad(color_tex, c, 0);
    let gb = textureLoad(gbuf_tex, c, 0);
    let hi = round(col.a * 255.0);
    let lo = round(gb.a * 255.0);
    let depth = (hi * 256.0 + lo) / 65535.0 * ex.info.z;

    if (depth >= ex.info.z * 0.999) {
        // Sky pixel: sun disc & tight solar corona bloom (disabled in showroom).
        if (ex.sun_color.w > 0.5 || ex.sun_dir.w <= 0.01) {
            return vec3f(0.0);
        }
        let frag = vec2f(f32(c.x) + 0.5, f32(c.y) + 0.5);
        let ndc = vec2f(frag.x / ex.info.x * 2.0 - 1.0, 1.0 - frag.y / ex.info.y * 2.0);
        let w = ex.inv_view_proj * vec4f(ndc, 1.0, 1.0);
        let dir = normalize(w.xyz / w.w - ex.camera_pos.xyz);
        let s = dot(dir, ex.sun_dir.xyz);
        let glare = (pow(max(s, 0.0), 42.0) * 0.45 + smoothstep(0.9945, 0.998, s) * 0.95) * ex.sun_dir.w;
        return ex.sun_color.rgb * glare;
    }

    // Half-length normal in gbuf signals an unlit emissive pixel (brake lights, headlights, gantry).
    let raw_n = gb.rgb * 2.0 - 1.0;
    let is_emissive = length(raw_n) < 0.72;
    let max_c = max(col.r, max(col.g, col.b));
    if (is_emissive && max_c > 0.42) {
        return col.rgb * smoothstep(0.40, 0.75, max_c) * 1.45;
    }

    // Subtle bloom on crisp clearcoat / wet sun glints; in HDR, anything lit past white (a headlight pool,
    // a streetlight's reflection in the wet road) glows by how far past white it is.
    let luma = dot(col.rgb, vec3f(0.299, 0.587, 0.114));
    let glint = smoothstep(0.87, 1.0, luma) * 0.50;
    return col.rgb * glint + col.rgb * max(luma - 1.0, 0.0) * 0.6;
}

@fragment
fn fs_extract(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let dims = vec2i(i32(ex.info.x), i32(ex.info.y));
    let base = vec2i(frag.xy) * 2;
    let a = sample_extract(base, dims);
    let b = sample_extract(base + vec2i(1, 0), dims);
    let c = sample_extract(base + vec2i(0, 1), dims);
    let d = sample_extract(base + vec2i(1, 1), dims);
    let avg = (a + b + c + d) * 0.25;
    let peak = max(max(a, b), max(c, d));
    // Preserve thin 1px brake lights & headlights during 2x2 downsample.
    // Clamped well above white (HDR) so one stray hot pixel can't flood the glow.
    let out_c = clamp(mix(avg, peak, 0.65), vec3f(0.0), vec3f(24.0));
    return vec4f(out_c, 1.0);
}

struct BlurUniform {
    dir: vec4f, // xy = step in UV space (1/w, 0) or (0, 1/h), zw = bloom_dims
};

@group(0) @binding(3) var<uniform> bl: BlurUniform;
@group(0) @binding(4) var src_tex: texture_2d<f32>;
@group(0) @binding(5) var src_smp: sampler;

@fragment
fn fs_blur(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let uv = frag.xy / bl.dir.zw;
    let step = bl.dir.xy;
    var acc = textureSample(src_tex, src_smp, uv).rgb * 0.227027;
    acc += textureSample(src_tex, src_smp, uv + step * 1.384615).rgb * 0.316216;
    acc += textureSample(src_tex, src_smp, uv - step * 1.384615).rgb * 0.316216;
    acc += textureSample(src_tex, src_smp, uv + step * 3.230769).rgb * 0.070270;
    acc += textureSample(src_tex, src_smp, uv - step * 3.230769).rgb * 0.070270;
    return vec4f(max(acc, vec3f(0.0)), 1.0);
}
