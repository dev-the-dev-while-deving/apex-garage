// Pass 2: the pixel finishing pass, at low resolution. Sky, outlines, colour grade, then palette snapping
// with ordered dithering.

struct Post {
    inv_view_proj: mat4x4f,
    camera_pos: vec4f,
    sky_top: vec4f,
    sky_horizon: vec4f,
    sun_dir: vec4f,
    sun_color: vec4f,
    outline: vec4f, // x = thickness (px), y = strength, z = far distance, w = fog density
    grade: vec4f,   // x = saturation, y = contrast, z = dither, w = dither size
    info: vec4f,    // x = palette count, y = low-res width, z = low-res height
    palette: array<vec4f, 64>,
};
@group(0) @binding(0) var<uniform> p: Post;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var gbuf_tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn clamp_px(c: vec2i) -> vec2i {
    return clamp(c, vec2i(0), vec2i(i32(p.info.y) - 1, i32(p.info.z) - 1));
}

// Linear depth in metres, rebuilt from the 16 bits split across the two targets.
fn depth_at(c: vec2i) -> f32 {
    let q = clamp_px(c);
    let hi = round(textureLoad(color_tex, q, 0).a * 255.0);
    let lo = round(textureLoad(gbuf_tex, q, 0).a * 255.0);
    return (hi * 256.0 + lo) / 65535.0 * p.outline.z;
}

fn normal_at(c: vec2i) -> vec3f {
    return normalize(textureLoad(gbuf_tex, clamp_px(c), 0).rgb * 2.0 - 1.0);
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

fn sky(frag: vec2f) -> vec3f {
    let ndc = vec2f(frag.x / p.info.y * 2.0 - 1.0, 1.0 - frag.y / p.info.z * 2.0);
    let w = p.inv_view_proj * vec4f(ndc, 1.0, 1.0);
    let dir = normalize(w.xyz / w.w - p.camera_pos.xyz);
    var c = mix(p.sky_horizon.rgb, p.sky_top.rgb, smoothstep(0.0, 0.45, dir.z));
    let s = dot(dir, p.sun_dir.xyz);
    c = mix(c, p.sun_color.rgb, smoothstep(0.9965, 0.998, s) * p.sun_dir.w);
    // Stars: a fixed scatter over the sky dome (cells of direction, so they stay put as the camera turns).
    let stars = p.info.w;
    if (stars > 0.0 && dir.z > 0.03) {
        let q = floor(dir * 220.0);
        let h = fract(sin(dot(q, vec3f(12.9898, 78.233, 37.719))) * 43758.5453);
        if (h > 0.9965) {
            let twinkle = 0.6 + 0.4 * fract(h * 7919.0);
            c = mix(c, vec3f(0.92, 0.94, 1.0), stars * twinkle * smoothstep(0.03, 0.25, dir.z));
        }
    }
    return c;
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let pc = vec2i(frag.xy);
    let far = p.outline.z;
    let dc = depth_at(pc);
    var c = textureLoad(color_tex, pc, 0).rgb;
    let is_sky = dc >= far * 0.999;
    if (is_sky) {
        c = sky(frag.xy);
    }

    // Outlines: silhouettes where depth jumps (a kink in inverse depth, which is flat across any plane, so
    // ground seen at a grazing angle stays clean) and creases where the surface normal turns sharply.
    let thickness = i32(p.outline.x);
    if (thickness > 0 && !is_sky) {
        let nc = normal_at(pc);
        let ic = 1.0 / dc;
        var edge = 0.0;
        for (var t = 1; t <= thickness; t++) {
            var offs = array<vec2i, 2>(vec2i(t, 0), vec2i(0, t));
            for (var k = 0; k < 2; k++) {
                let o = offs[k];
                let da = depth_at(pc + o);
                let db = depth_at(pc - o);
                let kink = abs(1.0 / da + 1.0 / db - 2.0 * ic) / ic;
                if (kink > 0.25 && dc < max(da, db) - 0.05) {
                    edge = 1.0;
                }
                if (t == 1 && dot(nc, normal_at(pc + o)) < 0.45 && abs(da - dc) < dc * 0.1) {
                    edge = max(edge, 0.6);
                }
            }
        }
        // Outlines fade into the fog with the surface they belong to.
        edge *= exp(-2.0 * p.outline.w * dc);
        c = mix(c, c * 0.18, edge * p.outline.y);
    }

    // Colour grade.
    let l = dot(c, vec3f(0.299, 0.587, 0.114));
    c = mix(vec3f(l), c, p.grade.x);
    c = clamp((c - 0.5) * p.grade.y + 0.5, vec3f(0.0), vec3f(1.0));

    // Palette with ordered dithering.
    let count = i32(p.info.x);
    if (count > 0) {
        let spread = p.grade.z * 0.6 / pow(f32(count), 1.0 / 3.0);
        let q = c + (bayer(pc, p.grade.w) - 0.5) * spread;
        var best = p.palette[0].rgb;
        var best_d = 1e9;
        for (var i = 0; i < count; i++) {
            let e = q - p.palette[i].rgb;
            let d = dot(e * e, vec3f(0.3, 0.59, 0.11));
            if (d < best_d) {
                best_d = d;
                best = p.palette[i].rgb;
            }
        }
        c = best;
    }
    return vec4f(c, 1.0);
}
