//! Stills of the free (CC0) assets in `assets/free/` drawn by our own renderer: each model on its own (a contact
//! sheet), then a few scenes built from them in the night look. Nothing here is wired into the game yet.
//!
//! ```text
//! cargo run --release -p apex-render --example asset_shots -- <out-dir> [gallery|town|circuit|alps|all]
//! ```
//!
//! Needs a GPU, or a software Vulkan driver such as lavapipe. Sources and licences: `assets/free/CREDITS.md`.

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};
use std::path::{Path, PathBuf};

use apex_render::atmosphere::{self, Conditions, Weather};
use apex_render::headless::Headless;
use apex_render::street::{StreetLamp, SODIUM};
use apex_render::*;
use glam::{Mat4, Quat, Vec3};

// ---------------------------------------------------------------------------------------------------------------
// A small glTF binary (.glb) reader: positions, normals, indices, node transforms, and colour from the material's
// base colour times its texture sampled at each vertex (Kenney models colour faces from one palette image, so a
// per-vertex sample is exact). Our renderer draws vertex colours, not textures.

struct Glb {
    json: serde_json::Value,
    bin: Vec<u8>,
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

impl Glb {
    fn open(path: &Path) -> Self {
        let b = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(&b[0..4], b"glTF", "{} is not a .glb", path.display());
        let jlen = u32_at(&b, 12) as usize;
        let json: serde_json::Value = serde_json::from_slice(&b[20..20 + jlen]).unwrap();
        let bo = 20 + jlen;
        let bin = if bo + 8 <= b.len() {
            let blen = u32_at(&b, bo) as usize;
            b[bo + 8..bo + 8 + blen].to_vec()
        } else {
            Vec::new()
        };
        Self { json, bin }
    }

    /// An accessor's values as floats, `n` components per element.
    fn floats(&self, idx: usize) -> (Vec<f32>, usize) {
        let a = &self.json["accessors"][idx];
        let count = a["count"].as_u64().unwrap() as usize;
        let n = match a["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            t => panic!("accessor type {t}"),
        };
        let ct = a["componentType"].as_u64().unwrap();
        let size = match ct {
            5126 | 5125 => 4,
            5123 | 5122 => 2,
            _ => 1,
        };
        let norm = a["normalized"].as_bool().unwrap_or(false);
        let v = &self.json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let off = v["byteOffset"].as_u64().unwrap_or(0) as usize
            + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let stride = v["byteStride"]
            .as_u64()
            .map(|s| s as usize)
            .unwrap_or(n * size);
        let mut out = Vec::with_capacity(count * n);
        for i in 0..count {
            for k in 0..n {
                let o = off + i * stride + k * size;
                let x = match ct {
                    5126 => f32::from_le_bytes(self.bin[o..o + 4].try_into().unwrap()),
                    5125 => u32_at(&self.bin, o) as f32,
                    5123 => {
                        let u = u16::from_le_bytes([self.bin[o], self.bin[o + 1]]) as f32;
                        if norm {
                            u / 65535.0
                        } else {
                            u
                        }
                    }
                    5121 => {
                        let u = self.bin[o] as f32;
                        if norm {
                            u / 255.0
                        } else {
                            u
                        }
                    }
                    _ => panic!("component type {ct}"),
                };
                out.push(x);
            }
        }
        (out, n)
    }

