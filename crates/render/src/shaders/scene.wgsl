// Pass 1: the 3D world at low resolution.
// Sun-drenched Art of Rally + Auto Modellista lighting: directional PCF shadows, cool-indigo shadow
// hue shift vs warm golden sunlight, hemisphere sky/ground bounce, glossy cel clearcoat car paint
// & reflective dark glass, multi-lamp headlights, brake-light asphalt bounce, and view-space depth.

struct Livery {
    p: vec4f,
    stripe: vec4f,
    roundel: vec4f,
    dims: vec4f,
    door: vec4f,
};

struct Globals {
    view_proj: mat4x4f,
    light_vp: mat4x4f,
    camera_pos: vec4f,           // xyz, w = far distance
    sun_dir: vec4f,              // xyz towards the sun, w = light steps (0 = smooth)
    sun_color: vec4f,            // rgb, w = ambient
    sky_top: vec4f,              // rgb, w = showroom flag (1 = studio)
    fog: vec4f,                  // rgb = fog / horizon colour, w = density
    extra: vec4f,                // x = wetness, y = night, z = step_dither, w = shadows_enabled
    lamp_pos: array<vec4f, 6>,   // headlights: xyz, w = strength (0 = off)
    lamp_dir: array<vec4f, 6>,   // xyz unit direction, w = range, m
    brake_glow: array<vec4f, 4>, // rear brake bounce: xyz world pos, w = intensity (0 = off)
    street_pos: array<vec4f, 64>, // streetlights: xyz, w = strength (0 = off)
    street_col: array<vec4f, 64>, // rgb, w = reach, m
    liveries: array<Livery, 16>,
    hdr: vec4f,                  // x = emissive gain (1 without HDR), y = clock, s (wraps hourly), z = rain
    wave: vec4f,                 // the wave square round the car: xy = corner (world m), z = size m, w = 1 when on
    mist: vec4f,                 // valley mist: x = floor height, y = density at the floor, z = thinning height
};

// How much valley mist lies between the camera and `world` (0 to 1): the mist's density falls off as
// exp(-(z - floor) / thin) above its floor (full below it), integrated along the straight line.
fn mist_amount(world: vec3f) -> f32 {
    if (g.mist.y <= 0.0) {
        return 0.0;
    }
    let t = max(g.mist.z, 0.5);
    let z0 = max(g.camera_pos.z - g.mist.x, 0.0) / t;
    let z1 = max(world.z - g.mist.x, 0.0) / t;
    let d = length(world - g.camera_pos.xyz);
    var avg = exp(-z0);
    if (abs(z1 - z0) > 0.01) {
        avg = (exp(-z0) - exp(-z1)) / (z1 - z0);
    }
    // Clear round the car, so it lies out across the valley rather than in your face.
    let near = smoothstep(30.0, 220.0, d);
    return clamp(1.0 - exp(-g.mist.y * max(d - 30.0, 0.0) * min(avg, 1.0)), 0.0, 0.85) * near;
}

