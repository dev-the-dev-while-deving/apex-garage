// Pass 1: the 3D world at low resolution. Writes colour (lit, stepped, fogged) and a small G-buffer
// (normal, plus linear depth split across the two targets' alpha channels) for the pixel pass.

struct Globals {
    view_proj: mat4x4f,
    camera_pos: vec4f, // xyz, w = far distance
    sun_dir: vec4f,    // xyz towards the sun, w = light steps (0 = smooth)
    sun_color: vec4f,  // rgb, w = ambient
    fog: vec4f,        // rgb = fog colour, w = density
    lamp_pos: vec4f,   // headlights: xyz, w = strength (0 = off)
    lamp_dir: vec4f,   // xyz unit direction, w = range, m
    extra: vec4f,      // x = wetness, y = night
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
    } else if (lit_amount > 1.5) {
        // Particles (smoke, dust, spray, rain): light amount 2 + opacity. Fade by ordered dither, which keeps
        // the pixel look and needs no blending or sorting.
        let p = vec2u(i.clip.xy);
        let a = (p.x ^ p.y) & 3u;
        let b = p.y & 3u;
        let v = ((a & 1u) << 3u) | ((b & 1u) << 2u) | (a & 2u) | ((b & 2u) >> 1u);
        if ((f32(v) + 0.5) / 16.0 >= lit_amount - 2.0) {
            discard;
        }
        lit_amount = 0.6;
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
    var lit = vec3f(ambient) + (1.0 - ambient) * light * g.sun_color.rgb;
    // Headlights: a cone ahead of the player's car, fading with distance, stepped like the sun.
    if (g.lamp_pos.w > 0.0) {
        let to = i.world - g.lamp_pos.xyz;
        let d = max(length(to), 1e-3);
        let dir = to / d;
        let cone = smoothstep(0.82, 0.95, dot(dir, g.lamp_dir.xyz));
        let fall = clamp(1.0 - d / g.lamp_dir.w, 0.0, 1.0);
        // The road ahead is lit at a grazing angle: soften the facing term so it still shows.
        var spot = cone * fall * fall * pow(max(dot(n, -dir), 0.0), 0.3) * g.lamp_pos.w;
        if (steps > 0.5) {
            spot = floor(spot * steps + 0.5) / steps;
        }
        lit += spot * vec3f(1.0, 0.92, 0.74);
    }
    var c = i.color * mix(vec3f(1.0), lit, lit_amount);
    // A wet surface facing up darkens and mirrors the sky towards the horizon, with a glint of the sun.
    let wet = g.extra.x;
    if (wet > 0.0 && n.z > 0.8 && lit_amount > 0.7) {
        let view = normalize(i.world - g.camera_pos.xyz);
        let fres = pow(1.0 - max(dot(-view, n), 0.0), 5.0);
        let glint = pow(max(dot(reflect(view, n), g.sun_dir.xyz), 0.0), 80.0);
        c = c * (1.0 - 0.3 * wet) + (g.fog.rgb * fres * 0.6 + g.sun_color.rgb * glint * 0.5) * wet;
    }
    let dist = distance(i.world, g.camera_pos.xyz);
    let fog = clamp(1.0 - exp(-g.fog.w * dist), 0.0, 1.0);
    c = mix(c, g.fog.rgb, fog);
    let d16 = u32(clamp(dist / g.camera_pos.w, 0.0, 1.0) * 65535.0);
    var o: FOut;
    o.color = vec4f(clamp(c, vec3f(0.0), vec3f(1.0)), f32(d16 >> 8u) / 255.0);
    o.gbuf = vec4f(n * 0.5 + 0.5, f32(d16 & 255u) / 255.0);
    return o;
}