    fn indices(&self, idx: usize) -> Vec<u32> {
        let a = &self.json["accessors"][idx];
        let count = a["count"].as_u64().unwrap() as usize;
        let ct = a["componentType"].as_u64().unwrap();
        let v = &self.json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let off = v["byteOffset"].as_u64().unwrap_or(0) as usize
            + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        (0..count)
            .map(|i| match ct {
                5125 => u32_at(&self.bin, off + i * 4),
                5123 => {
                    u16::from_le_bytes([self.bin[off + i * 2], self.bin[off + i * 2 + 1]]) as u32
                }
                _ => self.bin[off + i] as u32,
            })
            .collect()
    }
}

fn node_matrix(n: &serde_json::Value) -> Mat4 {
    if let Some(m) = n["matrix"].as_array() {
        let v: Vec<f32> = m.iter().map(|x| x.as_f64().unwrap() as f32).collect();
        return Mat4::from_cols_slice(&v);
    }
    let f = |k: &str, d: &[f32]| -> Vec<f32> {
        n[k].as_array()
            .map(|a| a.iter().map(|x| x.as_f64().unwrap() as f32).collect())
            .unwrap_or_else(|| d.to_vec())
    };
    let t = f("translation", &[0.0; 3]);
    let r = f("rotation", &[0.0, 0.0, 0.0, 1.0]);
    let s = f("scale", &[1.0; 3]);
    Mat4::from_scale_rotation_translation(
        Vec3::new(s[0], s[1], s[2]),
        Quat::from_xyzw(r[0], r[1], r[2], r[3]),
        Vec3::new(t[0], t[1], t[2]),
    )
}

/// sRGB palette value to the linear colour our shaders light.
fn lin(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A .glb as one mesh in our Z-up metres (glTF is Y-up), its texture (if any) read from `palette`.
fn load_model(path: &Path, palette: &image::RgbaImage) -> MeshData {
    let g = Glb::open(path);
    let y_up_to_z_up = Mat4::from_rotation_x(FRAC_PI_2);
    let mut out = MeshData::default();
    let scene = g.json["scene"].as_u64().unwrap_or(0) as usize;
    let mut stack: Vec<(usize, Mat4)> = g.json["scenes"][scene]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n.as_u64().unwrap() as usize, y_up_to_z_up))
        .collect();
    while let Some((ni, parent)) = stack.pop() {
        let node = &g.json["nodes"][ni];
        let m = parent * node_matrix(node);
        if let Some(kids) = node["children"].as_array() {
            stack.extend(kids.iter().map(|k| (k.as_u64().unwrap() as usize, m)));
        }
        let Some(mi) = node["mesh"].as_u64() else {
            continue;
        };
        let nm = Mat4::from_mat3(glam::Mat3::from_mat4(m).inverse().transpose());
        for prim in g.json["meshes"][mi as usize]["primitives"]
            .as_array()
            .unwrap()
        {
            let at = &prim["attributes"];
            let (pos, _) = g.floats(at["POSITION"].as_u64().unwrap() as usize);
            let nrm = at["NORMAL"].as_u64().map(|i| g.floats(i as usize).0);
            let uv = at["TEXCOORD_0"].as_u64().map(|i| g.floats(i as usize).0);
            let mat = prim["material"]
                .as_u64()
                .map(|i| &g.json["materials"][i as usize]);
            let pbr = mat.map(|m| &m["pbrMetallicRoughness"]);
            let base: [f32; 4] = pbr
                .and_then(|p| p["baseColorFactor"].as_array())
                .map(|a| {
                    let v: Vec<f32> = a.iter().map(|x| x.as_f64().unwrap() as f32).collect();
                    [v[0], v[1], v[2], v[3]]
                })
                .unwrap_or([1.0; 4]);
            let textured = pbr.is_some_and(|p| p["baseColorTexture"].is_object());
            let count = pos.len() / 3;
            let first = out.vertices.len() as u32;
            for i in 0..count {
                let p = m.transform_point3(Vec3::new(pos[3 * i], pos[3 * i + 1], pos[3 * i + 2]));
                let n = nrm
                    .as_ref()
                    .map(|n| {
                        nm.transform_vector3(Vec3::new(n[3 * i], n[3 * i + 1], n[3 * i + 2]))
                            .normalize_or_zero()
                    })
                    .unwrap_or(Vec3::Z);
                let mut c = [base[0], base[1], base[2]];
                if let (true, Some(uv)) = (textured, uv.as_ref()) {
                    let (w, h) = palette.dimensions();
                    let u = uv[2 * i].rem_euclid(1.0);
                    let v = uv[2 * i + 1].rem_euclid(1.0);
                    let px = palette.get_pixel(
                        ((u * w as f32) as u32).min(w - 1),
                        ((v * h as f32) as u32).min(h - 1),
                    );
                    for k in 0..3 {
                        c[k] *= lin(px[k]);
                    }
                }
                out.vertices.push(Vertex {
                    pos: p.to_array(),
                    normal: n.to_array(),
                    color: c,
                });
            }
            match prim["indices"].as_u64() {
                Some(ix) => out
                    .indices
                    .extend(g.indices(ix as usize).into_iter().map(|i| first + i)),
                None => out.indices.extend(first..first + count as u32),
            }
        }
    }
    out
}