// The mist's colour: a pale blue-grey, as bright as the light, tinted towards the fog's.
fn mist_colour() -> vec3f {
    let lum = clamp(dot(g.sun_color.rgb, vec3f(0.33)) + 0.25, 0.35, 1.0);
    return mix(g.fog.rgb, vec3f(0.6, 0.65, 0.74) * lum, 0.65);
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var shadow_tex: texture_depth_2d;
@group(0) @binding(2) var shadow_smp: sampler_comparison;
@group(0) @binding(3) var wave_tex: texture_2d<f32>;
@group(0) @binding(4) var wave_smp: sampler;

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
    @location(6) view_z: f32,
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
    // Right-handed perspective clip.w equals linear view-space depth (-view.z).
    o.view_z = o.clip.w;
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

// Repeatable 2D hash 0..1 for an integer grid cell.
fn hash2(c: vec2i) -> f32 {
    var h = (u32(c.x) * 0x8da6b343u) ^ (u32(c.y) * 0xd8163841u);
    h = (h ^ (h >> 13u)) * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

// Smooth 2D value noise for wet puddles.
fn vnoise2(p: vec2f) -> f32 {
    let i = vec2i(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2i(1, 0));
    let c = hash2(i + vec2i(0, 1));
    let d = hash2(i + vec2i(1, 1));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// The road's running surface, painted per pixel at true size (see `road_mesh` in endless.rs). `code` is the
// vertex colour: road direction in red/green, kind and position across the road in blue.
fn road_surface(code: vec3f, w: vec3f, view_z: f32) -> vec3f {
    let d = normalize(code.xy * 2.0 - 1.0 + vec2f(1e-5, 0.0));
    let kb = code.z * 6.0;
    let kind = clamp(floor(kb + 0.005), 0.0, 5.0);
    let across = clamp((kb - kind) / 0.98, 0.0, 1.0);
    let c = (across - 0.5) * 9.0;
    let a = dot(w.xy, d);
    let near = 1.0 - smoothstep(20.0, 80.0, view_z);
    let mid = 1.0 - smoothstep(60.0, 240.0, view_z);
    // Wheel tracks of two lanes, worn darker and smoother.
    var wear = 0.0;
    for (var t = 0; t < 4; t++) {
        let x = array<f32, 4>(-3.1, -1.4, 1.4, 3.1)[t];
        wear += exp(-pow((c - x) / 0.42, 2.0));
    }
    wear = min(wear, 1.0);
    let stain = vnoise2(w.xy * 0.07) * 0.6 + vnoise2(w.xy * 0.23 + vec2f(3.1, 7.7)) * 0.4;
    let speck = hash2(vec2i(floor(w.xy * 26.0)));
    let grain = (hash2(vec2i(floor(w.xy * 13.0 + vec2f(91.0, 17.0)))) - 0.5);
    var col: vec3f;
    if (kind > 3.5 && kind < 4.5) {
        // Setts, 18 x 12 cm, laid in rows across the road with every other row shifted half a stone.
        let row = floor(a / 0.12);
        let cx = c + select(0.0, 0.09, fract(row * 0.5) > 0.25);
        let cell = vec2f(cx / 0.18, a / 0.12);
        let f = fract(cell);
        let edge = min(min(f.x, 1.0 - f.x) * 1.5, min(f.y, 1.0 - f.y));
        let tone = 0.88 + 0.22 * hash2(vec2i(floor(cell)));
        let base = vec3f(0.44, 0.42, 0.40);
        let stones = base * tone * mix(0.55, 1.0, smoothstep(0.05, 0.14, edge)) * (1.0 + 0.08 * (f.y - 0.5));
        let show = 1.0 - smoothstep(10.0, 35.0, view_z);
        col = mix(base * 0.9, stones, show) * (1.0 - 0.1 * wear);
        col *= 1.0 + (stain - 0.5) * 0.25 * mid;
    } else if (kind > 2.5 && kind < 3.5) {
        // Gravel: loose stones, packed darker in the wheel tracks, a loose ridge between them.
        let base = vec3f(0.60, 0.52, 0.40);
        let stones = 0.82 + 0.34 * speck;
        col = base * mix(1.0, stones, near * (1.0 - 0.6 * wear)) * (1.0 - 0.2 * wear);
        col *= 1.0 + (stain - 0.5) * 0.35 * mid + grain * 0.1 * near;
    } else {
        var base = vec3f(0.30, 0.31, 0.34);
        var crack_amt = 1.0;
        if (kind > 0.5 && kind < 1.5) {
            base = vec3f(0.20, 0.21, 0.23);
            crack_amt = 0.3;
        } else if (kind > 1.5 && kind < 2.5) {
            base = vec3f(0.34, 0.35, 0.34);
            crack_amt = 1.4;
        } else if (kind > 4.5) {
            base = vec3f(0.30, 0.31, 0.34) * 0.74;
            crack_amt = 0.0;
        }
        col = base * (1.0 - 0.17 * wear);
        // Light aggregate stones and fine grain, both fading out where a pixel covers more than they show.
        let stone = step(0.9, speck) * (1.0 - 0.7 * wear);
        col *= 1.0 + stone * 0.22 * near + grain * 0.06 * near * (1.0 - 0.5 * wear);
        col *= 1.0 + (stain - 0.5) * 0.28 * mid;
        // Tar-sealed cracks: thin dark lines along one noise contour, only where a second noise allows.
        // Warped, and cut into short runs by a second noise, so they wander and break instead of closing in rings.
        let warp = vec2f(vnoise2(w.xy * 0.9), vnoise2(w.xy * 0.9 + vec2f(5.2, 1.3))) - 0.5;
        let cp = vec2f(a, c) * vec2f(0.7, 1.1) + warp * 0.8;
        let crack = 1.0 - smoothstep(0.008, 0.02, abs(vnoise2(cp + vec2f(17.0, 4.0)) - 0.5));
        let runs = 1.0 - smoothstep(0.08, 0.16, abs(vnoise2(cp * 0.6 + vec2f(3.0, 21.0)) - 0.5));
        let mask = runs * smoothstep(0.5, 0.65, vnoise2(w.xy * 0.05 + vec2f(40.0, 9.0)));
        col *= 1.0 - crack * mask * crack_amt * 0.45 * near;
        // Lanes crumble at the edges into the verge.
        if (kind > 1.5 && kind < 2.5) {
            let crumble = smoothstep(3.7, 4.5, abs(c) + (vnoise2(vec2f(a * 0.9, c)) - 0.5) * 1.2);
            col = mix(col, vec3f(0.42, 0.38, 0.30) * (0.85 + 0.3 * speck), crumble);
        }
    }
    return col;
}

// Multiplier for a matte surface's colour: stains, grain, blocks and grime, fading out with distance
// (where a low-resolution pixel covers more than the pattern it would show).
fn surface_texture(w: vec3f, n: vec3f, view_z: f32) -> f32 {
    let near = 1.0 - smoothstep(30.0, 95.0, view_z);
    let far = 1.0 - smoothstep(120.0, 260.0, view_z);
    if (abs(n.z) > 0.7) {
        // Ground, roofs, pavements: broad stains, then grain at three scales.
        let stain = vnoise2(w.xy * 0.11) * 0.6 + vnoise2(w.xy * 0.37 + vec2f(5.3, 1.7)) * 0.4;
        // Smooth noise, not square cells: square cells read as blocks from a distance.
        let fine = vnoise2(w.xy * 2.8) - 0.5;
        let med = vnoise2(w.xy * 0.65) - 0.5;
        let micro = hash2(vec2i(floor(w.xy * 6.5))) - 0.5;
        let grain = fine * 0.55 + med * 0.15 + micro * 0.3;
        return 1.0 + (stain - 0.5) * 0.30 * far + grain * 0.20 * near;
    }
    // Walls: run along whichever horizontal axis the face lies in.
    let u = select(w.x, w.y, abs(n.x) > abs(n.y));
    // Courses of blocks or panels, every other course offset by half a block.
    let row = floor(w.z / 0.75);
    let shift = select(0.0, 0.8, (i32(row) & 1) == 1);
    let block = hash2(vec2i(i32(floor((u + shift) / 1.6)), i32(row))) - 0.5;
    let joint = select(1.0, 0.86, fract(w.z / 0.75) < 0.12 || fract((u + shift) / 1.6) < 0.06);
    // Rain-streaked grime: noise stretched tall, so it runs down the wall.
    let grime = vnoise2(vec2f(u * 0.8, w.z * 0.09)) * 0.65 + vnoise2(vec2f(u * 2.3, w.z * 0.3 + 3.1)) * 0.35;
    let grain = hash2(vec2i(floor(vec2f(u, w.z) * 3.2))) - 0.5;
    return (1.0 + block * 0.16 * near + (grime - 0.5) * 0.34 * far + grain * 0.12 * near) * mix(1.0, joint, near);
}

// 4x4 Bayer threshold in 0..1.
fn bayer4(p: vec2u) -> f32 {
    let a = (p.x ^ p.y) & 3u;
    let b = p.y & 3u;
    let v = ((a & 1u) << 3u) | ((b & 1u) << 2u) | (a & 2u) | ((b & 2u) >> 1u);
    return (f32(v) + 0.5) / 16.0;
}

// Hardware-filtered 4-tap PCF directional shadow lookup (WebGL2 + WebGPU safe),
// with normal-offset + slope-scaled depth bias and smooth edge fade.
fn sample_shadow(world: vec3f, n: vec3f, ndl: f32) -> f32 {
    if (g.extra.w < 0.5) {
        return 1.0;
    }
    let offset_world = world + n * (0.035 + 0.065 * (1.0 - ndl));
    let lp = g.light_vp * vec4f(offset_world, 1.0);
    let ndc = lp.xyz / lp.w;
    let uv = vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    let bias = 0.00025 + 0.00075 * (1.0 - ndl);
    let ref_z = ndc.z - bias;
    let texel = 1.0 / 1024.0;
    let pcf = 0.25 * (
        textureSampleCompareLevel(shadow_tex, shadow_smp, uv + vec2f(-0.5, -0.5) * texel, ref_z) +
        textureSampleCompareLevel(shadow_tex, shadow_smp, uv + vec2f( 0.5, -0.5) * texel, ref_z) +
        textureSampleCompareLevel(shadow_tex, shadow_smp, uv + vec2f(-0.5,  0.5) * texel, ref_z) +
        textureSampleCompareLevel(shadow_tex, shadow_smp, uv + vec2f( 0.5,  0.5) * texel, ref_z)
    );
    let edge = max(abs(ndc.x), abs(ndc.y));
    let fade = 1.0 - smoothstep(0.76, 0.98, edge);
    return mix(1.0, pcf, fade);
}

// Material tags:
// 0 = unlit / emissive / flat dark
// 1 = matte lit (asphalt, grass, trees, buildings, kerbs)
// 2 = dithered particle
// 3 = glossy car paint (clearcoat specular + sky-horizon reflection + rim)
// 4 = car trim / dark glass & chrome (high-gloss crisp reflection + sharp specular)
// 5 = reflective studio showroom floor
// ---------- Water ----------
// Rivers and lakes (see the water sheet in endless.rs). The vertex colour is a code: red = WATER_CODE (-10) plus
// the depth there in metres (negative under a bank), green/blue = the current, m/s.

// Wave height (m) at `p`: three octaves of noise carried along by the current at different speeds, plus a
// fine wind ripple, so a river visibly runs and a lake only shivers. `fine` fades the small octaves out with
// distance, where a low-res pixel covers more than they show.
fn water_height(p: vec2f, flow: vec2f, t: f32, fine: f32) -> f32 {
    let wind = vec2f(0.31, 0.17);
    var h = (vnoise2((p - flow * t * 0.9 - wind * t) * 0.16) - 0.5) * 0.09;
    h += (vnoise2((p - flow * t * 1.1 - wind * t * 2.0) * vec2f(0.45, 0.52) + vec2f(7.1, 3.3)) - 0.5) * 0.045;
    h += (vnoise2((p - flow * t * 1.3 + wind.yx * t * 3.0) * 1.3 + vec2f(1.7, 9.2)) - 0.5) * 0.02 * fine;
    h += (vnoise2((p - flow * t * 1.5 - wind * t * 4.0) * 3.1 + vec2f(4.4, 0.6)) - 0.5) * 0.008 * fine;
    return h;
}

// Rain hitting the water: rings spreading from random points, about one per cell (0.8 m) a second. Returns the
// slope the rings add (xy) and how much is ring (z), for a little sparkle.
fn rain_rings(p: vec2f, t: f32) -> vec3f {
    var slope = vec2f(0.0);
    var lit = 0.0;
    let cell = 0.8;
    let base = vec2i(floor(p / cell));
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let c = base + vec2i(dx, dy);
            let h = hash2(c);
            let h2 = hash2(c + vec2i(57, 113));
            let centre = (vec2f(c) + vec2f(h, h2)) * cell;
            let age = fract(t * (0.7 + 0.6 * h2) + h);
            let r = age * 0.55;
            let to = p - centre;
            let d = length(to);
            let w = (d - r) / 0.035;
            let ring = exp(-w * w) * (1.0 - age) * (1.0 - age);
            // The ring's slope: up then down across its crest, pointing away from the centre.
            slope += to / max(d, 1e-3) * (-2.0 * w * ring) * 0.35;
            lit += ring;
        }
    }
    return vec3f(slope, lit);
}

// The sky (and ground below the horizon) a reflection on water sees in direction `r`: the same gradient as the
// car paint's, with the sun or moon's disc. The traced reflections in post.wgsl replace it with what is
// really there wherever the screen holds it.
fn water_sky(r: vec3f) -> vec3f {
    let ground = mix(vec3f(0.03, 0.035, 0.045), g.fog.rgb * 0.35, smoothstep(-0.5, -0.04, r.z));
    let sky = mix(g.fog.rgb, g.sky_top.rgb, smoothstep(0.02, 0.5, r.z));
    let horizon = exp(-abs(r.z - 0.03) * 12.0);
    return mix(ground, sky, smoothstep(-0.06, 0.04, r.z)) + g.fog.rgb * horizon * 0.25;
}

struct WaterOut {
    c: vec3f,
    n: vec3f,
};

fn water_surface(i: VOut) -> WaterOut {
    let depth = i.vcol.r + 10.0;
    let flow = i.vcol.gb;
    let t = g.hdr.y;
    let rain = g.hdr.z;
    let p = i.world.xy;
    let fine = 1.0 - smoothstep(12.0, 70.0, i.view_z);
    // Waves calm near the shore (shallow water) and grow with the current.
    let speed = length(flow);
    let amp = mix(0.35, 1.0, smoothstep(0.0, 1.2, depth)) * (1.0 + 0.6 * smoothstep(0.5, 2.0, speed));
    let e = 0.18;
    let h0 = water_height(p, flow, t, fine);
    let hx = water_height(p + vec2f(e, 0.0), flow, t, fine);
    let hy = water_height(p + vec2f(0.0, e), flow, t, fine);
    var slope = vec2f(hx - h0, hy - h0) / e * amp * 0.6;
    var ring = 0.0;
    if (rain > 0.01 && i.view_z < 60.0) {
        let rr = rain_rings(p, t);
        let near = (1.0 - smoothstep(25.0, 60.0, i.view_z)) * rain;
        slope += rr.xy * near;
        ring = rr.z * near;
    }
    // Far away the ripples average out: the surface flattens towards a mirror.
    slope *= mix(0.12, 1.0, fine);
    // The wakes the car stirs up (waves.wgsl), faded out at the square's edge.
    var stir = 0.0;
    if (g.wave.w > 0.5) {
        let uv = (p - g.wave.xy) / g.wave.z;
        let inside = smoothstep(0.0, 0.08, min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y)));
        if (inside > 0.0) {
            let texel = 1.0 / 128.0;
            let w0 = textureSampleLevel(wave_tex, wave_smp, uv, 0.0).r;
            let wx = textureSampleLevel(wave_tex, wave_smp, uv + vec2f(texel, 0.0), 0.0).r;
            let wy = textureSampleLevel(wave_tex, wave_smp, uv + vec2f(0.0, texel), 0.0).r;
            slope += vec2f(wx - w0, wy - w0) / (g.wave.z * texel) * inside;
            stir = abs(w0) * inside;
        }
    }
    let n = normalize(vec3f(-slope, 1.0));

    let view_vec = g.camera_pos.xyz - i.world;
    let dist = max(length(view_vec), 1e-3);
    let v = view_vec / dist;
    let ndv = max(dot(n, v), 0.0);
    // Schlick's Fresnel for water (F0 = 0.02): you see into it looking down, the sky across it at a low angle.
    let fres = 0.02 + 0.98 * pow(1.0 - ndv, 5.0);
    let r = reflect(-v, n);

    // What you see into: the bed through clear shallows, a dark green-blue in deep water, lit like the land
    // (sky light plus the sun on the bed), and by headlights and streetlights shining into it.
    let shallow = vec3f(0.30, 0.31, 0.22);
    let deep = vec3f(0.025, 0.07, 0.085);
    let murk = smoothstep(0.0, 2.6, depth);
    var light = vec3f(g.sun_color.w) * mix(vec3f(0.9, 0.95, 1.05), g.sky_top.rgb * 2.0 + 0.4, 0.15)
        + g.sun_color.rgb * max(g.sun_dir.z, 0.0) * mix(0.8, 0.25, murk);
    for (var li = 0u; li < 6u; li++) {
        let lpos = g.lamp_pos[li];
        if (lpos.w > 0.0) {
            let ldir = g.lamp_dir[li];
            let to = i.world - lpos.xyz;
            let d = max(length(to), 1e-3);
            let cone = smoothstep(0.80, 0.95, dot(to / d, ldir.xyz));
            let fall = clamp(1.0 - d / max(ldir.w, 1.0), 0.0, 1.0);
            light += cone * fall * fall * lpos.w * vec3f(1.0, 0.93, 0.76) * 0.5;
        }
    }
    for (var si = 0u; si < 64u; si++) {
        let sp = g.street_pos[si];
        if (sp.w <= 0.0) {
            break;
        }
        let sc = g.street_col[si];
        let to = sp.xyz - i.world;
        let d2 = dot(to, to);
        if (d2 < sc.w * sc.w) {
            let k = clamp(1.0 - d2 / (sc.w * sc.w), 0.0, 1.0);
            light += k * k * sp.w * sc.rgb * 0.6;
        }
    }
    let body = mix(shallow, deep, murk) * light;

    // What it mirrors: the sky, the sun or moon's glitter path, and every lamp as a long rippling streak.
    let shadow = sample_shadow(i.world, n, max(dot(n, g.sun_dir.xyz), 0.0));
    var refl = water_sky(r);
    let sun = pow(max(dot(r, g.sun_dir.xyz), 0.0), 900.0) * 30.0 + pow(max(dot(r, g.sun_dir.xyz), 0.0), 120.0) * 0.15;
    refl += g.sun_color.rgb * sun * shadow * (0.35 + 0.65 * g.hdr.x / max(g.hdr.x, 1.0));
    var c = mix(body, refl, fres);
    for (var si = 0u; si < 64u; si++) {
        let sp = g.street_pos[si];
        if (sp.w <= 0.0) {
            break;
        }
        let to_l = normalize(sp.xyz - i.world);
        let h = normalize(to_l + v);
        let gloss = pow(max(dot(n, h), 0.0), 380.0);
        c += g.street_col[si].rgb * min(gloss * 2.0, 1.5) * sp.w * 0.7;
    }
    for (var li = 0u; li < 6u; li++) {
        let lpos = g.lamp_pos[li];
        if (lpos.w > 0.0) {
            let to_l = normalize(lpos.xyz - i.world);
            let h = normalize(to_l + v);
            // Only lamps that face this way glint (a headlight seen from behind stays dark).
            let facing = smoothstep(0.6, 0.9, dot(-to_l, g.lamp_dir[li].xyz));
            c += vec3f(1.0, 0.95, 0.85) * pow(max(dot(n, h), 0.0), 500.0) * 3.0 * lpos.w * facing;
        }
    }

    // Foam: a broken line where the water laps the bank, and streaks carried off by a fast current.
    let lap = 0.5 + 0.5 * sin(t * 1.3 + vnoise2(p * 0.3) * 6.0);
    let shore = 1.0 - smoothstep(0.0, 0.12 + 0.18 * lap, depth);
    let froth = vnoise2((p - flow * t) * vec2f(1.6, 1.6)) * 0.6 + vnoise2((p - flow * t * 1.2) * 4.0 + vec2f(3.0, 8.0)) * 0.4;
    let streaks = smoothstep(0.62, 0.8, froth) * smoothstep(1.0, 2.0, speed) * fine;
    // Churned water round the car's wake whitens too.
    let churn = smoothstep(0.03, 0.12, stir) * smoothstep(0.25, 0.6, froth + 0.2);
    let foam = clamp(shore * smoothstep(0.3, 0.6, froth + 0.25) + streaks * 0.6 + churn * 0.8, 0.0, 1.0);
    c = mix(c, vec3f(0.82, 0.86, 0.88) * light, foam * 0.85);
    // Rain rings catch the light a touch.
    c += water_sky(vec3f(0.0, 0.0, 1.0)) * ring * 0.08;
    return WaterOut(c, n);
}

