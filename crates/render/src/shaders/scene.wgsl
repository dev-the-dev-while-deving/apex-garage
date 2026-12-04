// Pass 1: the 3D world at low resolution. Writes colour (lit, stepped, fogged) and a small G-buffer
// (normal, plus linear depth split across the two targets' alpha channels) for the pixel pass.

struct Globals {
    view_proj: mat4x4f,
    camera_pos: vec4f, // xyz, w = far distance
    sun_dir: vec4f,    // xyz towards the sun, w = light steps (0 = smooth)
    sun_color: vec4f,  // rgb, w = ambient
    fog: vec4f,        // rgb = fog colour, w = density
};
@group(0) @binding(0) var<uniform> g: Globals;

struct VIn {
    @location(0) pos: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) m0: vec4f,
    @location(4) m1: vec4f,
    @location(5) m2: vec4f,
    @location(6) m3: vec4f,
    @location(7) n0: vec4f,
    @location(8) n1: vec4f,
    @location(9) n2: vec4f,
    @location(10) tint: vec4f,
};

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) lit: f32,
};

@vertex
fn vs(v: VIn) -> VOut {
    let m = mat4x4f(v.m0, v.m1, v.m2, v.m3);
    let world = m * vec4f(v.pos, 1.0);
    let nm = mat3x3f(v.n0.xyz, v.n1.xyz, v.n2.xyz);
    var o: VOut;
    o.clip = g.view_proj * world;
    o.world = world.xyz;
    o.normal = nm * v.normal;
    o.color = v.color * v.tint.rgb;
    o.lit = v.tint.a;
    return o;
}

struct FOut {
    @location(0) color: vec4f,
    @location(1) gbuf: vec4f,
};

@fragment
fn fs(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    // A negative light amount marks a ghost car: drawn as a checkerboard dither, so it reads as see-through
    // in the pixel style without needing blending. Light amount for a ghost is -1 - lit.
    var lit_amount = i.lit;
    if (lit_amount < -0.5) {
        let p = vec2u(i.clip.xy);
        if (((p.x + p.y) & 1u) == 0u) {
            discard;
        }
        lit_amount = -1.0 - lit_amount;
    }
    var n = normalize(i.normal);
    if (!front) {
        n = -n;
    }
    let ndl = max(dot(n, g.sun_dir.xyz), 0.0);
    let steps = g.sun_dir.w;
    var light = ndl;
    if (steps > 0.5) {
        light = floor(ndl * steps + 0.5) / steps;
    }
    let ambient = g.sun_color.w;
    let lit = vec3f(ambient) + (1.0 - ambient) * light * g.sun_color.rgb;
    var c = i.color * mix(vec3f(1.0), lit, lit_amount);
    let dist = distance(i.world, g.camera_pos.xyz);
    let fog = clamp(1.0 - exp(-g.fog.w * dist), 0.0, 1.0);
    c = mix(c, g.fog.rgb, fog);
    let d16 = u32(clamp(dist / g.camera_pos.w, 0.0, 1.0) * 65535.0);
    var o: FOut;
    o.color = vec4f(clamp(c, vec3f(0.0), vec3f(1.0)), f32(d16 >> 8u) / 255.0);
    o.gbuf = vec4f(n * 0.5 + 0.5, f32(d16 & 255u) / 255.0);
    return o;
}
