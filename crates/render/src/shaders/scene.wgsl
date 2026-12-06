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
    extra: vec4f,      // x = wetness, y = night, z = how much of each light step's edge is dithered
    liveries: array<Livery, 16>,
};

// A car's livery (see livery.rs): pattern, number and stripe width; stripe colour; roundel colour; and where
// the car's nose, tail, half width and waist are, then the door, roundel height and radius, in the body frame.
struct Livery {
    p: vec4f,
    stripe: vec4f,
    roundel: vec4f,
    dims: vec4f,
    door: vec4f,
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
    @location(4) local: vec3f,
    @location(5) vcol: vec3f,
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
    o.local = v.pos;
    o.vcol = v.color;
    return o;
}

struct FOut {
    @location(0) color: vec4f,
    @location(1) gbuf: vec4f,
};

// Digits 0-9 in a 3x5 pixel font, 15 bits each, top row first, left column highest.
const DIGITS = array<u32, 10>(31599u, 11415u, 29671u, 29647u, 23497u, 31183u, 31215u, 29257u, 31727u, 31695u);

fn digit_on(d: u32, col: i32, row: i32) -> bool {
    if (col < 0 || col > 2 || row < 0 || row > 4) {
        return false;
    }
    let bit = 14u - u32(row * 3 + col);
    return ((DIGITS[d] >> bit) & 1u) == 1u;
}

// The livery's colour at body-frame point `q`, or the paint (`base`) where it leaves the body plain.
fn livery_color(l: Livery, q: vec3f, base: vec3f) -> vec3f {
    var c = base;
    if (l.p.w < 0.5) {
        return c;
    }
    let pattern = i32(l.p.x + 0.5);
    let w = l.p.z;
    let half = l.dims.z;
    let ay = abs(q.y);
    if (pattern == 1) {
        let gap = w * 0.5;
        if (ay > gap * 0.5 && ay < gap * 0.5 + w) { c = l.stripe.rgb; }
    } else if (pattern == 2) {
        if (ay < w * 1.4) { c = l.stripe.rgb; }
    } else if (pattern == 3) {
        if (ay > half * 0.8 && abs(q.z - l.dims.w) < w * 0.5) { c = l.stripe.rgb; }
    } else if (pattern == 4) {
        if (q.z < l.dims.w - w * 0.5) { c = l.stripe.rgb; }
    } else if (pattern == 5) {
        let mid = (l.dims.x + l.dims.y) * 0.5;
        if (abs(q.x - mid) < w * 1.5) { c = l.stripe.rgb; }
    }
    // Racing number on a disc on each door, reading the right way round from either side.
    let number = i32(l.p.y + 0.5);
    if (number >= 0 && ay > half * 0.8) {
        let side = sign(q.y);
        let u = (q.x - l.door.x) * -side;
        let v = q.z - l.door.y;
        let r = l.door.z;
        if (u * u + v * v < r * r) {
            c = l.roundel.rgb;
            let cell = r * 0.23;
            let two = number >= 10;
            let cols = select(3.0, 7.0, two);
            let cx = i32(floor((u + cols * 0.5 * cell) / cell));
            let cy = i32(floor((2.5 * cell - v) / cell));
            var on = false;
            if (two) {
                on = digit_on(u32(number / 10), cx, cy) || digit_on(u32(number % 10), cx - 4, cy);
            } else {
                on = digit_on(u32(number), cx, cy);
            }
            if (on) {
                c = vec3f(0.06, 0.06, 0.07);
            }
        }
    }
    return c;
}

/// A repeatable random number 0 to 1 for a grid cell.
fn hash2(c: vec2i) -> f32 {
    var h = (u32(c.x) * 0x8da6b343u) ^ (u32(c.y) * 0xd8163841u);
    h = (h ^ (h >> 13u)) * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

@fragment
fn fs(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    // A negative light amount marks a ghost car: drawn as a checkerboard dither, so it reads as see-through
    // in the pixel style without needing blending. Light amount for a ghost is -1 - lit.
    var lit_amount = i.lit;
    var base_color = i.color;
    // Plain lit surfaces (not cars, ghosts, particles or glows) get the ground grain below.
    let grain_ok = lit_amount > 0.5 && lit_amount < 1.5;
    if (lit_amount > 9.5) {
        // A livered body: paint panels (near-white vertex colour) take the livery; trim keeps the paint tint.
        let l = g.liveries[min(u32(lit_amount - 10.0 + 0.5), 15u)];
        if (min(i.vcol.r, min(i.vcol.g, i.vcol.b)) > 0.8) {
            let paint = i.color / max(i.vcol, vec3f(1e-3));
            base_color = i.vcol * livery_color(l, i.local, paint);
        }
        lit_amount = 1.0;
    } else if (lit_amount < -0.5) {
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
    // Ground grain: flat surfaces get a faint patchwork fixed to the world, in cells about a metre across. The
    // palette dither is fixed to the screen, so without it a big field of grass or asphalt looks the same from
    // frame to frame and gives no cue of how fast it passes under the car. Fades out with distance, where the
    // cells would be smaller than a pixel and shimmer.
    if (grain_ok && n.z > 0.75) {
        let cam_d = distance(i.world, g.camera_pos.xyz);
        // Kept gentle and close: stronger or farther, the palette snaps whole runs of cells to the next colour
        // and the road shows big pale blotches (most visible in fog and at dusk).
        let near = 1.0 - smoothstep(14.0, 40.0, cam_d);
        if (near > 0.0) {
            let cell = vec2i(floor(i.world.xy / vec2f(1.1, 0.9)));
            let h = hash2(cell) - 0.5;
            base_color *= 1.0 + 0.12 * h * near;
        }
    }
    let ndl = max(dot(n, g.sun_dir.xyz), 0.0);
    let steps = g.sun_dir.w;
    var light = ndl;
    if (steps > 0.5) {
        // With the clock running, the edge between two steps is dithered, so a whole flat field lit by a sinking
        // sun moves down a step pixel by pixel instead of all at once.
        let p = vec2u(i.clip.xy);
        let a = (p.x ^ p.y) & 3u;
        let b = p.y & 3u;
        let v = ((a & 1u) << 3u) | ((b & 1u) << 2u) | (a & 2u) | ((b & 2u) >> 1u);
        let jitter = ((f32(v) + 0.5) / 16.0 - 0.5) * g.extra.z;
        light = floor(ndl * steps + 0.5 + jitter) / steps;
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
    var c = base_color * mix(vec3f(1.0), lit, lit_amount);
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