@fragment
fn fs(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    var lit_amount = i.lit;
    var base_color = i.color;
    var mat_kind = 1u;
    var road = false;

    if (lit_amount < 0.5 && lit_amount > -0.5 && i.vcol.r < -5.0) {
        // Water: shaded on its own (waves, Fresnel, reflections, foam), then fogged and flagged for post.wgsl's
        // traced reflections by a 0.62-long normal.
        let w = water_surface(i);
        let fog = clamp(1.0 - exp(-g.fog.w * length(g.camera_pos.xyz - i.world)), 0.0, 1.0);
        let wc = mix(mix(w.c, g.fog.rgb, fog), mist_colour(), mist_amount(i.world));
        let wd = u32(clamp(i.view_z / g.camera_pos.w, 0.0, 1.0) * 65535.0);
        var wo: FOut;
        wo.color = vec4f(clamp(wc, vec3f(0.0), vec3f(64.0)), f32(wd >> 8u) / 255.0);
        wo.gbuf = vec4f(w.n * 0.31 + 0.5, f32(wd & 255u) / 255.0);
        return wo;
    }

    if (lit_amount > 6.5 && lit_amount < 7.5) {
        // The road's running surface: asphalt, setts or gravel painted per pixel.
        base_color = road_surface(i.vcol, i.world, i.view_z);
        lit_amount = 1.0;
        road = true;
    } else if (lit_amount > 9.5) {
        // Liveried glossy car body: paint panels (near-white vertex colour) take the livery and
        // glossy car paint shading; darker trim/glass panels get high-gloss trim shading.
        let l = g.liveries[min(u32(lit_amount - 10.0 + 0.5), 15u)];
        if (min(i.vcol.r, min(i.vcol.g, i.vcol.b)) > 0.8) {
            let paint = i.color / max(i.vcol, vec3f(1e-3));
            base_color = i.vcol * livery_color(l, i.local, paint);
            mat_kind = 3u;
        } else {
            mat_kind = 4u;
        }
        lit_amount = 1.0;
    } else if (lit_amount < -0.5) {
        // Ghost car: checkerboard dither, inner material encoded as -1 - inner.
        let p = vec2u(i.clip.xy);
        if (((p.x + p.y) & 1u) == 0u) {
            discard;
        }
        let inner = -1.0 - lit_amount;
        if (inner > 3.5 && inner < 4.5) {
            mat_kind = 3u;
            lit_amount = 1.0;
        } else if (inner > 4.5 && inner < 5.5) {
            mat_kind = 4u;
            lit_amount = 1.0;
        } else {
            lit_amount = clamp(inner, 0.0, 1.0);
            mat_kind = select(0u, 1u, lit_amount > 0.5);
        }
    } else if (lit_amount > 5.5 && lit_amount < 6.5) {
        mat_kind = 5u;
        lit_amount = 1.0;
    } else if (lit_amount > 4.5 && lit_amount <= 5.5) {
        mat_kind = 4u;
        lit_amount = 1.0;
    } else if (lit_amount > 3.5 && lit_amount <= 4.5) {
        mat_kind = 3u;
        lit_amount = 1.0;
    } else if (lit_amount > 1.5) {
        // Particles (smoke, dust, spray, rain): light amount 2 + opacity.
        let p = vec2u(i.clip.xy);
        if (bayer4(p) >= lit_amount - 2.0) {
            discard;
        }
        mat_kind = 2u;
        lit_amount = 0.6;
    } else if (lit_amount <= 0.5) {
        mat_kind = 0u;
        lit_amount = clamp(lit_amount, 0.0, 1.0);
    }

    var n = normalize(i.normal);
    if (!front) {
        n = -n;
    }

    let showroom = g.sky_top.w > 0.5;
    let steps = g.sun_dir.w;
    let view_vec = g.camera_pos.xyz - i.world;
    let dist = max(length(view_vec), 1e-3);
    let view_dir = view_vec / dist;
    let ndv = max(dot(n, view_dir), 0.0);

    // Surface texture on every matte world surface (procedural, in world space so it never swims):
    // ground gets stains and grain, walls get courses of blocks and panels with streaks of grime.
    if (mat_kind == 1u && !showroom && !road) {
        base_color *= surface_texture(i.world, n, i.view_z);
    }

    // Direct + Hemisphere + Hue-shifted stylized lighting.
    var lit = vec3f(1.0);
    var shadow = 1.0;
    var key_dir = g.sun_dir.xyz;
    var key_col = g.sun_color.rgb;

    if (showroom) {
        // Studio showroom lighting: crisp overhead softbox + warm key + cool cyan-blue rim fill.
        key_dir = normalize(vec3f(0.38, -0.46, 0.80));
        key_col = vec3f(1.05, 0.99, 0.92);
        let fill_dir = normalize(vec3f(-0.68, 0.52, 0.48));
        var k_ndl = max(dot(n, key_dir), 0.0);
        let f_ndl = max(dot(n, fill_dir), 0.0);
        let overhead = smoothstep(0.40, 0.96, n.z);
        if (steps > 0.5) {
            k_ndl = floor(k_ndl * steps + 0.5) / steps;
        }
        let studio_amb = mix(vec3f(0.18, 0.20, 0.27), vec3f(0.34, 0.38, 0.48), n.z * 0.5 + 0.5);
        lit = studio_amb + key_col * k_ndl * 0.72 + vec3f(0.40, 0.64, 0.94) * f_ndl * 0.34 + vec3f(0.95, 0.97, 1.0) * overhead * 0.16;
    } else {
        let ndl = max(dot(n, g.sun_dir.xyz), 0.0);
        if (ndl > 0.01 && mat_kind != 0u && mat_kind != 2u) {
            shadow = sample_shadow(i.world, n, ndl);
        }
        let direct_raw = ndl * shadow;
        var light = direct_raw;
        if (steps > 0.5) {
            let p = vec2u(i.clip.xy);
            let jitter = (bayer4(p) - 0.5) * g.extra.z;
            light = floor(direct_raw * steps + 0.5 + jitter) / steps;
        }
        let ambient = g.sun_color.w;
        // Sky-tinted upper hemisphere + warm earthy ground bounce underside.
        let sky_tint = mix(g.fog.rgb, g.sky_top.rgb, 0.52);
        let sky_lum = max(dot(sky_tint, vec3f(0.299, 0.587, 0.114)), 0.15);
        let sky_amb = mix(vec3f(1.0), clamp(sky_tint / sky_lum, vec3f(0.74), vec3f(1.26)), 0.48);
        let ground_amb = vec3f(0.88, 0.78, 0.66);
        let hemi_col = mix(ground_amb, sky_amb, n.z * 0.5 + 0.5);
        // Cool indigo shadow hue shift vs warm sunlit faces (Art of Rally vibrancy).
        let shadow_cool = mix(vec3f(0.75, 0.86, 1.18), vec3f(0.90, 0.95, 1.08), g.extra.y);
        let amb_col = hemi_col * mix(shadow_cool, vec3f(1.0), light) * ambient;
        // Warm golden sun punch on sunlit faces.
        let sun_warm = mix(vec3f(1.05, 1.01, 0.94), vec3f(1.0), g.extra.y);
        lit = amb_col + (1.0 - ambient * 0.84) * light * g.sun_color.rgb * sun_warm;

        // Multi-lamp headlights (player dual L/R + nearby rival cones).
        for (var li = 0u; li < 6u; li++) {
            let lpos = g.lamp_pos[li];
            if (lpos.w > 0.0) {
                let ldir = g.lamp_dir[li];
                let to = i.world - lpos.xyz;
                let d = max(length(to), 1e-3);
                let dir = to / d;
                let cone = smoothstep(0.80, 0.95, dot(dir, ldir.xyz));
                let fall = clamp(1.0 - d / max(ldir.w, 1.0), 0.0, 1.0);
                var spot = cone * fall * fall * pow(max(dot(n, -dir), 0.0), 0.3) * lpos.w;
                if (steps > 0.5) {
                    spot = floor(spot * steps + 0.5) / steps;
                }
                lit += spot * vec3f(1.0, 0.93, 0.76);
            }
        }

        // Streetlights: soft pools of light under each lamp head (sodium orange, or a neon colour).
        // The lights come nearest first, and off ones (w = 0) only at the end: stop at the first.
        for (var si = 0u; si < 64u; si++) {
            let sp = g.street_pos[si];
            if (sp.w <= 0.0) {
                break;
            }
            let sc = g.street_col[si];
            let to = sp.xyz - i.world;
            let d2 = dot(to, to);
            if (d2 < sc.w * sc.w) {
                let d = max(sqrt(d2), 1e-3);
                let r = clamp(1.0 - d2 / (sc.w * sc.w), 0.0, 1.0);
                let face = 0.35 + 0.65 * max(dot(n, to / d), 0.0);
                var pool = (r * r * 0.3 + r * r * r * r * 2.1) * face * sp.w;
                if (steps > 0.5) {
                    pool = floor(pool * steps + 0.5) / steps;
                }
                lit += pool * sc.rgb;
            }
        }
    }

    var c = base_color * mix(vec3f(1.0), lit, lit_amount);

    // Brake-light road bounce: casts vivid warm crimson glow onto asphalt & rear bodywork.
    if (mat_kind != 0u && mat_kind != 2u) {
        let night_boost = 0.55 + 0.4 * g.extra.y + 0.15 * g.extra.x;
        for (var bi = 0u; bi < 4u; bi++) {
            let bg = g.brake_glow[bi];
            if (bg.w > 0.0) {
                let d = length(i.world - bg.xyz);
                let att = clamp(1.0 - d / 4.5, 0.0, 1.0);
                let facing = 0.35 + 0.65 * max(n.z, 0.0);
                let bounce = att * att * bg.w * facing * night_boost;
                c += vec3f(1.0, 0.12, 0.07) * bounce * 0.32;
            }
        }
    }

    // Procedural sky-horizon environment reflection for glossy car paint, dark glass & showroom floor.
    let refl = reflect(-view_dir, n);
    let fresnel = pow(1.0 - ndv, 2.8);
    var env_refl = vec3f(0.0);
    if (mat_kind >= 3u) {
        if (showroom) {
            let softbox = smoothstep(0.46, 0.70, refl.z) * smoothstep(0.62, 0.14, abs(refl.y));
            let side_strip = exp(-abs(refl.z - 0.09) * 11.0);
            let cool_fill = smoothstep(-0.15, 0.35, refl.y) * smoothstep(0.5, 0.0, abs(refl.z - 0.18));
            env_refl = vec3f(0.06, 0.08, 0.12)
                + vec3f(0.55, 0.74, 0.96) * side_strip * 0.75
                + vec3f(0.32, 0.62, 0.95) * cool_fill * 0.35
                + vec3f(1.0, 0.98, 0.94) * softbox * 1.15;
        } else {
            // Auto Modellista clear sky-horizon reflection ribbon across bonnets, roofs & windscreens!
            let ground_refl = mix(vec3f(0.11, 0.13, 0.18), g.fog.rgb * 0.42, smoothstep(-0.5, -0.04, refl.z));
            let sky_grad = mix(g.fog.rgb, g.sky_top.rgb, smoothstep(0.02, 0.50, refl.z));
            let horizon_ribbon = exp(-abs(refl.z - 0.05) * 10.5);
            let sun_band = pow(max(dot(refl, g.sun_dir.xyz), 0.0), 10.0) * (1.0 - g.extra.y * 0.7);
            env_refl = mix(ground_refl, sky_grad, smoothstep(-0.06, 0.05, refl.z))
                + mix(g.fog.rgb, vec3f(1.0, 0.99, 0.95), 0.45) * horizon_ribbon * 0.58
                + g.sun_color.rgb * sun_band * 0.38;
            // Subtle crisp banding in cel mode for signature stylized car reflections.
            if (steps > 0.5) {
                let band_l = floor(dot(env_refl, vec3f(0.299, 0.587, 0.114)) * 5.0 + 0.5) / 5.0;
                let cur_l = max(dot(env_refl, vec3f(0.299, 0.587, 0.114)), 1e-3);
                env_refl = mix(env_refl, env_refl * (band_l / cur_l), 0.45);
            }
        }
    }

    if (mat_kind == 3u) {
        // Glossy car paint: rich saturated base with Auto Modellista clearcoat horizon ribbon,
        // sharp stepped specular glints, and silhouette rim light.
        let half_v = normalize(key_dir + view_dir);
        var spec = pow(max(dot(n, half_v), 0.0), 64.0) * shadow;
        if (steps > 0.5) {
            // Crisp 2-tier cel clearcoat highlight.
            spec = select(select(0.0, 0.45, spec > 0.22), 1.15, spec > 0.58);
        }
        let upward = 0.38 + 0.62 * smoothstep(-0.20, 0.45, n.z);
        let paint_fres = pow(1.0 - ndv, 3.2);
        let refl_amt = mix(0.05, 0.42, paint_fres) * upward;
        let horizon_glint = exp(-abs(refl.z - 0.05) * 14.0) * (0.20 + 0.45 * paint_fres) * upward;
        // At night the fog and sun are near black, so the paint would read as a dark lump: a cool moonlit rim
        // and a soft fill from above keep the car's colour and shape readable.
        let night = select(g.extra.y, 0.0, showroom);
        let rim_strength = pow(1.0 - ndv, 3.2) * smoothstep(-0.1, 0.65, n.z + 0.35) * (1.0 + 1.6 * night);
        let rim_col = select(
            mix(mix(g.fog.rgb, g.sun_color.rgb, 0.55), vec3f(0.40, 0.50, 0.78), night),
            vec3f(0.50, 0.80, 1.0),
            showroom,
        );
        let moon_fill = base_color * vec3f(0.16, 0.18, 0.26) * night * (0.4 + 0.6 * upward);
        c = mix(c, env_refl, refl_amt)
            + env_refl * horizon_glint * 0.42
            + key_col * spec * 0.78
            + rim_col * rim_strength * 0.26
            + moon_fill;
    } else if (mat_kind == 4u) {
        // Car trim, dark smoked glass & chrome: sleek tinted sky reflection with crisp specular
        // glint while keeping smoked side windows dark rather than clipping to solid white.
        let half_v = normalize(key_dir + view_dir);
        var spec = pow(max(dot(n, half_v), 0.0), 160.0) * shadow;
        if (steps > 0.5) {
            spec = select(select(0.0, 0.45, spec > 0.26), 0.95, spec > 0.64);
        }
        let v_lum = dot(base_color, vec3f(0.299, 0.587, 0.114));
        let is_chrome = v_lum > 0.35;
        let glass_fres = pow(1.0 - ndv, 2.8);
        let glass_refl = select(mix(0.10, 0.34, glass_fres), mix(0.28, 0.76, glass_fres), is_chrome);
        let clamped_env = min(env_refl, vec3f(0.88, 0.94, 1.0));
        let refl_tint = select(clamped_env * vec3f(0.62, 0.74, 0.90), env_refl * 1.10, is_chrome);
        let spec_scale = select(0.38, 0.85, is_chrome);
        let rim_strength = pow(1.0 - ndv, 3.6) * select(0.08, 0.22, is_chrome);
        c = mix(c, refl_tint, glass_refl) + key_col * spec * spec_scale + refl_tint * rim_strength;
        if (!is_chrome) {
            c = min(c, vec3f(0.66, 0.74, 0.84));
        }
    } else if (mat_kind == 5u) {
        // Reflective studio showroom floor: architectural grid + Fresnel mirror sheen + radial vignette.
        let g_uv = abs(fract(i.world.xy * 0.5 + 0.5) - 0.5);
        let grid_line = 1.0 - smoothstep(0.0, 0.022, min(g_uv.x, g_uv.y));
        let radial = length(i.world.xy);
        let spot = smoothstep(14.0, 1.2, radial);
        let ring = exp(-abs(radial - 3.2) * 3.8) * 0.35;
        let floor_base = mix(vec3f(0.045, 0.055, 0.08), base_color * (0.55 + 0.55 * spot), spot);
        let tiled = floor_base + vec3f(0.08, 0.12, 0.18) * (grid_line * 0.55 + ring) * spot;
        let floor_refl = mix(0.10, 0.48, fresnel) * (0.35 + 0.65 * spot);
        c = mix(tiled, env_refl * 0.72, floor_refl);
    }

    // Patchy wet-weather puddles on horizontal surfaces (rain/wet asphalt reflections + sun glint).
    let wet = g.extra.x;
    if (wet > 0.0 && n.z > 0.8 && mat_kind == 1u && !showroom) {
        let p_noise = vnoise2(i.world.xy * 0.20) * 0.68 + vnoise2(i.world.xy * 0.52 + vec2f(13.1, 7.7)) * 0.32;
        // The same puddles the tyres find (apex_spec::puddles): water stands where the road holds more than half
        // a full soaking, so light rain shows only their middles and a downpour spreads them.
        let puddle = smoothstep(0.45, 0.8, wet * (0.5 + 1.1 * smoothstep(0.36, 0.68, p_noise)));
        let fres = pow(1.0 - ndv, 4.0);
        let glint = pow(max(dot(refl, g.sun_dir.xyz), 0.0), 85.0) * shadow;
        let wet_darken = 1.0 - (0.18 + 0.24 * puddle) * wet;
        let mirror_mix = (0.28 + 0.68 * puddle) * fres * wet;
        let sky_mirror = mix(g.fog.rgb, g.sky_top.rgb, 0.35);
        c = c * wet_darken + (sky_mirror * mirror_mix * 0.75 + g.sun_color.rgb * glint * (0.35 + 0.65 * puddle) * 0.65 * wet);
        // Rain still falling rings the puddles.
        if (g.hdr.z > 0.01 && puddle > 0.2 && i.view_z < 40.0) {
            let rr = rain_rings(i.world.xy, g.hdr.y);
            c += sky_mirror * rr.z * smoothstep(0.4, 0.9, puddle) * g.hdr.z * (1.0 - smoothstep(15.0, 40.0, i.view_z)) * 0.35;
        }
        // Streetlights mirrored in the wet tarmac: a glossy highlight that stretches towards the camera at a
        // grazing angle, the long shimmering reflections of a city street at night.
        let spec_exp = 700.0 + 900.0 * puddle;
        let spec_scale = wet * (0.25 + 0.75 * puddle) * 0.85;
        for (var si = 0u; si < 64u; si++) {
            let sp = g.street_pos[si];
            if (sp.w <= 0.0) {
                break;
            }
            let sc = g.street_col[si];
            let to = sp.xyz - i.world;
            let d2 = dot(to, to);
            let spec_reach = sc.w * 2.5;
            if (d2 < spec_reach * spec_reach) {
                let d = max(sqrt(d2), 1e-3);
                let to_l = to / d;
                let h = normalize(to_l + view_dir);
                let ndh = dot(n, h);
                if (ndh > 0.985) {
                    let gloss = pow(ndh, spec_exp);
                    c += sc.rgb * min(gloss, 1.0) * sp.w * spec_scale;
                }
            }
        }
    }

    // Distance fog (disabled in showroom).
    if (!showroom) {
        let fog = clamp(1.0 - exp(-g.fog.w * dist), 0.0, 1.0);
        c = mix(c, g.fog.rgb, fog);
        c = mix(c, mist_colour(), mist_amount(i.world));
    }

    // Encode linear view-space Z into 16 bits across both targets' alpha channels.
    // View-space Z makes 1/z affine across planar surfaces so grazing asphalt has zero outline kinks.
    let d16 = u32(clamp(i.view_z / g.camera_pos.w, 0.0, 1.0) * 65535.0);

    // Flag unlit emissive pixels (brake lights, headlights, gantry lamps) via a 0.44-long normal in gbuf
    // so bloom.wgsl can cleanly isolate them without affecting unit-normal decoding in post.wgsl.
    let max_c = max(c.r, max(c.g, c.b));
    let is_emissive = (mat_kind == 0u) && (max_c > 0.42);
    // Matte flat ground (road, paving, land; not the car) is flagged with a shorter normal too, so the traced
    // reflections in post.wgsl only mirror on the ground.
    let is_ground = mat_kind == 1u && n.z > 0.75 && !showroom;
    let n_scale = select(select(0.5, 0.42, is_ground), 0.22, is_emissive);
    // HDR: lamps, neon and brake lights shine brighter than white; the tone map rolls them off later, with
    // their colour, so a neon tube reads as a hot core in a coloured glow instead of a flat white bar.
    if (is_emissive) {
        c *= g.hdr.x;
    }

    var o: FOut;
    // Clamped to what a half float holds (an 8-bit target clips at 1 by itself).
    o.color = vec4f(clamp(c, vec3f(0.0), vec3f(64.0)), f32(d16 >> 8u) / 255.0);
    o.gbuf = vec4f(n * n_scale + 0.5, f32(d16 & 255u) / 255.0);
    return o;
}
