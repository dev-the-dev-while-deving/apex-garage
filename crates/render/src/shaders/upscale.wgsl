// Pass 3: blow the low-resolution image up to the screen with crisp, square pixels.

struct Up {
    info: vec4f, // x = pixel size, y = 1 if the target stores linear colour (an sRGB format),
               // zw = stable-pixel shift in low-res pixels (the image has a 1-pixel border when x > 1)
    hdr: vec4f,  // x = HDR display headroom: how far past paper white the brightest lights go (0 = SDR)
};
@group(0) @binding(0) var<uniform> u: Up;
@group(0) @binding(1) var img: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3f(2.4));
    return select(hi, lo, c <= vec3f(0.04045));
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let dims = vec2i(textureDimensions(img));
    let border = select(0.0, 1.0, u.info.x > 1.5);
    let p = frag.xy / u.info.x + vec2f(border) - u.info.zw;
    let c = clamp(vec2i(floor(p)), vec2i(0), dims - 1);
    let texel = textureLoad(img, c, 0);
    var col = texel.rgb;
    if (u.info.y > 0.5) {
        col = to_linear(col);
    }
    // HDR display: the pixel pass stored in alpha how far past white the light here was; push it past paper
    // white by that much (an extended-range canvas shows values above 1 brighter, an SDR one never gets here).
    col *= 1.0 + texel.a * u.hdr.x;
    return vec4f(col, 1.0);
}
