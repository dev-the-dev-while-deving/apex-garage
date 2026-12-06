// Pass 0: directional shadow map (depth-only, orthographic around the camera view).

struct ShadowUniform {
    light_vp: mat4x4f,
};
@group(0) @binding(0) var<uniform> s: ShadowUniform;

struct VIn {
    @location(0) pos: vec3f,
    @location(3) m0: vec4f,
    @location(4) m1: vec4f,
    @location(5) m2: vec4f,
    @location(6) m3: vec4f,
};

@vertex
fn vs(v: VIn) -> @builtin(position) vec4f {
    let m = mat4x4f(v.m0, v.m1, v.m2, v.m3);
    let world = m * vec4f(v.pos, 1.0);
    return s.light_vp * world;
}