fn bounds(m: &MeshData) -> (Vec3, Vec3) {
    m.vertices.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(lo, hi), v| (lo.min(Vec3::from(v.pos)), hi.max(Vec3::from(v.pos))),
    )
}

// ---------------------------------------------------------------------------------------------------------------
// The kit: every model, scaled to metres. City tiles are 1 unit square (we make them 14 m), racing tiles 10 units
// (20 m), the platformer's grass tufts life size at 2x.

struct Kit {
    ids: HashMap<String, (MeshId, Vec3, Vec3)>,
    order: Vec<(String, String)>,
}

impl Kit {
    fn load(gpu: &mut Headless, root: &Path) -> Self {
        let mut ids = HashMap::new();
        let mut order = Vec::new();
        for (dir, scale) in [("city", 14.0f32), ("racing", 2.0), ("nature", 2.0)] {
            let d = root.join("kenney").join(dir);
            let palette = image::open(d.join("colormap.png")).unwrap().to_rgba8();
            let mut files: Vec<PathBuf> = std::fs::read_dir(&d)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "glb"))
                .collect();
            files.sort();
            for f in files {
                let name = f.file_stem().unwrap().to_string_lossy().to_string();
                let mut mesh = MeshData::default();
                mesh.append(
                    &load_model(&f, &palette),
                    Mat4::from_scale(Vec3::splat(scale)),
                );
                let (lo, hi) = bounds(&mesh);
                let id = gpu.renderer.add_mesh(&gpu.device, &mesh);
                eprintln!("{dir}/{name}: {} tris", mesh.indices.len() / 3);
                ids.insert(name.clone(), (id, lo, hi));
                order.push((dir.to_string(), name));
            }
        }
        Self { ids, order }
    }

    fn item(&self, name: &str, at: Vec3, turn: f32) -> DrawItem {
        let (mesh, ..) = self.ids[name];
        DrawItem {
            mesh,
            model: Mat4::from_rotation_translation(Quat::from_rotation_z(turn), at),
            color: [1.0; 4],
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------

fn look(clock: Option<f32>) -> (StyleDials, atmosphere::Atmosphere) {
    let preset = StyleDials::preset("nightrun").unwrap();
    atmosphere::apply(
        &preset,
        &Conditions {
            clock,
            ..Conditions::new(None, Weather::Clear)
        },
    )
}

fn save(out: &Path, name: &str, px: &[u8], w: u32, h: u32) {
    image::save_buffer(
        out.join(format!("{name}.png")),
        px,
        w,
        h,
        image::ExtendedColorType::Rgba8,
    )
    .unwrap();
    eprintln!("wrote {name}.png");
}

fn ground(boxes: MeshId, centre: Vec3, size: f32, color: [f32; 3]) -> DrawItem {
    DrawItem {
        mesh: boxes,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(size, size, 0.2),
            Quat::IDENTITY,
            centre - Vec3::Z * 0.1,
        ),
        color: [color[0], color[1], color[2], 1.0],
    }
}

struct Car {
    dims: CarDims,
    meshes: CarMeshes,
}

impl Car {
    fn items(&self, at: Vec3, heading: f32, out: &mut Vec<DrawItem>) {
        let d = &self.dims;
        let wheel = |x: f32, y: f32| WheelPose {
            centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
            spin: 0.0,
            steer: 0.0,
        };
        let (front, rear, half) = (d.cg_to_front, d.cg_to_front - d.wheelbase, d.width * 0.43);
        let pose = CarPose {
            position: at + Vec3::Z * d.cg_height,
            rotation: Quat::from_rotation_z(heading),
            wheels: [
                wheel(front, half),
                wheel(front, -half),
                wheel(rear, half),
                wheel(rear, -half),
            ],
            ground_z: at.z,
        };
        out.extend(car_items(d, &pose, &CarLook::default(), &self.meshes));
    }

    fn lamp(&self, at: Vec3, heading: f32, atmo: &atmosphere::Atmosphere) -> Option<Lamp> {
        let fwd = Vec3::new(heading.cos(), heading.sin(), 0.0);
        atmo.headlights.then_some(Lamp {
            position: at + fwd * 2.0 + Vec3::Z * 0.5,
            direction: (fwd - Vec3::Z * 0.06).normalize(),
            strength: atmo.lamps,
        })
    }
}

fn lamp_at(head: Vec3) -> StreetLamp {
    StreetLamp {
        foot: Vec3::new(head.x, head.y, 0.0),
        head,
        color: SODIUM,
        reach: street::LAMP_REACH * 1.4,
    }
}

// ---------------------------------------------------------------------------------------------------------------

/// Every model on its own, from three quarters above, under a lamp at dusk, for the contact sheet.
fn gallery(gpu: &mut Headless, kit: &Kit, boxes: MeshId, out: &Path) {
    // In the daytime look, so every model reads clearly; the scenes are at night.
    let (style, atmo) = atmosphere::apply(
        &StyleDials::preset("arcade").unwrap(),
        &Conditions::new(None, Weather::Clear),
    );
    for (dir, name) in &kit.order {
        let (_, lo, hi) = kit.ids[name.as_str()];
        let c = (lo + hi) * 0.5;
        let r = ((hi - lo).length() * 0.5).max(1.0);
        let mut items = vec![ground(
            boxes,
            Vec3::new(c.x, c.y, lo.z),
            r * 12.0,
            [0.16, 0.17, 0.18],
        )];
        items.push(kit.item(name, Vec3::ZERO, 0.0));
        let dir3 = Vec3::new(-1.0, -1.25, 0.85).normalize();
        let camera = Camera {
            eye: c + dir3 * r * 2.6,
            target: c,
            near: 0.1,
            far: r * 40.0 + 200.0,
            fov_scale: 1.0,
        };
        let lights = street::nearest_lights(
            &[
                lamp_at(c + Vec3::new(-r * 1.2, -r * 0.6, r * 1.4)),
                lamp_at(c + Vec3::new(r * 1.3, r * 0.4, r * 1.1)),
            ],
            c,
            1.0,
        );
        let scene = Scene {
            camera,
            items,
            atmosphere: atmo,
            street_lights: lights,
            ..Default::default()
        };
        let (w, h) = (640, 400);
        let (px, _) = gpu.render(w, h, &scene, &style);
        save(out, &format!("gallery-{dir}-{name}"), &px, w, h);
    }
}

/// A night town block from the city kit: a road cross with lamp posts, houses, a garage, a fountain square, trees.
fn town(gpu: &mut Headless, kit: &Kit, car: &Car, boxes: MeshId, out: &Path) {
    const T: f32 = 14.0;
    let mut items = vec![ground(boxes, Vec3::ZERO, 400.0, [0.10, 0.13, 0.09])];
    let mut lamps = Vec::new();
    let houses = [
        "building-small-a",
        "building-small-b",
        "building-small-c",
        "building-small-d",
        "building-garage",
    ];
    let mut rng = 7u32;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng
    };
    let n = 6i32;
    for i in -n..=n {
        for j in -n..=n {
            let at = Vec3::new(i as f32 * T, j as f32 * T, 0.0);
            let road_x = i % 4 == 0; // a street running along y
            let road_y = j % 4 == 0; // a street running along x
            let r = next();
            match (road_x, road_y) {
                (true, true) => items.push(kit.item("road-intersection", at, 0.0)),
                (true, false) | (false, true) => {
                    // The kit's straight runs along +y at turn 0.
                    let turn = if road_x { 0.0 } else { FRAC_PI_2 };
                    let lit = (i + j).rem_euclid(2) == 0;
                    items.push(kit.item(
                        if lit {
                            "road-straight-lightposts"
                        } else {
                            "road-straight"
                        },
                        at,
                        turn,
                    ));
                    if lit {
                        let side = if road_x { Vec3::X } else { Vec3::Y };
                        for s in [-1.0f32, 1.0] {
                            lamps.push(lamp_at(at + side * s * T * 0.3 + Vec3::Z * 7.3));
                        }
                    }
                }
                _ => {
                    // Face the nearest street.
                    let di = (i.rem_euclid(4)).min(4 - i.rem_euclid(4));
                    let dj = (j.rem_euclid(4)).min(4 - j.rem_euclid(4));
                    let turn = if di <= dj {
                        if i.rem_euclid(4) <= 2 {
                            -FRAC_PI_2
                        } else {
                            FRAC_PI_2
                        }
                    } else if j.rem_euclid(4) <= 2 {
                        PI
                    } else {
                        0.0
                    };
                    let name = if i.abs() <= 1 && j.abs() <= 1 && (i, j) == (1, 1) {
                        "pavement-fountain"
                    } else if r % 7 == 0 {
                        "grass-trees-tall"
                    } else if r % 7 == 1 {
                        "grass-trees"
                    } else {
                        houses[(r as usize / 7) % houses.len()]
                    };
                    items.push(kit.item("pavement", at, 0.0));
                    items.push(kit.item(name, at, turn));
                }
            }
        }
    }
    let (style, atmo) = look(None);
    let heading = FRAC_PI_2;
    let car_at = Vec3::new(0.0, -2.0 * T, 0.06) + Vec3::X * 1.8;
    car.items(car_at, heading, &mut items);
    let fwd = Vec3::new(heading.cos(), heading.sin(), 0.0);
    let shots = [
        ("town-chase", Camera::chase(car_at, fwd, 7.5, 2.4)),
        (
            "town-low",
            Camera {
                eye: car_at + fwd * 6.0 + Vec3::new(-3.0, 0.0, 0.6),
                target: car_at - fwd * 4.0 + Vec3::Z,
                ..Camera::chase(car_at, fwd, 7.5, 2.4)
            },
        ),
        (
            "town-above",
            Camera {
                eye: car_at + Vec3::new(-70.0, -60.0, 60.0),
                target: car_at + fwd * 30.0,
                ..Camera::chase(car_at, fwd, 7.5, 2.4)
            },
        ),
    ];
    for (name, camera) in shots {
        let focus = camera.target;
        let scene = Scene {
            camera,
            items: items.clone(),
            atmosphere: atmo,
            lamp: car.lamp(car_at, heading, &atmo),
            street_lights: street::nearest_lights(&lamps, focus, atmo.street.max(1.0)),
            ..Default::default()
        };
        let (w, h) = (1920, 1080);
        gpu.render(w, h, &scene, &style);
        let (px, _) = gpu.render(w, h, &scene, &style);
        save(out, name, &px, w, h);
    }
}

