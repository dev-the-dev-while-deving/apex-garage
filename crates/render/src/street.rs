//! Streetlights for night looks: lamp posts along the road, and the nearest few lamps as real lights that throw
//! orange sodium pools on the road and the cars. The look's `street_lamps` dial turns them on; at zero nothing
//! is drawn and the shader skips them.

use glam::{Mat4, Quat, Vec3};

use crate::scene::{DrawItem, MeshId};

/// Most streetlights lighting the scene at once (the nearest ones).
pub const MAX_STREET_LIGHTS: usize = 64;
/// Distance between lamps along the road, m.
pub const LAMP_SPACING: f64 = 32.0;
/// Height of the lamp head, m.
pub const LAMP_HEIGHT: f32 = 8.0;
/// How far a lamp's pool of light reaches, m.
pub const LAMP_REACH: f32 = 16.0;
/// Low-pressure sodium orange.
pub const SODIUM: [f32; 3] = [1.0, 0.66, 0.3];

/// One lamp post: where it stands, where its head hangs and the colour it burns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreetLamp {
    pub foot: Vec3,
    pub head: Vec3,
    pub color: [f32; 3],
    /// How far its light reaches, m.
    pub reach: f32,
}

/// A light handed to the renderer: position and brightness, then colour and reach.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct StreetLight {
    pub position: [f32; 4],
    pub color: [f32; 4],
}

/// Lamps along a road given as points `(x, y, z, heading x, heading y)` every `step` metres, standing `half_width`
/// plus a little from the middle, on alternating sides, with their heads hanging over the road's edge.
pub fn lamps_along(points: &[[f64; 5]], step: f64, half_width: f64) -> Vec<StreetLamp> {
    let every = (LAMP_SPACING / step.max(0.1)).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(points.len() / every + 1);
    for (k, p) in points.iter().step_by(every).enumerate() {
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        let (dx, dy) = (p[3], p[4]);
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        let left = [-dy / len * side, dx / len * side];
        let off = half_width + 1.6;
        let reach = half_width - 0.8;
        let foot = Vec3::new(
            (p[0] + left[0] * off) as f32,
            (p[1] + left[1] * off) as f32,
            p[2] as f32,
        );
        let head = Vec3::new(
            (p[0] + left[0] * reach) as f32,
            (p[1] + left[1] * reach) as f32,
            p[2] as f32 + LAMP_HEIGHT,
        );
        out.push(StreetLamp {
            foot,
            head,
            color: SODIUM,
            reach: LAMP_REACH,
        });
    }
    out
}

/// Lamps along a closed circuit.
pub fn track_lamps(track: &apex_spec::Track) -> Vec<StreetLamp> {
    let pts: Vec<[f64; 5]> = track
        .centreline(2.0)
        .iter()
        .map(|p| [p.pos[0], p.pos[1], p.z, p.dir[0], p.dir[1]])
        .collect();
    lamps_along(&pts, 2.0, track.width_m / 2.0)
}

/// Draw the posts within `range` m of `eye`: a dark pole, an arm over the road and a glowing head.
pub fn lamp_items(
    lamps: &[StreetLamp],
    eye: Vec3,
    range: f32,
    strength: f32,
    boxes: MeshId,
    out: &mut Vec<DrawItem>,
) {
    if strength <= 0.0 {
        return;
    }
    let r2 = range * range;
    for l in lamps {
        // Lamps without a post (neon signs) light the scene but are drawn by whoever placed them.
        if l.foot == l.head || (l.foot - eye).length_squared() > r2 {
            continue;
        }
        let pole_top = Vec3::new(l.foot.x, l.foot.y, l.head.z + 0.25);
        let mid = (l.foot + pole_top) * 0.5;
        out.push(DrawItem {
            mesh: boxes,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(0.2, 0.2, pole_top.z - l.foot.z),
                Quat::IDENTITY,
                mid,
            ),
            color: [0.22, 0.23, 0.26, 1.0],
        });
        let arm = Vec3::new(l.head.x, l.head.y, pole_top.z) - pole_top;
        let yaw = arm.y.atan2(arm.x);
        out.push(DrawItem {
            mesh: boxes,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(arm.length() + 0.3, 0.14, 0.14),
                Quat::from_rotation_z(yaw),
                pole_top + arm * 0.5,
            ),
            color: [0.22, 0.23, 0.26, 1.0],
        });
        let glow = 0.35 + 0.65 * strength;
        out.push(DrawItem {
            mesh: boxes,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(1.1, 0.45, 0.18),
                Quat::from_rotation_z(yaw),
                l.head + Vec3::new(0.0, 0.0, 0.1),
            ),
            color: [l.color[0] * glow, l.color[1] * glow, l.color[2] * glow, 0.0],
        });
    }
}

