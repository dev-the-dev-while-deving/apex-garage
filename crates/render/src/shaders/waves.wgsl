// Waves on open water round the car: a heightfield of 128 x 128 cells half a metre across (64 m square) that
// follows the car, stepped with the wave equation each frame. What disturbs it (wheels and body ploughing
// through) pushes the surface down; the ripples run out from there, cross, and fade.
// Each texel: r = height now (m), g = height a step ago.

struct Wave {
    // xy: how many cells the square moved since the last step (read from there, so waves stay put in the world),
    // z: (c dt / dx)^2, the wave equation's Courant number squared, w: damping per step.
    step: vec4f,
    // x: number of sources, y: cells across, z: cells of soft edge that soak waves up instead of bouncing them.
    info: vec4f,
    // Sources: xy cell, z radius in cells, w how far it pushes the surface down this step, m.
    src: array<vec4f, 8>,
};

@group(0) @binding(0) var<uniform> u: Wave;
@group(0) @binding(1) var prev: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn at(q: vec2i) -> vec2f {
    let n = i32(u.info.y);
    if (any(q < vec2i(0)) || any(q >= vec2i(n))) {
        return vec2f(0.0);
    }
    return textureLoad(prev, q, 0).rg;
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let p = vec2i(frag.xy);
    let q = p + vec2i(u.step.xy);
    let c = at(q);
    let lap = at(q + vec2i(1, 0)).r + at(q - vec2i(1, 0)).r + at(q + vec2i(0, 1)).r + at(q - vec2i(0, 1)).r - 4.0 * c.r;
    var h = (2.0 * c.r - c.g + u.step.z * lap) * u.step.w;
    let pf = vec2f(p) + 0.5;
    for (var k = 0; k < i32(u.info.x); k++) {
        let s = u.src[k];
        let d = length(pf - s.xy) / max(s.z, 0.5);
        h -= s.w * exp(-d * d);
    }
    // A soft edge that soaks the waves up, so the square's border never shows as a wall they bounce off.
    let n = u.info.y;
    let edge = min(min(pf.x, n - pf.x), min(pf.y, n - pf.y));
    let soak = smoothstep(0.0, u.info.z, edge);
    h *= mix(0.9, 1.0, soak);
    // Never more than half a metre either way, whatever piles up.
    h = clamp(h, -0.5, 0.5);
    return vec4f(h, c.r * mix(0.9, 1.0, soak), 0.0, 1.0);
}