/// A small circuit from the racing kit: straights and corners in a loop, a start arch, tents and forest round it.
fn circuit(
    gpu: &mut Headless,
    kit: &Kit,
    car: &Car,
    boxes: MeshId,
    out: &Path,
    clock: Option<f32>,
    tag: &str,
) {
    const T: f32 = 20.0;
    let mut items = vec![ground(
        boxes,
        Vec3::new(40.0, 30.0, 0.0),
        600.0,
        [0.12, 0.2, 0.1],
    )];
    // A 6 x 4 tile loop, corner tiles at the four corners.
    let (w, h) = (6i32, 4i32);
    let mut on_track = std::collections::HashSet::new();
    for i in 0..w {
        for j in 0..h {
            let edge_i = i == 0 || i == w - 1;
            let edge_j = j == 0 || j == h - 1;
            if !(edge_i || edge_j) {
                continue;
            }
            on_track.insert((i, j));
            let at = Vec3::new(i as f32 * T, j as f32 * T, 0.0);
            // The kit's track pieces are kerbs and barriers only, meant to sit on a surface: lay asphalt under them.
            items.push(ground(boxes, at + Vec3::Z * 0.01, T, [0.07, 0.07, 0.075]));
            if edge_i && edge_j {
                // Corner: at turn 0 the kit's corner joins the tile's -y and -x sides.
                let turn = match (i == 0, j == 0) {
                    (true, true) => PI,
                    (false, true) => -FRAC_PI_2,
                    (false, false) => 0.0,
                    (true, false) => FRAC_PI_2,
                };
                items.push(kit.item("track-corner", at, turn));
            } else {
                let name = if (i, j) == (2, 0) {
                    "track-finish"
                } else {
                    "track-straight"
                };
                // Straights run along +y at turn 0.
                let turn = if edge_j { FRAC_PI_2 } else { 0.0 };
                items.push(kit.item(name, at, turn));
            }
        }
    }
    for i in -3..w + 3 {
        for j in -3..h + 3 {
            if on_track.contains(&(i, j)) {
                continue;
            }
            let at = Vec3::new(i as f32 * T, j as f32 * T, 0.0);
            let inside = i > 0 && i < w - 1 && j > 0 && j < h - 1;
            let name = if inside {
                if (i + j) % 2 == 0 {
                    "decoration-tents"
                } else {
                    "decoration-empty"
                }
            } else if j == -1 && (1..w - 1).contains(&i) {
                "track-tents"
            } else {
                "decoration-forest"
            };
            let turn = ((i * 7 + j * 3).rem_euclid(4)) as f32 * FRAC_PI_2;
            items.push(kit.item(name, at, if name == "track-tents" { PI } else { turn }));
        }
    }
    let (mut style, atmo) = look(clock);
    style.fog_density *= 0.35;
    let heading = 0.0;
    let car_at = Vec3::new(1.4 * T, -2.0, 0.02);
    car.items(car_at, heading, &mut items);
    let lamps: Vec<StreetLamp> = (0..w)
        .map(|i| lamp_at(Vec3::new(i as f32 * T, -T * 0.55, 7.0)))
        .chain((0..w).map(|i| lamp_at(Vec3::new(i as f32 * T, (h - 1) as f32 * T + T * 0.55, 7.0))))
        .collect();
    let fwd = Vec3::X;
    let shots = [
        ("chase", Camera::chase(car_at, fwd, 7.5, 2.4)),
        (
            "above",
            Camera {
                eye: Vec3::new(-60.0, -110.0, 90.0),
                target: Vec3::new(50.0, 30.0, 0.0),
                ..Camera::chase(car_at, fwd, 7.5, 2.4)
            },
        ),
    ];
    for (name, camera) in shots {
        let scene = Scene {
            camera,
            items: items.clone(),
            atmosphere: atmo,
            lamp: car.lamp(car_at, heading, &atmo),
            street_lights: street::nearest_lights(&lamps, car_at, atmo.street.max(0.8)),
            ..Default::default()
        };
        let (pw, ph) = (1920, 1080);
        gpu.render(pw, ph, &scene, &style);
        let (px, _) = gpu.render(pw, ph, &scene, &style);
        save(out, &format!("circuit-{name}-{tag}"), &px, pw, ph);
    }
}