/// The lamps nearest `focus` (a point a little ahead of the camera) as lights, the farthest fading out so a lamp
/// joining or leaving the set never pops.
pub fn nearest_lights(lamps: &[StreetLamp], focus: Vec3, strength: f32) -> Vec<StreetLight> {
    if strength <= 0.0 || lamps.is_empty() {
        return Vec::new();
    }
    let mut near: Vec<(f32, &StreetLamp)> = lamps
        .iter()
        .map(|l| ((l.head - focus).length_squared(), l))
        .collect();
    let n = MAX_STREET_LIGHTS.min(near.len());
    if near.len() > n {
        near.select_nth_unstable_by(n, |a, b| a.0.total_cmp(&b.0));
    }
    // The first lamp left out sets where the fade ends.
    let edge = if near.len() > n {
        near[n].0.sqrt()
    } else {
        f32::MAX
    };
    near.truncate(n);
    near.iter()
        .map(|&(d2, l)| {
            let d = d2.sqrt();
            let fade = if edge == f32::MAX {
                1.0
            } else {
                ((edge - d) / (edge * 0.25).max(1.0)).clamp(0.0, 1.0)
            };
            StreetLight {
                position: [l.head.x, l.head.y, l.head.z, strength * fade],
                color: [l.color[0], l.color[1], l.color[2], l.reach],
            }
        })
        // The shader stops at the first light that is off.
        .filter(|l| l.position[3] > 0.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn straight(n: usize) -> Vec<[f64; 5]> {
        (0..n)
            .map(|i| [i as f64 * 2.0, 0.0, 0.0, 1.0, 0.0])
            .collect()
    }

    #[test]
    fn lamps_stand_on_alternate_sides_every_spacing() {
        let lamps = lamps_along(&straight(100), 2.0, 6.0);
        assert_eq!(lamps.len(), 100 / 16 + 1);
        assert!((lamps[1].foot.x - lamps[0].foot.x - LAMP_SPACING as f32).abs() < 1e-3);
        assert!(lamps[0].foot.y > 6.0 && lamps[1].foot.y < -6.0);
        // Heads hang over the road, inside its edge.
        assert!(lamps[0].head.y < 6.0 && lamps[0].head.y > 0.0);
    }

    #[test]
    fn only_the_nearest_light_and_the_farthest_fade() {
        let lamps = lamps_along(&straight(4000), 2.0, 6.0);
        let lights = nearest_lights(&lamps, Vec3::new(4000.0, 0.0, 0.0), 1.0);
        assert!(lights.len() > MAX_STREET_LIGHTS - 8 && lights.len() <= MAX_STREET_LIGHTS);
        for l in &lights {
            assert!((l.position[0] - 4000.0).abs() < 1100.0);
            assert!(l.position[3] >= 0.0 && l.position[3] <= 1.0);
        }
        assert!(lights.iter().any(|l| l.position[3] > 0.99));
        assert!(
            lights.iter().all(|l| l.position[3] > 0.0),
            "no light that is off"
        );
        assert!(nearest_lights(&lamps, Vec3::ZERO, 0.0).is_empty());
    }
}
