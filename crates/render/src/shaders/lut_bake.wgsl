// Fullscreen GPU pass that bakes the 32x32x32 perceptual OKLab palette LUT
// into a 1024x32 Rgba8Unorm texture (x = b * 32 + r, y = g).
// WebGL2-compatible: fragment shader + 4,112-byte uniform buffer only.

struct LutUniform {
    info: vec4f, // x = palette_count
    lab: array<vec4f, 128>,
    srgb: array<vec4f, 128>,
};

@group(0) @binding(0) var<uniform> u: LutUniform;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn srgb_to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4));
    return select(hi, lo, c <= vec3f(0.04045));
}

fn safe_cbrt(v: f32) -> f32 {
    return select(0.0, pow(max(v, 1e-12), 1.0 / 3.0), v > 0.0);
}

fn linear_rgb_to_oklab(c: vec3f) -> vec3f {
    let l_ = 0.41222146 * c.r + 0.53633255 * c.g + 0.051445995 * c.b;
    let m_ = 0.2119035 * c.r + 0.6806995 * c.g + 0.10739696 * c.b;
    let s_ = 0.08830246 * c.r + 0.28171885 * c.g + 0.6299787 * c.b;
    let l = safe_cbrt(l_);
    let m = safe_cbrt(m_);
    let s = safe_cbrt(s_);
    return vec3f(
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    );
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let px = vec2u(frag.xy);
    let r = px.x % 32u;
    let g = px.y;
    let b = px.x / 32u;

    let srgb = vec3f(f32(r), f32(g), f32(b)) / 31.0;
    let lab = linear_rgb_to_oklab(srgb_to_linear(srgb));

    let count = min(u32(u.info.x), 128u);
    var best_d = 1e30;
    var best_rgb = u.srgb[0].rgb;
    for (var i = 0u; i < count; i = i + 1u) {
        let d_vec = lab - u.lab[i].xyz;
        let d = dot(d_vec, d_vec);
        if (d < best_d) {
            best_d = d;
            best_rgb = u.srgb[i].rgb;
        }
    }
    return vec4f(best_rgb, 1.0);
}