/// Real terrain: elevation tiles round Zermatt and the Matterhorn (AWS Terrain Tiles, terrarium encoding), as a
/// mesh coloured by height and slope, with the racing kit's forest tiles scattered on the gentle low slopes.
fn alps(gpu: &mut Headless, kit: &Kit, root: &Path, out: &Path) {
    // 3 x 3 zoom-12 tiles, x 2134-2136, y 1456-1458: 768 px square.
    let (x0, y0) = (2134u32, 1456u32);
    let n = 768usize;
    let mut hgt = vec![0f32; n * n];
    for tx in 0..3u32 {
        for ty in 0..3u32 {
            let img = image::open(root.join(format!("terrain/alps/t_{}_{}.png", x0 + tx, y0 + ty)))
                .unwrap()
                .to_rgb8();
            for (px, py, p) in img.enumerate_pixels() {
                let h = p[0] as f32 * 256.0 + p[1] as f32 + p[2] as f32 / 256.0 - 32768.0;
                hgt[(ty as usize * 256 + py as usize) * n + tx as usize * 256 + px as usize] = h;
            }
        }
    }
    // Metres per pixel at zoom 12 and 46 degrees north.
    let lat = 45.99f32.to_radians();
    let mpp = 40_075_016.0 * lat.cos() / (4096.0 * 256.0);
    // Use the middle 512 px at every 2nd pixel: 256 x 256 grid, ~13.7 km square.
    let (crop0, step, g) = (128usize, 2usize, 257usize);
    let cell = mpp * step as f32;
    let at = |gx: usize, gy: usize| {
        hgt[(crop0 + gy * step).min(n - 1) * n + (crop0 + gx * step).min(n - 1)]
    };
    let base = (0..g * g)
        .map(|k| at(k % g, k / g))
        .fold(f32::MAX, f32::min);
    let half = cell * (g - 1) as f32 * 0.5;
    let mut mesh = MeshData::default();
    let mut forests = Vec::new();
    for gy in 0..g {
        for gx in 0..g {
            let z = at(gx, gy) - base;
            // Image rows run south; our +y is north.
            let p = Vec3::new(gx as f32 * cell - half, half - gy as f32 * cell, z);
            let dx = (at((gx + 1).min(g - 1), gy) - at(gx.saturating_sub(1), gy)) / (2.0 * cell);
            let dy = -(at(gx, (gy + 1).min(g - 1)) - at(gx, gy.saturating_sub(1))) / (2.0 * cell);
            let nrm = Vec3::new(-dx, -dy, 1.0).normalize();
            let h = z + base;
            let slope = 1.0 - nrm.z; // 0 flat
            let grass = [0.13, 0.2, 0.08];
            let pine = [0.06, 0.12, 0.06];
            let rock = [0.25, 0.24, 0.23];
            let snow = [0.85, 0.88, 0.92];
            let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
                let t = t.clamp(0.0, 1.0);
                [
                    a[0] + (b[0] - a[0]) * t,
                    a[1] + (b[1] - a[1]) * t,
                    a[2] + (b[2] - a[2]) * t,
                ]
            };
            let mut c = mix(grass, pine, (h - 1500.0) / 400.0);
            c = mix(c, rock, ((h - 2200.0) / 300.0).max((slope - 0.25) * 5.0));
            c = mix(c, snow, (h - 2900.0) / 250.0 - (slope - 0.35) * 4.0);
            mesh.vertices.push(Vertex {
                pos: p.to_array(),
                normal: nrm.to_array(),
                color: c,
            });
            if gx % 2 == 0
                && gy % 2 == 0
                && h < 2150.0
                && slope < 0.12
                && (gx * 31 + gy * 17) % 5 != 0
            {
                forests.push((p, ((gx * 7 + gy * 13) % 4) as f32 * FRAC_PI_2));
            }
        }
    }
    for gy in 0..g - 1 {
        for gx in 0..g - 1 {
            let a = (gy * g + gx) as u32;
            let (b, c, d) = (a + 1, a + g as u32 + 1, a + g as u32);
            // Counter-clockwise from above: rows run towards -y.
            mesh.indices.extend([a, d, c, a, c, b]);
        }
    }
    let terrain = gpu.renderer.add_mesh(&gpu.device, &mesh);
    eprintln!(
        "terrain {} tris, base {base:.0} m, {} forest tiles",
        mesh.indices.len() / 3,
        forests.len()
    );
    let mut items = vec![DrawItem {
        mesh: terrain,
        model: Mat4::IDENTITY,
        color: [1.0; 4],
    }];
    for (p, turn) in &forests {
        items.push(kit.item("decoration-forest", *p - Vec3::Z * 0.3, *turn));
    }
    // The Matterhorn's summit: the highest point in the crop.
    let (mut peak, mut top) = (Vec3::ZERO, f32::MIN);
    for v in &mesh.vertices {
        if v.pos[2] > top {
            top = v.pos[2];
            peak = Vec3::from(v.pos);
        }
    }
    eprintln!("peak {:.0} m at {peak:?}", top + base);
    // From the valley floor north-east of the peak (Zermatt side), looking up at it.
    let ground_at = |x: f32, y: f32| {
        let gx = ((x + half) / cell).round().clamp(0.0, (g - 1) as f32) as usize;
        let gy = ((half - y) / cell).round().clamp(0.0, (g - 1) as f32) as usize;
        at(gx, gy) - base
    };
    let views = [
        (
            "valley",
            Vec3::new(peak.x + 3800.0, peak.y + 4200.0, 0.0),
            60.0,
        ),
        (
            "ridge",
            Vec3::new(peak.x - 2600.0, peak.y + 3000.0, 0.0),
            250.0,
        ),
    ];
    for (clock, tag) in [(Some(19.3), "dusk"), (None, "night")] {
        let (mut style, atmo) = look(clock);
        // The look's fog is tuned for a few hundred metres of road; these views span kilometres.
        style.fog_density = 0.00008;
        for (name, eye, lift) in views {
            let eye = Vec3::new(eye.x, eye.y, ground_at(eye.x, eye.y) + lift);
            let camera = Camera {
                eye,
                target: peak - Vec3::Z * 900.0,
                near: 1.0,
                far: 30_000.0,
                fov_scale: 1.0,
            };
            let scene = Scene {
                camera,
                items: items.clone(),
                atmosphere: atmo,
                ..Default::default()
            };
            let (w, h) = (1920, 1080);
            gpu.render(w, h, &scene, &style);
            let (px, _) = gpu.render(w, h, &scene, &style);
            save(out, &format!("alps-{name}-{tag}"), &px, w, h);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("asset-shots"));
    let what = args.get(1).map(String::as_str).unwrap_or("all");
    std::fs::create_dir_all(&out).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = repo.join("assets/free");
    let mut gpu = Headless::new().expect("no GPU adapter found");
    let kit = Kit::load(&mut gpu, &root);
    let boxes = gpu.renderer.box_mesh();
    let spec = apex_spec::parse_vehicle(
        &std::fs::read_to_string(repo.join("vehicles/f1-2025.json")).unwrap(),
    )
    .unwrap();
    let dims = CarDims::from_spec(&spec).unwrap();
    let meshes = CarMeshes::new(&mut gpu.renderer, &gpu.device, &dims);
    let car = Car { dims, meshes };
    let all = what == "all";
    if all || what == "gallery" {
        gallery(&mut gpu, &kit, boxes, &out);
    }
    if all || what == "town" {
        town(&mut gpu, &kit, &car, boxes, &out);
    }
    if all || what == "circuit" {
        circuit(&mut gpu, &kit, &car, boxes, &out, Some(19.3), "dusk");
        circuit(&mut gpu, &kit, &car, boxes, &out, None, "night");
    }
    if all || what == "alps" {
        alps(&mut gpu, &kit, &root, &out);
    }
}
