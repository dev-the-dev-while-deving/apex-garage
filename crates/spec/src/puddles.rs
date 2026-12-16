//! Where rain water pools on the ground: the same patchy noise the renderer paints its puddles with
//! (`vnoise2` in the render crate's `shaders/scene.wgsl`, ported bit for bit), so the puddles you see are the
//! ones the tyres find.

fn hash2(x: i32, y: i32) -> f64 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841);
    h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f64 / 65535.0
}

fn vnoise2(x: f64, y: f64) -> f64 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (i, j) = (ix as i32, iy as i32);
    let a = hash2(i, j);
    let b = hash2(i.wrapping_add(1), j);
    let c = hash2(i, j.wrapping_add(1));
    let d = hash2(i.wrapping_add(1), j.wrapping_add(1));
    let lerp = |p: f64, q: f64, t: f64| p + (q - p) * t;
    lerp(lerp(a, b, ux), lerp(c, d, ux), uy)
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of a puddle `(x, y)` is (0 none to 1 the middle of one), m.
pub fn puddle(x: f64, y: f64) -> f64 {
    let n = vnoise2(x * 0.20, y * 0.20) * 0.68 + vnoise2(x * 0.52 + 13.1, y * 0.52 + 7.7) * 0.32;
    smoothstep(0.36, 0.68, n)
}

/// How much water stands at `(x, y)` against the road's average once it has rained: puddles hold about half
/// as much again, the crown between them sheds about half (estimated). Averages close to 1 over a road.
pub fn pool(x: f64, y: f64) -> f64 {
    0.5 + 1.1 * puddle(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puddles_are_patches_and_the_road_averages_out() {
        let (mut sum, mut wet, n) = (0.0, 0, 200 * 200);
        for i in 0..200 {
            for j in 0..200 {
                let (x, y) = (i as f64 * 0.7 - 50.0, j as f64 * 0.7 + 900.0);
                let p = pool(x, y);
                sum += p;
                if puddle(x, y) > 0.9 {
                    wet += 1;
                }
            }
        }
        let mean = sum / n as f64;
        assert!((0.85..1.15).contains(&mean), "mean pool {mean}");
        // Some of the road is deep puddle, most of it is not.
        let share = wet as f64 / n as f64;
        assert!((0.03..0.4).contains(&share), "puddle share {share}");
    }
}
