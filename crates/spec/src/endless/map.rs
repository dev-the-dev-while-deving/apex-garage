//! The open world's map (M in the game): the continent drawn as small pixels in the night palette, and the marks
//! laid over it (highways, rivers, cities, towns), all in world coordinates (m from the first city).

use super::*;
use crate::continent::{Ground, CELL, N};
use crate::region::{settlements_in, Size};

/// Night colours of each land (`Biome::ALL` order), as on the minimap.
const LAND: [[u8; 3]; 14] = [
    [30, 40, 26],
    [14, 32, 22],
    [64, 52, 34],
    [34, 42, 46],
    [16, 38, 26],
    [52, 54, 62],
    [70, 36, 26],
    [26, 26, 40],
    [86, 70, 44],
    [92, 94, 104],
    [44, 22, 20],
    [58, 64, 76],
    [22, 40, 38],
    [44, 40, 28],
];
const SEA_DEEP: [u8; 3] = [8, 14, 30];
const SEA_SHALLOW: [u8; 3] = [16, 30, 52];
const LAKE: [u8; 3] = [20, 38, 64];
/// Spans up to this draw the coast exactly as the drive has it (the bent coast), m; wider ones the continent's.
const FINE_SPAN: f64 = 80_000.0;

/// What a map mark is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// A stretch of highway, from `a` to `b`.
    Highway = 0,
    /// A stretch of river, from `a` to `b`; `size` is how much water it carries (cells drained).
    River = 1,
    /// A city at `a`; `size` 2 or 3.
    City = 2,
    /// A town, village or hamlet at `a`; `size` 3, 2 or 1.
    Settlement = 3,
}

/// One thing drawn over the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: MarkKind,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub size: f64,
    pub name: String,
}

impl Endless {
    /// The map of the `span` m square round `(x, y)` (world m) as `n` by `n` RGB pixels, row by row from the
    /// north-west: the lands shaded by the slope of the land, the sea darker the deeper it is. Empty outside the
    /// open world.
    pub fn map_pixels(&self, x: f64, y: f64, span: f64, n: usize) -> Vec<u8> {
        let Some(a) = self.atlas.as_ref() else {
            return Vec::new();
        };
        let c = &a.continent;
        let px = span / n as f64;
        let fine = span <= FINE_SPAN;
        let mut out = Vec::with_capacity(n * n * 3);
        for j in 0..n {
            for i in 0..n {
                let wx = x - span / 2.0 + (i as f64 + 0.5) * px;
                let wy = y + span / 2.0 - (j as f64 + 0.5) * px;
                let (cx, cy) = (a.origin[0] + wx, a.origin[1] + wy);
                let h = c.height_at(cx, cy);
                let ground = c.ground_at(cx, cy);
                let sea = if fine {
                    self.sea(wx, wy) > 0.5
                } else {
                    matches!(ground, Ground::Sea)
                };
                let col = if sea {
                    let t = (-h / 120.0).clamp(0.0, 1.0);
                    mix(SEA_SHALLOW, SEA_DEEP, t)
                } else {
                    match ground {
                        Ground::Lake => LAKE,
                        Ground::Land(b) => {
                            let base = LAND[b as usize];
                            // Light from the north-west: brighter on slopes facing it, darker away.
                            let d = px.max(200.0);
                            let gx = c.height_at(cx + d, cy) - c.height_at(cx - d, cy);
                            let gy = c.height_at(cx, cy + d) - c.height_at(cx, cy - d);
                            let shade = (1.0 + (gy - gx) / (2.0 * d) * 6.0).clamp(0.55, 1.6);
                            let lift = 1.0 + (h / c.genome.peak_m).clamp(0.0, 1.0) * 0.5;
                            base.map(|v| (v as f64 * shade * lift).min(255.0) as u8)
                        }
                        Ground::Sea => LAND[Biome::Meadow as usize],
                    }
                };
                out.extend(col);
            }
        }
        out
    }

    /// The middle of the continent, world m: where the map looks when it shows all of it.
    pub fn map_middle(&self) -> Option<[f64; 2]> {
        let a = self.atlas.as_ref()?;
        let half = crate::continent::SIZE / 2.0;
        Some([half - a.origin[0], half - a.origin[1]])
    }

