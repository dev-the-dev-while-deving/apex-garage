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
// A small glTF reader (.glb, or .gltf with its .bin beside it): positions, normals, indices, node transforms, and a
// colour per vertex from the material's base colour times the vertex colour (COLOR_0) times the base colour texture
// sampled at the vertex (palette-textured kits such as Kenney's and KayKit's colour faces from one image, so a
// per-vertex sample is exact). Our renderer draws vertex colours, not textures.

struct Gltf {
    json: serde_json::Value,
    buffers: Vec<Vec<u8>>,
    dir: PathBuf,
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

impl Gltf {
    fn open(path: &Path) -> Self {
        let b = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let dir = path.parent().unwrap().to_path_buf();
        let (json, glb_bin): (serde_json::Value, Option<Vec<u8>>) = if &b[0..4] == b"glTF" {
            let jlen = u32_at(&b, 12) as usize;
            let json = serde_json::from_slice(&b[20..20 + jlen]).unwrap();
            let bo = 20 + jlen;
            let bin = (bo + 8 <= b.len()).then(|| {
                let blen = u32_at(&b, bo) as usize;
                b[bo + 8..bo + 8 + blen].to_vec()
            });
            (json, bin)
        } else {
            (serde_json::from_slice(&b).unwrap(), None)
        };
        let mut glb_bin = glb_bin;
        let buffers = json["buffers"]
            .as_array()
            .map(|bs| {
                bs.iter()
                    .map(|buf| match buf["uri"].as_str() {
                        Some(uri) if !uri.starts_with("data:") => {
                            std::fs::read(dir.join(uri)).unwrap_or_default()
                        }
                        _ => glb_bin.take().unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { json, buffers, dir }
    }

    fn view(&self, idx: usize) -> (&[u8], usize, Option<usize>) {
        let v = &self.json["bufferViews"][idx];
        let buf = &self.buffers[v["buffer"].as_u64().unwrap_or(0) as usize];
        let off = v["byteOffset"].as_u64().unwrap_or(0) as usize;
        let len = v["byteLength"].as_u64().unwrap_or(0) as usize;
        (
            &buf[off.min(buf.len())..(off + len).min(buf.len())],
            off,
            v["byteStride"].as_u64().map(|s| s as usize),
        )
    }

    /// An accessor's values as floats (normalised integers scaled to 0-1), `n` components per element.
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
        let Some(vi) = a["bufferView"].as_u64() else {
            return (vec![0.0; count * n], n);
        };
        let (bytes, _, stride) = self.view(vi as usize);
        let off = a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let stride = stride.unwrap_or(n * size);
        let mut out = Vec::with_capacity(count * n);
        for i in 0..count {
            for k in 0..n {
                let o = off + i * stride + k * size;
                let x = match ct {
                    5126 => f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()),
                    5125 => u32_at(bytes, o) as f32,
                    5123 => {
                        let u = u16::from_le_bytes([bytes[o], bytes[o + 1]]) as f32;
                        if norm {
                            u / 65535.0
                        } else {
                            u
                        }
                    }
                    5122 => {
                        let u = i16::from_le_bytes([bytes[o], bytes[o + 1]]) as f32;
                        if norm {
                            (u / 32767.0).max(-1.0)
                        } else {
                            u
                        }
                    }
                    5121 => {
                        let u = bytes[o] as f32;
                        if norm {
                            u / 255.0
                        } else {
                            u
                        }
                    }
                    5120 => {
                        let u = bytes[o] as i8 as f32;
                        if norm {
                            (u / 127.0).max(-1.0)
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
        self.floats(idx).0.into_iter().map(|x| x as u32).collect()
    }

    /// The image a texture shows, from a file beside the model or from inside the binary.
    fn texture(&self, tex: usize) -> Option<image::RgbaImage> {
        let src = self.json["textures"][tex]["source"].as_u64()?;
        let img = &self.json["images"][src as usize];
        let bytes = if let Some(uri) = img["uri"].as_str() {
            let uri = uri.replace("%20", " ");
            let name = Path::new(&uri).file_name()?;
            std::fs::read(self.dir.join(&uri))
                .or_else(|_| std::fs::read(self.dir.join("Textures").join(name)))
                .or_else(|_| std::fs::read(self.dir.join(name)))
                .ok()?
        } else {
            self.view(img["bufferView"].as_u64()? as usize).0.to_vec()
        };
        image::load_from_memory(&bytes).ok().map(|i| i.to_rgba8())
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

/// sRGB texel to the linear colour our shaders light.
fn lin(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A glTF model as one mesh in our Z-up frame (glTF is Y-up), in the model's own units.
fn load_model(path: &Path) -> MeshData {
    let g = Gltf::open(path);
    let y_up_to_z_up = Mat4::from_rotation_x(FRAC_PI_2);
    let mut textures: HashMap<usize, Option<image::RgbaImage>> = HashMap::new();
    let mut out = MeshData::default();
    let scene = g.json["scene"].as_u64().unwrap_or(0) as usize;
    let roots: Vec<usize> = match g.json["scenes"][scene]["nodes"].as_array() {
        Some(a) => a.iter().map(|n| n.as_u64().unwrap() as usize).collect(),
        None => (0..g.json["nodes"].as_array().map_or(0, |a| a.len())).collect(),
    };
    let mut stack: Vec<(usize, Mat4)> = roots.into_iter().map(|n| (n, y_up_to_z_up)).collect();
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
        let flip = glam::Mat3::from_mat4(m).determinant() < 0.0;
        for prim in g.json["meshes"][mi as usize]["primitives"]
            .as_array()
            .unwrap()
        {
            if prim["mode"].as_u64().unwrap_or(4) != 4 {
                continue; // triangles only
            }
            let at = &prim["attributes"];
            let (pos, _) = g.floats(at["POSITION"].as_u64().unwrap() as usize);
            let nrm = at["NORMAL"].as_u64().map(|i| g.floats(i as usize).0);
            let col = at["COLOR_0"].as_u64().map(|i| g.floats(i as usize));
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
            let emissive: [f32; 3] = mat
                .and_then(|m| m["emissiveFactor"].as_array())
                .map(|a| {
                    let v: Vec<f32> = a.iter().map(|x| x.as_f64().unwrap() as f32).collect();
                    [v[0], v[1], v[2]]
                })
                .unwrap_or([0.0; 3]);
            let tex = pbr
                .and_then(|p| p["baseColorTexture"]["index"].as_u64())
                .map(|t| t as usize);
            let uv_set = pbr
                .and_then(|p| p["baseColorTexture"]["texCoord"].as_u64())
                .unwrap_or(0);
            let uv = at[format!("TEXCOORD_{uv_set}")]
                .as_u64()
                .map(|i| g.floats(i as usize).0);
            let image =
                tex.and_then(|t| textures.entry(t).or_insert_with(|| g.texture(t)).as_ref());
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
                if let Some((cv, k)) = col.as_ref() {
                    // Vertex colours here carry baked shading for unlit retro renderers; our renderer lights them
                    // again, so lift them part way back.
                    for j in 0..3 {
                        c[j] *= cv[k * i + j].max(0.0).powf(0.6);
                    }
                }
                // A small tiling texture (detail such as wood grain or brick) can't be sampled per vertex: its UVs
                // run across whole faces. Use its average colour instead. Big images are palettes: sample them.
                if let Some(img) = image.filter(|i| i.width() < 256) {
                    let n = (img.width() * img.height()).max(1) as f32;
                    let mut m = [0f32; 3];
                    for px in img.pixels() {
                        for j in 0..3 {
                            m[j] += lin(px[j]) / n;
                        }
                    }
                    for j in 0..3 {
                        c[j] *= m[j];
                    }
                } else if let (Some(img), Some(uv)) = (image, uv.as_ref()) {
                    let (w, h) = img.dimensions();
                    let u = uv[2 * i].rem_euclid(1.0);
                    let v = uv[2 * i + 1].rem_euclid(1.0);
                    let px = img.get_pixel(
                        ((u * w as f32) as u32).min(w - 1),
                        ((v * h as f32) as u32).min(h - 1),
                    );
                    for j in 0..3 {
                        c[j] *= lin(px[j]);
                    }
                }
                for j in 0..3 {
                    c[j] = (c[j] + emissive[j]).min(4.0);
                }
                out.vertices.push(Vertex {
                    pos: p.to_array(),
                    normal: n.to_array(),
                    color: c,
                });
            }
            let mut idx: Vec<u32> = match prim["indices"].as_u64() {
                Some(ix) => g.indices(ix as usize),
                None => (0..count as u32).collect(),
            };
            if flip {
                for t in idx.chunks_mut(3) {
                    t.swap(1, 2);
                }
            }
            out.indices.extend(idx.into_iter().map(|i| first + i));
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
            let mut files: Vec<PathBuf> = std::fs::read_dir(&d)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "glb"))
                .collect();
            files.sort();
            for f in files {
                let name = f.file_stem().unwrap().to_string_lossy().to_string();
                let mut mesh = MeshData::default();
                mesh.append(&load_model(&f), Mat4::from_scale(Vec3::splat(scale)));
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

/// Every model under `lib` (one folder per pack, searched all the way down): a thumbnail each in the day look, in
/// `<out>/<pack>/`, and a line per model in `<out>/sizes.tsv` (pack, model, triangles, size x y z in the model's units).
fn library(gpu: &mut Headless, boxes: MeshId, lib: &Path, out: &Path) {
    let (style, atmo) = atmosphere::apply(
        &StyleDials::preset("arcade").unwrap(),
        &Conditions::new(None, Weather::Clear),
    );
    let mut tsv = String::new();
    let mut packs: Vec<PathBuf> = std::fs::read_dir(lib)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    packs.sort();
    for pack in packs {
        let pname = pack.file_name().unwrap().to_string_lossy().to_string();
        let mut files = Vec::new();
        let mut dirs = vec![pack.clone()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|e| e == "glb" || e == "gltf") {
                    files.push(p);
                }
            }
        }
        files.sort();
        std::fs::create_dir_all(out.join(&pname)).unwrap();
        for f in files {
            let rel = f.strip_prefix(&pack).unwrap().with_extension("");
            let name = rel.to_string_lossy().replace('/', "~");
            let mesh = std::panic::catch_unwind(|| load_model(&f));
            let Ok(mesh) = mesh else {
                eprintln!("skip {pname}/{name}: could not read");
                continue;
            };
            if mesh.indices.is_empty() {
                continue;
            }
            let (lo, hi) = bounds(&mesh);
            let size = hi - lo;
            tsv += &format!(
                "{pname}\t{name}\t{}\t{:.3}\t{:.3}\t{:.3}\n",
                mesh.indices.len() / 3,
                size.x,
                size.y,
                size.z
            );
            let id = gpu.renderer.add_mesh(&gpu.device, &mesh);
            let c = (lo + hi) * 0.5;
            let r = ((hi - lo).length() * 0.5).max(1e-3);
            // Shoot at a standard size: scale the model so its bounding sphere is 3 m across.
            let k = 1.5 / r;
            let items = vec![
                ground(
                    boxes,
                    Vec3::new(0.0, 0.0, (lo.z - c.z) * k),
                    40.0,
                    [0.16, 0.17, 0.18],
                ),
                DrawItem {
                    mesh: id,
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::splat(k),
                        Quat::IDENTITY,
                        -c * k,
                    ),
                    color: [1.0; 4],
                },
            ];
            let dir3 = Vec3::new(-1.0, -1.25, 0.85).normalize();
            let scene = Scene {
                camera: Camera {
                    eye: dir3 * 1.5 * 2.6,
                    target: Vec3::ZERO,
                    near: 0.05,
                    far: 200.0,
                    fov_scale: 1.0,
                },
                items,
                atmosphere: atmo,
                ..Default::default()
            };
            let (w, h) = (384, 240);
            let (px, _) = gpu.render(w, h, &scene, &style);
            image::save_buffer(
                out.join(&pname).join(format!("{name}.png")),
                &px,
                w,
                h,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        }
        eprintln!("pack {pname} done");
        std::fs::write(out.join("sizes.tsv"), &tsv).unwrap();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Night scenes built from the wider library (`library` folder of packs): a downtown avenue, a country road with a
// level crossing and a tunnel, and a container harbour.

struct Lib {
    root: PathBuf,
    meshes: HashMap<String, MeshId>,
}

impl Lib {
    /// A model by "pack/name" (the file stem), scaled to metres.
    fn get(&mut self, gpu: &mut Headless, key: &str, scale: f32) -> MeshId {
        let k = format!("{key}@{scale}");
        if let Some(id) = self.meshes.get(&k) {
            return *id;
        }
        let f = self.find(key);
        let mut mesh = MeshData::default();
        mesh.append(&load_model(&f), Mat4::from_scale(Vec3::splat(scale)));
        let id = gpu.renderer.add_mesh(&gpu.device, &mesh);
        self.meshes.insert(k, id);
        id
    }

    /// The file of a model by "pack/name".
    fn find(&self, key: &str) -> PathBuf {
        let (pack, name) = key.split_once('/').unwrap();
        let dir = self.root.join(pack);
        let mut found = None;
        let mut dirs = vec![dir];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.file_stem().is_some_and(|s| s == name)
                    && p.extension().is_some_and(|e| e == "glb" || e == "gltf")
                {
                    found = Some(p);
                }
            }
        }
        found.unwrap_or_else(|| panic!("no model {key}"))
    }

    fn put(
        &mut self,
        gpu: &mut Headless,
        key: &str,
        scale: f32,
        at: Vec3,
        turn: f32,
        out: &mut Vec<DrawItem>,
    ) {
        let mesh = self.get(gpu, key, scale);
        out.push(DrawItem {
            mesh,
            model: Mat4::from_rotation_translation(Quat::from_rotation_z(turn), at),
            color: [1.0; 4],
        });
    }
}

fn slab(boxes: MeshId, centre: Vec3, size: Vec3, color: [f32; 3]) -> DrawItem {
    DrawItem {
        mesh: boxes,
        model: Mat4::from_scale_rotation_translation(
            size,
            Quat::IDENTITY,
            centre - Vec3::Z * size.z * 0.5,
        ),
        color: [color[0], color[1], color[2], 1.0],
    }
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 % 100_000) as f32 / 100_000.0
    }
}

#[allow(clippy::too_many_arguments)]
fn shoot(
    gpu: &mut Headless,
    out: &Path,
    name: &str,
    items: &[DrawItem],
    lamps: &[StreetLamp],
    car: &Car,
    car_at: Vec3,
    heading: f32,
    camera: Camera,
    fog: f32,
) {
    let (mut style, atmo) = look(None);
    style.fog_density *= fog;
    let scene = Scene {
        camera,
        items: items.to_vec(),
        atmosphere: atmo,
        lamp: car.lamp(car_at, heading, &atmo),
        street_lights: street::nearest_lights(lamps, camera.target, atmo.street.max(1.0)),
        ..Default::default()
    };
    let (w, h) = (1920, 1080);
    gpu.render(w, h, &scene, &style);
    let (px, _) = gpu.render(w, h, &scene, &style);
    save(out, name, &px, w, h);
}

fn chase_cams(car_at: Vec3, fwd: Vec3) -> [(&'static str, Camera); 3] {
    let left = Vec3::new(-fwd.y, fwd.x, 0.0);
    [
        ("chase", Camera::chase(car_at, fwd, 7.5, 2.4)),
        (
            "low",
            Camera {
                eye: car_at + fwd * 6.0 + left * 3.0 + Vec3::Z * 0.6,
                target: car_at - fwd * 4.0 + Vec3::Z,
                ..Camera::chase(car_at, fwd, 7.5, 2.4)
            },
        ),
        (
            "high",
            Camera {
                eye: car_at - fwd * 40.0 + left * 2.0 + Vec3::Z * 34.0,
                target: car_at + fwd * 50.0,
                ..Camera::chase(car_at, fwd, 7.5, 2.4)
            },
        ),
    ]
}

/// Downtown at night: Kenney commercial towers both sides of a four-lane avenue, lamp posts, KayKit traffic and
/// traffic lights, retro-urban barriers and dumpsters.
fn avenue(gpu: &mut Headless, lib: &mut Lib, car: &Car, boxes: MeshId, out: &Path) {
    let mut items = vec![slab(
        boxes,
        Vec3::new(0.0, 150.0, 0.0),
        Vec3::new(600.0, 800.0, 0.3),
        [0.09, 0.09, 0.1],
    )];
    items.push(slab(
        boxes,
        Vec3::new(0.0, 150.0, 0.02),
        Vec3::new(16.0, 800.0, 0.3),
        [0.05, 0.05, 0.055],
    ));
    for x in [-9.5f32, 9.5] {
        items.push(slab(
            boxes,
            Vec3::new(x, 150.0, 0.18),
            Vec3::new(3.0, 800.0, 0.3),
            [0.2, 0.2, 0.21],
        ));
    }
    // Lane dashes.
    for k in 0..60 {
        let y = -60.0 + k as f32 * 8.0;
        items.push(slab(
            boxes,
            Vec3::new(0.0, y, 0.04),
            Vec3::new(0.18, 3.0, 0.05),
            [0.7, 0.62, 0.35],
        ));
    }
    let towers = [
        "building-a",
        "building-b",
        "building-d",
        "building-f",
        "building-g",
        "building-h",
        "building-i",
        "building-l",
        "building-m",
        "building-skyscraper-a",
        "building-skyscraper-b",
        "building-skyscraper-c",
        "building-skyscraper-d",
        "building-skyscraper-e",
        "building-n",
    ];
    let mut rng = Rng(99);
    let mut lamps = Vec::new();
    for side in [-1.0f32, 1.0] {
        let mut y = -80.0;
        while y < 420.0 {
            let t = towers[(rng.next() * towers.len() as f32) as usize % towers.len()];
            let mesh = lib.get(gpu, &format!("kenney-city-commercial/{t}"), 11.0);
            let _ = mesh;
            // Fronts face -y in our frame at turn 0; face the avenue.
            let turn = if side < 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 };
            lib.put(
                gpu,
                &format!("kenney-city-commercial/{t}"),
                11.0,
                Vec3::new(side * 22.0, y, 0.3),
                turn,
                &mut items,
            );
            y += 17.0 + rng.next() * 6.0;
        }
        let mut y = -60.0;
        while y < 400.0 {
            lib.put(
                gpu,
                "kenney-city-roads/light-curved",
                10.0,
                Vec3::new(side * 8.6, y, 0.3),
                if side < 0.0 { 0.0 } else { PI },
                &mut items,
            );
            lamps.push(lamp_at(Vec3::new(side * 6.6, y, 6.6)));
            y += 24.0;
        }
    }
    // Parked and passing traffic, kerbside clutter.
    let cars = [
        "car_sedan",
        "car_taxi",
        "car_hatchback",
        "car_police",
        "car_stationwagon",
    ];
    for k in 0..22 {
        let y = -30.0 + k as f32 * 17.0 + rng.next() * 5.0;
        let (x, turn) = match k % 3 {
            0 => (6.3, 0.0),
            1 => (-6.3, PI),
            _ => (-2.4, PI),
        };
        if (y - 40.0).abs() < 15.0 && x > 0.0 {
            continue;
        }
        let c = cars[(rng.next() * cars.len() as f32) as usize % cars.len()];
        lib.put(
            gpu,
            &format!("kaykit-city/{c}"),
            4.8,
            Vec3::new(x, y, 0.05),
            turn,
            &mut items,
        );
    }
    for y in [70.0f32, 190.0, 310.0] {
        lib.put(
            gpu,
            "kaykit-city/trafficlight_C",
            5.5,
            Vec3::new(8.4, y, 0.3),
            FRAC_PI_2,
            &mut items,
        );
        lib.put(
            gpu,
            "kaykit-city/trafficlight_C",
            5.5,
            Vec3::new(-8.4, y + 3.0, 0.3),
            -FRAC_PI_2,
            &mut items,
        );
    }
    for k in 0..14 {
        let y = -20.0 + k as f32 * 29.0;
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        let what = [
            "kenney-retro-urban/detail-dumpster-closed",
            "kaykit-city/firehydrant",
            "kenney-retro-urban/detail-barrier-strong-type-a",
            "kaykit-city/bench",
        ][k % 4];
        let sc = if what.starts_with("kaykit") { 4.8 } else { 3.0 };
        lib.put(
            gpu,
            what,
            sc,
            Vec3::new(side * 10.4, y, 0.33),
            if side > 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 },
            &mut items,
        );
    }
    let heading = FRAC_PI_2;
    let car_at = Vec3::new(2.4, 30.0, 0.05);
    car.items(car_at, heading, &mut items);
    for (cam, camera) in chase_cams(car_at, Vec3::Y) {
        shoot(
            gpu,
            out,
            &format!("scene-avenue-{cam}"),
            &items,
            &lamps,
            car,
            car_at,
            heading,
            camera,
            0.6,
        );
    }
}

/// A country road at night: pines and rocks, telegraph poles, a farmhouse, a level crossing and a rock tunnel ahead
/// (the retro rally packs, in metres already).
fn country(gpu: &mut Headless, lib: &mut Lib, car: &Car, boxes: MeshId, out: &Path) {
    let n = "kq-nature-countryside-low-poly-3d-models";
    let mut items = vec![slab(
        boxes,
        Vec3::new(0.0, 150.0, 0.0),
        Vec3::new(900.0, 900.0, 0.3),
        [0.07, 0.1, 0.05],
    )];
    items.push(slab(
        boxes,
        Vec3::new(0.0, 100.0, 0.03),
        Vec3::new(8.0, 420.0, 0.3),
        [0.06, 0.06, 0.065],
    ));
    for k in 0..50 {
        let y = -100.0 + k as f32 * 9.0;
        items.push(slab(
            boxes,
            Vec3::new(0.0, y, 0.05),
            Vec3::new(0.15, 3.5, 0.05),
            [0.75, 0.7, 0.5],
        ));
    }
    let mut rng = Rng(4242);
    let trees = [
        "pine_tree",
        "pine_tree_tall",
        "pine_tree",
        "broadleaf_tree",
        "dead_tree",
        "parana_pine_araucaria",
    ];
    for _ in 0..420 {
        let side = if rng.next() < 0.5 { -1.0 } else { 1.0 };
        let x = side * (9.0 + rng.next().powf(0.7) * 160.0);
        let y = -120.0 + rng.next() * 430.0;
        if (y - 70.0).abs() < 8.0 || (y > 145.0 && x.abs() < 30.0) {
            continue;
        }
        let t = trees[(rng.next() * trees.len() as f32) as usize % trees.len()];
        lib.put(
            gpu,
            &format!("{n}/{t}"),
            0.8 + rng.next() * 0.5,
            Vec3::new(x, y, 0.0),
            rng.next() * std::f32::consts::TAU,
            &mut items,
        );
    }
    for _ in 0..60 {
        let side = if rng.next() < 0.5 { -1.0 } else { 1.0 };
        let r = if rng.next() < 0.3 {
            "rock_large"
        } else {
            "rock"
        };
        lib.put(
            gpu,
            &format!("{n}/{r}"),
            1.0 + rng.next(),
            Vec3::new(
                side * (6.5 + rng.next() * 40.0),
                -100.0 + rng.next() * 240.0,
                0.0,
            ),
            rng.next() * std::f32::consts::TAU,
            &mut items,
        );
    }
    let mut y = -100.0;
    while y < 140.0 {
        lib.put(
            gpu,
            &format!("{n}/telegraph_pole"),
            1.0,
            Vec3::new(-7.0, y, 0.0),
            FRAC_PI_2,
            &mut items,
        );
        y += 35.0;
    }
    // Railway across the road at y = 70, signals each side.
    for k in -12..=12 {
        lib.put(
            gpu,
            &format!("{n}/railway_track_wooden_sleepers"),
            1.0,
            Vec3::new(k as f32 * 6.2, 70.0, 0.06),
            FRAC_PI_2,
            &mut items,
        );
    }
    lib.put(
        gpu,
        &format!("{n}/level_crossing_signal"),
        1.0,
        Vec3::new(5.5, 64.0, 0.0),
        0.0,
        &mut items,
    );
    lib.put(
        gpu,
        &format!("{n}/level_crossing_signal"),
        1.0,
        Vec3::new(-5.5, 76.0, 0.0),
        PI,
        &mut items,
    );
    lib.put(
        gpu,
        &format!("{n}/small_farmhouse"),
        1.0,
        Vec3::new(22.0, 30.0, 0.0),
        FRAC_PI_2,
        &mut items,
    );
    lib.put(
        gpu,
        &format!("{n}/grain_silos_pair"),
        1.0,
        Vec3::new(30.0, 45.0, 0.0),
        0.0,
        &mut items,
    );
    lib.put(
        gpu,
        &format!("{n}/farm_gate"),
        1.0,
        Vec3::new(9.5, 30.0, 0.0),
        FRAC_PI_2,
        &mut items,
    );
    lib.put(
        gpu,
        &format!("{n}/sign_narrow_bridge"),
        1.0,
        Vec3::new(5.2, 110.0, 0.0),
        0.0,
        &mut items,
    );
    // A rock cliff with the tunnel mouth.
    lib.put(
        gpu,
        &format!("{n}/tunnel_portal"),
        1.0,
        Vec3::new(0.0, 160.0, 0.0),
        0.0,
        &mut items,
    );
    for k in 1..6 {
        for side in [-1.0f32, 1.0] {
            lib.put(
                gpu,
                &format!("{n}/rock_large"),
                4.0 + k as f32 * 0.6,
                Vec3::new(side * (14.0 + k as f32 * 9.0), 168.0 + k as f32 * 2.0, -1.0),
                k as f32,
                &mut items,
            );
        }
    }
    let lamps = vec![
        StreetLamp {
            foot: Vec3::new(18.0, 30.0, 0.0),
            head: Vec3::new(18.0, 30.0, 3.0),
            color: [1.0, 0.75, 0.45],
            reach: 14.0,
        },
        StreetLamp {
            foot: Vec3::new(5.5, 64.0, 0.0),
            head: Vec3::new(5.5, 64.0, 3.6),
            color: [1.0, 0.15, 0.1],
            reach: 10.0,
        },
        StreetLamp {
            foot: Vec3::new(-5.5, 76.0, 0.0),
            head: Vec3::new(-5.5, 76.0, 3.6),
            color: [1.0, 0.15, 0.1],
            reach: 10.0,
        },
    ];
    let heading = FRAC_PI_2;
    let car_at = Vec3::new(1.8, 40.0, 0.05);
    car.items(car_at, heading, &mut items);
    for (cam, camera) in chase_cams(car_at, Vec3::Y) {
        shoot(
            gpu,
            out,
            &format!("scene-country-{cam}"),
            &items,
            &lamps,
            car,
            car_at,
            heading,
            camera,
            0.5,
        );
    }
}

/// A container harbour: quay, stacked containers, cranes-for-now as industrial blocks, ships alongside.
fn harbour(gpu: &mut Headless, lib: &mut Lib, car: &Car, boxes: MeshId, out: &Path) {
    let w = "kenney-watercraft";
    let mut items = vec![slab(
        boxes,
        Vec3::new(-150.0, 100.0, -2.0),
        Vec3::new(300.0, 900.0, 0.3),
        [0.02, 0.04, 0.07],
    )];
    items.push(slab(
        boxes,
        Vec3::new(60.0, 100.0, 0.0),
        Vec3::new(120.0, 900.0, 2.3),
        [0.12, 0.12, 0.13],
    ));
    items.push(slab(
        boxes,
        Vec3::new(14.0, 100.0, 0.02),
        Vec3::new(9.0, 900.0, 0.3),
        [0.05, 0.05, 0.055],
    ));
    let mut rng = Rng(77);
    let mut lamps = Vec::new();
    // Container stacks between the road and the back of the quay.
    for i in 0..8 {
        for j in 0..14 {
            let h = (rng.next() * 4.0) as i32;
            let x = 28.0 + i as f32 * 7.5;
            let y = -40.0 + j as f32 * 16.0;
            for k in 0..h {
                let c = [
                    "cargo-container-a",
                    "cargo-container-b",
                    "cargo-container-c",
                ][(rng.next() * 3.0) as usize % 3];
                lib.put(
                    gpu,
                    &format!("{w}/{c}"),
                    2.2,
                    Vec3::new(x, y, k as f32 * 2.43),
                    0.0,
                    &mut items,
                );
            }
        }
    }
    // Ships moored along the quay edge (x = 0), bows north.
    let ships = [
        "ship-cargo-a",
        "ship-large",
        "ship-cargo-b",
        "ship-ocean-liner-small",
    ];
    for (k, s) in ships.iter().enumerate() {
        lib.put(
            gpu,
            &format!("{w}/{s}"),
            5.0,
            Vec3::new(-14.0, -20.0 + k as f32 * 95.0, -2.0),
            PI,
            &mut items,
        );
    }
    for k in 0..6 {
        lib.put(
            gpu,
            &format!("{w}/boat-tug-a"),
            3.0,
            Vec3::new(-50.0 - k as f32 * 9.0, 60.0 + k as f32 * 40.0, -2.0),
            2.4 + k as f32,
            &mut items,
        );
    }
    let mut y = -60.0;
    while y < 400.0 {
        lib.put(
            gpu,
            "kenney-city-roads/light-square-double",
            12.0,
            Vec3::new(20.5, y, 0.0),
            0.0,
            &mut items,
        );
        lamps.push(lamp_at(Vec3::new(17.8, y, 7.2)));
        lamps.push(lamp_at(Vec3::new(23.2, y, 7.2)));
        y += 30.0;
    }
    for k in 0..6 {
        let t = ["truck-green-cargo", "truck-grey-cargo"][k % 2];
        lib.put(
            gpu,
            &format!("kenney-retro-urban/{t}"),
            3.0,
            Vec3::new(17.0, 75.0 + k as f32 * 45.0, 0.0),
            FRAC_PI_2,
            &mut items,
        );
    }
    let heading = FRAC_PI_2;
    let car_at = Vec3::new(12.0, 40.0, 0.05);
    car.items(car_at, heading, &mut items);
    for (cam, camera) in chase_cams(car_at, Vec3::Y) {
        shoot(
            gpu,
            out,
            &format!("scene-harbour-{cam}"),
            &items,
            &lamps,
            car,
            car_at,
            heading,
            camera,
            0.6,
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The game's props: a curated set baked into `crates/render/assets/props.bin`, read by `apex_render::props`.

/// (name in the game, "pack/model", scale to metres, length along +x). Keep in step with `props::Prop`.
const PROPS: &[(&str, &str, f32, bool)] = &[
    (
        "pine",
        "kq-nature-countryside-low-poly-3d-models/pine_tree",
        1.0,
        false,
    ),
    (
        "pine-tall",
        "kq-nature-countryside-low-poly-3d-models/pine_tree_tall",
        1.0,
        false,
    ),
    (
        "pine-snowy",
        "kq-nature-countryside-low-poly-3d-models/pine_tree_snowy",
        1.0,
        false,
    ),
    (
        "broadleaf",
        "kq-nature-countryside-low-poly-3d-models/broadleaf_tree",
        1.0,
        false,
    ),
    (
        "broadleaf-large",
        "kq-nature-countryside-low-poly-3d-models/broadleaf_tree_large",
        1.0,
        false,
    ),
    (
        "tropical",
        "kq-nature-countryside-low-poly-3d-models/tropical_tree",
        1.0,
        false,
    ),
    (
        "palm",
        "kq-nature-countryside-low-poly-3d-models/palm_tree",
        1.0,
        false,
    ),
    (
        "dead-tree",
        "kq-nature-countryside-low-poly-3d-models/dead_tree",
        1.0,
        false,
    ),
    (
        "cactus",
        "kq-nature-countryside-low-poly-3d-models/cactus",
        1.0,
        false,
    ),
    (
        "bush",
        "kq-nature-countryside-low-poly-3d-models/bush_green",
        1.0,
        false,
    ),
    (
        "bush-dry",
        "kq-nature-countryside-low-poly-3d-models/bush_dry",
        1.0,
        false,
    ),
    (
        "rock",
        "kq-nature-countryside-low-poly-3d-models/rock",
        1.0,
        false,
    ),
    (
        "rock-large",
        "kq-nature-countryside-low-poly-3d-models/rock_large",
        1.0,
        false,
    ),
    (
        "rock-snowy",
        "kq-nature-countryside-low-poly-3d-models/rock_snowy",
        1.0,
        false,
    ),
    (
        "reeds",
        "kq-nature-countryside-low-poly-3d-models/reeds",
        1.0,
        false,
    ),
    (
        "sandstone",
        "kq-nature-countryside-low-poly-3d-models/sandstone_formation",
        1.0,
        false,
    ),
    (
        "pole",
        "kq-nature-countryside-low-poly-3d-models/telegraph_pole",
        1.0,
        false,
    ),
    (
        "farmhouse",
        "kq-nature-countryside-low-poly-3d-models/small_farmhouse",
        1.0,
        false,
    ),
    (
        "farmhouse-blue",
        "kq-nature-countryside-low-poly-3d-models/small_farmhouse_blue",
        1.0,
        false,
    ),
    (
        "barn",
        "kq-nature-countryside-low-poly-3d-models/barn",
        1.0,
        false,
    ),
    (
        "wooden-house",
        "kq-nature-countryside-low-poly-3d-models/old_wooden_house",
        1.0,
        false,
    ),
    (
        "silo",
        "kq-nature-countryside-low-poly-3d-models/grain_silo",
        1.0,
        false,
    ),
    (
        "water-tower",
        "kq-nature-countryside-low-poly-3d-models/water_tank_tower",
        1.0,
        false,
    ),
    (
        "windmill",
        "kq-nature-countryside-low-poly-3d-models/farm_windmill",
        1.0,
        false,
    ),
    ("car-hatch", "kaykit-city/car_hatchback", 4.8, true),
    ("car-sedan", "kaykit-city/car_sedan", 4.8, true),
    ("car-wagon", "kaykit-city/car_stationwagon", 4.8, true),
    ("car-taxi", "kaykit-city/car_taxi", 4.8, true),
    ("dumpster", "kaykit-city/dumpster", 4.8, false),
    ("hydrant", "kaykit-city/firehydrant", 4.8, false),
    ("bench", "kaykit-city/bench", 4.8, false),
    ("traffic-light", "kaykit-city/trafficlight_A", 4.8, false),
    (
        "container-a",
        "kenney-watercraft/cargo-container-a",
        2.2,
        true,
    ),
    (
        "container-b",
        "kenney-watercraft/cargo-container-b",
        2.2,
        true,
    ),
    (
        "container-c",
        "kenney-watercraft/cargo-container-c",
        2.2,
        true,
    ),
    ("ship-cargo", "kenney-watercraft/ship-cargo-a", 5.0, true),
    ("ship-cargo-b", "kenney-watercraft/ship-cargo-b", 5.0, true),
    ("tug", "kenney-watercraft/boat-tug-a", 3.0, true),
    ("buoy", "kenney-watercraft/buoy", 1.0, false),
];

/// Bake [`PROPS`] from the library folder into `out`: per model its name, vertex and index counts, positions in
/// centimetres (i16), normals (i8), colours (u8, square-root encoded over 0..2), indices (u16). Each model sits
/// centred on its footprint with its base at z = 0.
fn bake(lib: &Path, out: &Path) {
    let libm = Lib {
        root: lib.to_path_buf(),
        meshes: HashMap::new(),
    };
    let mut b: Vec<u8> = Vec::new();
    b.extend_from_slice(&(PROPS.len() as u32).to_le_bytes());
    for (name, key, scale, along_x) in PROPS {
        let path = libm.find(key);
        let raw = load_model(&path);
        let mut turn = Mat4::from_scale(Vec3::splat(*scale));
        if *along_x {
            turn = Mat4::from_rotation_z(-FRAC_PI_2) * turn;
        }
        let mut m = MeshData::default();
        m.append(&raw, turn);
        let (lo, hi) = bounds(&m);
        let shift = Vec3::new(-(lo.x + hi.x) / 2.0, -(lo.y + hi.y) / 2.0, -lo.z);
        assert!(m.vertices.len() < 65536, "{name}: too many vertices");
        b.push(name.len() as u8);
        b.extend_from_slice(name.as_bytes());
        b.extend_from_slice(&(m.vertices.len() as u32).to_le_bytes());
        b.extend_from_slice(&(m.indices.len() as u32).to_le_bytes());
        for v in &m.vertices {
            let p = Vec3::from(v.pos) + shift;
            for a in 0..3 {
                b.extend_from_slice(&((p[a] * 100.0).round() as i16).to_le_bytes());
            }
            for a in 0..3 {
                b.push(((v.normal[a] * 127.0).round() as i8) as u8);
            }
            for a in 0..3 {
                b.push(((v.color[a].clamp(0.0, 2.0) / 2.0).sqrt() * 255.0).round() as u8);
            }
        }
        for i in &m.indices {
            b.extend_from_slice(&(*i as u16).to_le_bytes());
        }
        let size = hi - lo;
        println!(
            "{name:16} {:5} tris  {:6.1} x {:6.1} x {:6.1} m",
            m.indices.len() / 3,
            size.x,
            size.y,
            size.z
        );
    }
    std::fs::write(out, &b).unwrap();
    println!("{} bytes -> {}", b.len(), out.display());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().map(String::as_str).unwrap_or("asset-shots"));
    let what = args.get(1).map(String::as_str).unwrap_or("all");
    if what == "bake" {
        bake(
            Path::new(args.get(2).expect("bake needs the library folder")),
            &out,
        );
        return;
    }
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
    if what == "scenes" {
        let mut lib = Lib {
            root: PathBuf::from(args.get(2).expect("scenes needs the library folder")),
            meshes: HashMap::new(),
        };
        avenue(&mut gpu, &mut lib, &car, boxes, &out);
        country(&mut gpu, &mut lib, &car, boxes, &out);
        harbour(&mut gpu, &mut lib, &car, boxes, &out);
        return;
    }
    if what == "library" {
        let lib = PathBuf::from(args.get(2).expect("library needs a folder of packs"));
        library(&mut gpu, boxes, &lib, &out);
        return;
    }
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