    /// The marks over the map of the `span` m square round `(x, y)`: highways and the larger rivers (smaller ones
    /// as the map zooms in), cities with their names, and the towns, villages and hamlets once zoomed in enough to
    /// tell them apart. Empty outside the open world.
    pub fn map_marks(&self, x: f64, y: f64, span: f64) -> Vec<Mark> {
        let Some(a) = self.atlas.as_ref() else {
            return Vec::new();
        };
        let c = &a.continent;
        let o = a.origin;
        let w = |p: [f64; 2]| [p[0] - o[0], p[1] - o[1]];
        let mid = |cell: usize| {
            [
                (cell % N) as f64 * CELL + CELL / 2.0,
                (cell / N) as f64 * CELL + CELL / 2.0,
            ]
        };
        let half = span / 2.0 + CELL;
        let inside = |p: [f64; 2]| (p[0] - x).abs() < half && (p[1] - y).abs() < half;
        let mut out = Vec::new();
        // Rivers: every cell's water running on to the next, drawn where it has drained enough land for this zoom.
        let least = (span / 1_000_000.0 * 400.0).clamp(12.0, 400.0) as f32;
        let (cx0, cy0) = ((x - half + o[0]) / CELL, (y - half + o[1]) / CELL);
        let (cx1, cy1) = ((x + half + o[0]) / CELL, (y + half + o[1]) / CELL);
        for gy in (cy0.max(0.0) as usize)..(cy1.min(N as f64) as usize) {
            for gx in (cx0.max(0.0) as usize)..(cx1.min(N as f64) as usize) {
                let i = gy * N + gx;
                let to = c.down[i];
                if c.flow[i] < least || to == usize::MAX || !matches!(c.ground[i], Ground::Land(_))
                {
                    continue;
                }
                // Close up, the coast is the drive's own (bent): no river runs on over its sea.
                if span <= FINE_SPAN {
                    let p = w(mid(i));
                    if self.sea(p[0], p[1]) > 0.5 {
                        continue;
                    }
                }
                out.push(Mark {
                    kind: MarkKind::River,
                    a: w(mid(i)),
                    b: w(mid(to)),
                    size: c.flow[i] as f64,
                    name: String::new(),
                });
            }
        }
        for hw in &c.highways {
            let pts: Vec<[f64; 2]> = std::iter::once(c.cities[hw.a].pos)
                .chain(
                    hw.cells
                        .iter()
                        .map(|&(cx, cy)| mid(cy as usize * N + cx as usize)),
                )
                .chain(std::iter::once(c.cities[hw.b].pos))
                .map(w)
                .collect();
            for s in pts.windows(2) {
                if inside(s[0]) || inside(s[1]) {
                    out.push(Mark {
                        kind: MarkKind::Highway,
                        a: s[0],
                        b: s[1],
                        size: 1.0,
                        name: String::new(),
                    });
                }
            }
        }
        for city in &c.cities {
            let p = w(city.pos);
            if inside(p) {
                out.push(Mark {
                    kind: MarkKind::City,
                    a: p,
                    b: p,
                    size: city.size as f64,
                    name: city.name.clone(),
                });
            }
        }
        if span <= 120_000.0 {
            let lo = [x - half + o[0], y - half + o[1]];
            for s in settlements_in(c, lo[0], lo[1], lo[0] + 2.0 * half, lo[1] + 2.0 * half) {
                // Wide maps keep to the towns.
                if span > 40_000.0 && s.size != Size::Town {
                    continue;
                }
                let p = w(s.pos);
                out.push(Mark {
                    kind: MarkKind::Settlement,
                    a: p,
                    b: p,
                    size: s.size as u8 as f64,
                    name: s.name,
                });
            }
        }
        out
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    [0, 1, 2].map(|k| (a[k] as f64 + (b[k] as f64 - a[k] as f64) * t) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_shows_land_sea_and_the_first_city() {
        let e = Endless::world(1);
        let px = e.map_pixels(0.0, 0.0, 40_000.0, 64);
        assert_eq!(px.len(), 64 * 64 * 3);
        let marks = e.map_marks(0.0, 0.0, 40_000.0);
        let home = marks
            .iter()
            .find(|m| m.kind == MarkKind::City && m.a[0].hypot(m.a[1]) < 1.0)
            .expect("the first city is on the map");
        assert!(!home.name.is_empty());
        assert!(marks.iter().any(|m| m.kind == MarkKind::Highway));
        // The whole continent at once stays quick enough to draw.
        let t = std::time::Instant::now();
        let all = e.map_pixels(0.0, 0.0, 1_000_000.0, 200);
        assert_eq!(all.len(), 200 * 200 * 3);
        assert!(t.elapsed().as_secs_f64() < 2.0);
    }
}
