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
    ("car-suv", "kenney-car/suv", 1.0, true),
    ("van", "kenney-car/delivery", 1.0, true),
    ("lorry", "kenney-car/delivery-flat", 1.0, true),
    ("bus", "kq-kit-cidade-lowpoly/onibus", 1.0, true),
    ("locomotive", "kenney-train/train-locomotive-a", 1.0, true),
    ("wagon", "kenney-train/train-carriage-box", 1.0, true),
    (
        "fuel-station",
        "kq-retro-town-buildings-low-poly-3d/fuel_station",
        1.0,
        false,
    ),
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
            for n in v.normal {
                b.push(((n * 127.0).round() as i8) as u8);
            }
            for c in v.color {
                b.push(((c.clamp(0.0, 2.0) / 2.0).sqrt() * 255.0).round() as u8);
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
    if what == "lands" {
        let mut lib = Lib {
            root: PathBuf::from(args.get(2).expect("lands needs the library folder")),
            meshes: HashMap::new(),
        };
        let only = args.get(3).map(String::as_str).filter(|s| *s != "all");
        let night = args.get(4).is_some_and(|s| s == "night");
        land_shots(&mut gpu, &mut lib, &car, &out, only, night);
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

// ---------------------------------------------------------------------------------------------------------------
// The new world's lands, one still each: a 1.6 km square of ground shaped and coloured for that land, a road
// through it, and the library's models scattered by the land's own rules. A first look at every terrain before the
// designed island is built from them.

/// Smooth value noise, about -1 to 1, one bump every `1.0` of input.
fn vnoise(seed: u32, x: f32, y: f32) -> f32 {
    let h = |i: i32, j: i32| {
        let mut v =
            (i as u32).wrapping_mul(0x8da6_b343) ^ (j as u32).wrapping_mul(0xd816_3841) ^ seed;
        v ^= v >> 13;
        v = v.wrapping_mul(0x2c1b_3c6d);
        v ^= v >> 16;
        (v % 10_000) as f32 / 5_000.0 - 1.0
    };
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (u, v) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = h(i, j) + (h(i + 1, j) - h(i, j)) * u;
    let b = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * u;
    a + (b - a) * v
}

/// Four octaves of [`vnoise`] at `scale` metres.
fn fbm(seed: u32, x: f32, y: f32, scale: f32) -> f32 {
    let mut sum = 0.0;
    let (mut amp, mut f) = (0.5, 1.0 / scale);
    for k in 0..4 {
        sum += amp * vnoise(seed.wrapping_add(k * 977), x * f, y * f);
        amp *= 0.5;
        f *= 2.03;
    }
    sum
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What a land scatters: a model ("pack/name"), its height in metres (with a random spread of +-25%), how many
/// per hectare where the rule lets them stand, and the rule (ground height, slope 0 flat to 1 sheer, x, y) giving
/// 0 to 1.
type Rule = Box<dyn Fn(f32, f32, f32, f32) -> f32>;
struct Scatter {
    key: &'static str,
    height: f32,
    per_ha: f32,
    rule: Rule,
}

fn sc(
    key: &'static str,
    height: f32,
    per_ha: f32,
    rule: impl Fn(f32, f32, f32, f32) -> f32 + 'static,
) -> Scatter {
    Scatter {
        key,
        height,
        per_ha,
        rule: Box::new(rule),
    }
}

/// One land: its ground (height, then colour from height, slope, x, y), its water (level at x, y, if any), the
/// road's kind (0 asphalt, 2 lane, 3 gravel, 4 cobbles), what grows and stands on it, single models placed by
/// hand, and the clock of its still.
struct Land {
    name: &'static str,
    height: Box<dyn Fn(f32, f32) -> f32>,
    color: Box<dyn Fn(f32, f32, f32, f32) -> [f32; 3]>,
    water: Option<Box<dyn Fn(f32, f32) -> f32>>,
    road_kind: f32,
    road_x: Box<dyn Fn(f32) -> f32>,
    scatter: Vec<Scatter>,
    placed: Vec<(&'static str, f32, Vec3, f32)>,
    lava: bool,
    clock: f32,
}

fn lands_list() -> Vec<Land> {
    let flat_road = |_: f32| 0.0f32;
    let sand = [0.78, 0.67, 0.46];
    let wet_sand = [0.55, 0.46, 0.33];
    let grass = [0.2, 0.32, 0.1];
    let dry_grass = [0.5, 0.48, 0.24];
    let rock = [0.33, 0.31, 0.29];
    let snow = [0.88, 0.9, 0.95];
    vec![
        // A long sand beach: the coast road behind a dune line, palms and beach huts, sail boats off shore.
        Land {
            name: "beach",
            height: Box::new(|x, y| {
                let shore = 60.0 + 35.0 * vnoise(3, 0.0, y / 260.0);
                let beach = (shore - x) * 0.035;
                let dunes =
                    sstep(shore - 40.0, shore - 140.0, x) * (3.0 + 2.5 * fbm(4, x, y, 40.0));
                let hills = sstep(-150.0, -500.0, x) * (25.0 + 30.0 * fbm(5, x, y, 300.0));
                beach.max(-6.0) + dunes + hills
            }),
            color: Box::new(move |h, slope, x, y| {
                let mut c = mix3(wet_sand, sand, sstep(0.0, 0.6, h));
                c = mix3(
                    c,
                    mix3(dry_grass, grass, 0.5 + 0.5 * fbm(6, x, y, 30.0)),
                    sstep(2.5, 5.0, h) * sstep(10.0, -60.0, x),
                );
                c = mix3(c, rock, sstep(0.35, 0.6, slope));
                let ripple = 0.03 * (y * 0.9 + 3.0 * vnoise(7, x / 6.0, y / 6.0)).sin();
                c.map(|v| v * (1.0 + ripple))
            }),
            water: Some(Box::new(|_, _| 0.0)),
            road_kind: 0.0,
            road_x: Box::new(|y| -35.0 + 18.0 * (y / 230.0).sin()),
            scatter: vec![
                sc("kenney-nature/tree_palmTall", 11.0, 1.6, |h, _, x, _| {
                    sstep(0.6, 1.2, h) * sstep(-120.0, -20.0, x)
                }),
                sc("kenney-nature/tree_palmBend", 9.0, 1.0, |h, _, _, _| {
                    sstep(0.5, 1.0, h) * sstep(4.0, 2.0, h)
                }),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/palm_tree",
                    10.0,
                    1.2,
                    |h, _, x, _| sstep(2.0, 4.0, h) * sstep(-260.0, -60.0, x),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/grass_tuft_dry",
                    0.8,
                    30.0,
                    |h, _, _, _| sstep(1.5, 3.0, h),
                ),
                sc("kenney-survival/rock-sand-a", 1.2, 0.6, |h, _, _, _| {
                    sstep(0.2, 0.6, h) * sstep(3.0, 1.0, h)
                }),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/broadleaf_tree",
                    9.0,
                    3.0,
                    |h, s, _, _| sstep(8.0, 14.0, h) * sstep(0.4, 0.2, s),
                ),
            ],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/thatched_hut",
                    5.0,
                    Vec3::new(40.0, 120.0, 0.0),
                    0.4,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/thatched_hut",
                    5.0,
                    Vec3::new(52.0, 160.0, 0.0),
                    -0.3,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/stilt_lookout_post",
                    7.0,
                    Vec3::new(70.0, 230.0, 0.0),
                    0.0,
                ),
                (
                    "kenney-watercraft/boat-sail-a",
                    9.0,
                    Vec3::new(260.0, 300.0, 0.0),
                    1.2,
                ),
                (
                    "kenney-watercraft/boat-sail-b",
                    8.0,
                    Vec3::new(420.0, 520.0, 0.0),
                    2.0,
                ),
                (
                    "kenney-watercraft/boat-fishing-small",
                    4.0,
                    Vec3::new(160.0, 180.0, 0.0),
                    0.6,
                ),
                (
                    "kenney-watercraft/buoy",
                    1.5,
                    Vec3::new(120.0, 260.0, 0.0),
                    0.0,
                ),
                (
                    "kenney-watercraft/buoy-flag",
                    2.0,
                    Vec3::new(130.0, 330.0, 0.0),
                    0.0,
                ),
            ],
            lava: false,
            clock: 18.7,
        },
        // Sea cliffs: a grass headland 40 m up, a sheer rock face down to the sea, a stone ruin on the edge.
        Land {
            name: "cliffs",
            height: Box::new(|x, y| {
                let edge =
                    90.0 + 50.0 * fbm(11, 0.0, y, 300.0) + 12.0 * vnoise(12, x / 30.0, y / 30.0);
                let top = 42.0 + 8.0 * fbm(13, x, y, 200.0);
                let drop = sstep(edge, edge + 18.0, x);
                top * (1.0 - drop) + (-8.0) * drop
            }),
            color: Box::new(move |h, slope, x, y| {
                let mut c = mix3(grass, [0.28, 0.36, 0.12], 0.5 + 0.5 * fbm(14, x, y, 25.0));
                let band = 0.06 * (h * 0.8).sin();
                c = mix3(c, rock.map(|v| v * (1.0 + band)), sstep(0.3, 0.5, slope));
                mix3(c, wet_sand, sstep(3.0, 0.5, h))
            }),
            water: Some(Box::new(|_, _| 0.0)),
            road_kind: 0.0,
            road_x: Box::new(|y| 10.0 + 22.0 * (y / 190.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/grass_tuft_green",
                    0.7,
                    25.0,
                    |h, s, _, _| sstep(30.0, 36.0, h) * sstep(0.3, 0.1, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/bush_green",
                    1.4,
                    2.0,
                    |h, s, _, _| sstep(30.0, 36.0, h) * sstep(0.3, 0.1, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/rock",
                    1.6,
                    1.2,
                    |h, _, _, _| sstep(30.0, 36.0, h),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/dead_tree",
                    6.0,
                    0.15,
                    |h, _, x, _| sstep(30.0, 36.0, h) * sstep(-200.0, 0.0, x),
                ),
            ],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/stone_ruin",
                    7.0,
                    Vec3::new(70.0, 160.0, 0.0),
                    0.3,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/stone_shelter",
                    4.0,
                    Vec3::new(-60.0, 260.0, 0.0),
                    1.1,
                ),
                (
                    "kenney-watercraft/ship-small",
                    12.0,
                    Vec3::new(420.0, 520.0, 0.0),
                    0.9,
                ),
            ],
            lava: false,
            clock: 18.9,
        },
        // The sand sea: rows of tall dunes, each with a long gentle windward back and a steep slip face, smaller
        // ripples riding across them, the road threading the flat corridors between with sand drifting over it.
        Land {
            name: "dunes",
            height: Box::new(|x, y| {
                let (c, s) = (0.5f32.cos(), 0.5f32.sin());
                let (u, v) = (x * c + y * s, -x * s + y * c);
                let warp = 70.0 * fbm(21, x, y, 420.0) + 28.0 * (v / 110.0).sin();
                let f = ((u + warp) / 150.0).rem_euclid(1.0);
                let prof = if f < 0.78 {
                    (f / 0.78).powf(1.6)
                } else {
                    ((1.0 - f) / 0.22).powf(0.8)
                };
                let tall = 30.0 + 20.0 * fbm(23, x, y, 500.0);
                let f2 = ((u * 0.8 + v * 0.6 + 0.6 * warp) / 38.0).rem_euclid(1.0);
                let small = if f2 < 0.75 {
                    f2 / 0.75
                } else {
                    (1.0 - f2) / 0.25
                };
                let corridor = sstep(20.0, 70.0, (x - 30.0 * (y / 260.0).sin()).abs());
                (prof * tall + small * 2.5) * (0.12 + 0.88 * corridor) + 1.5 * fbm(22, x, y, 200.0)
            }),
            color: Box::new(move |h, slope, x, y| {
                let sand = mix3([0.8, 0.56, 0.33], [0.9, 0.7, 0.45], sstep(0.0, 26.0, h));
                let (c, s) = (0.5f32.cos(), 0.5f32.sin());
                let u = x * c + y * s;
                let ripple = 0.035 * (u * 2.2 + 3.0 * vnoise(23, x / 9.0, y / 9.0)).sin();
                let lee = mix3(sand, [0.62, 0.38, 0.22], sstep(0.3, 0.55, slope));
                lee.map(|v| v * (1.0 + ripple * (1.0 - slope)))
            }),
            water: None,
            road_kind: 0.0,
            road_x: Box::new(|y| 30.0 * (y / 260.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/bush_dry",
                    0.9,
                    1.0,
                    |h, s, _, _| sstep(4.0, 1.5, h) * sstep(0.2, 0.05, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/grass_tuft_dry",
                    0.6,
                    4.0,
                    |h, s, _, _| sstep(3.0, 1.0, h) * sstep(0.2, 0.05, s),
                ),
            ],
            placed: vec![],
            lava: false,
            clock: 18.3,
        },
        // Salt flats: dead flat white crust cracked into plates, a ring of bare mountains far off.
        Land {
            name: "salt-flats",
            height: Box::new(|x, y| {
                let r = (x * x + (y - 300.0) * (y - 300.0)).sqrt();
                0.15 * fbm(31, x, y, 60.0)
                    + sstep(650.0, 1100.0, r) * (60.0 + 90.0 * fbm(32, x, y, 260.0))
            }),
            color: Box::new(move |h, slope, x, y| {
                // Plate cracks: where two cells of a jittered 9 m grid meet.
                let (gx, gy) = (
                    x / 9.0 + 0.4 * vnoise(33, x / 5.0, y / 5.0),
                    y / 9.0 + 0.4 * vnoise(34, x / 5.0, y / 5.0),
                );
                let edge = (gx - gx.round()).abs().min((gy - gy.round()).abs());
                let crust = mix3(
                    [0.93, 0.92, 0.88],
                    [0.82, 0.8, 0.76],
                    0.5 + 0.5 * fbm(35, x, y, 50.0),
                );
                let mut c = mix3([0.62, 0.6, 0.56], crust, sstep(0.0, 0.06, edge));
                c = mix3(c, [0.46, 0.38, 0.32], sstep(2.0, 12.0, h));
                mix3(c, rock, sstep(0.3, 0.5, slope))
            }),
            water: None,
            road_kind: 0.0,
            road_x: Box::new(flat_road),
            scatter: vec![sc("kenney-survival/rock-flat", 0.4, 0.05, |h, _, _, _| {
                sstep(1.0, 0.2, h)
            })],
            placed: vec![(
                "kq-nature-countryside-low-poly-3d-models/finish_gantry",
                8.0,
                Vec3::new(0.0, 380.0, 0.0),
                FRAC_PI_2,
            )],
            lava: false,
            clock: 18.6,
        },
        // Red canyon country: flat-topped mesas and buttes standing on scree aprons, their sheer walls striped in
        // red, salmon and cream rock, the road on the sandy floor between them past a lone fuel stop.
        Land {
            name: "canyon",
            height: Box::new(|x, y| {
                let road = (x - 25.0 * (y / 300.0).sin()).abs();
                let n = fbm(41, x, y, 420.0) + 0.08 * fbm(42, x, y, 70.0)
                    - 0.3 * sstep(230.0, 70.0, road);
                let talus = sstep(-0.07, 0.02, n);
                let wall = sstep(0.02, 0.06, n);
                let tier = sstep(0.17, 0.2, n);
                // Pinnacles out on the floor.
                let sp = fbm(46, x, y, 50.0);
                let spire =
                    sstep(0.3, 0.315, sp) * sstep(-0.12, -0.05, n) * sstep(60.0, 120.0, road);
                1.5 + 2.0 * fbm(43, x, y, 60.0)
                    + talus * 20.0
                    + wall * 70.0
                    + tier * 34.0
                    + spire * 45.0
            }),
            color: Box::new(move |h, slope, x, y| {
                let floor = mix3(
                    [0.66, 0.42, 0.25],
                    [0.76, 0.55, 0.34],
                    0.5 + 0.5 * fbm(44, x, y, 25.0),
                );
                let talus = mix3(
                    [0.6, 0.34, 0.2],
                    [0.5, 0.28, 0.17],
                    0.5 + 0.5 * vnoise(47, x / 3.0, y / 3.0),
                );
                // Strata: bands a few metres thick, each its own rock, bent a little.
                let k = ((h + 1.5 * vnoise(45, x / 60.0, y / 60.0)) / 7.0).floor() as i32;
                let strata = [
                    [0.56, 0.22, 0.12],
                    [0.7, 0.33, 0.18],
                    [0.62, 0.27, 0.15],
                    [0.8, 0.5, 0.33],
                    [0.66, 0.3, 0.16],
                    [0.86, 0.66, 0.46],
                ][k.rem_euclid(6) as usize];
                // Desert varnish: dark streaks down the walls.
                let streak = sstep(0.3, 0.6, vnoise(48, x / 6.0, y / 6.0)) * 0.22;
                let wall = strata.map(|v| v * (1.0 - streak));
                let cap = mix3(
                    [0.84, 0.7, 0.52],
                    [0.72, 0.58, 0.4],
                    0.5 + 0.5 * fbm(49, x, y, 30.0),
                );
                let ground = if h > 60.0 {
                    cap
                } else if h > 5.0 {
                    talus
                } else {
                    floor
                };
                mix3(ground, wall, sstep(0.45, 0.7, slope))
            }),
            water: None,
            road_kind: 0.0,
            road_x: Box::new(|y| 25.0 * (y / 300.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/bush_dry",
                    0.9,
                    6.0,
                    |h, s, _, _| sstep(6.0, 3.0, h) * sstep(0.2, 0.08, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/cactus",
                    2.5,
                    0.4,
                    |h, s, _, _| sstep(6.0, 3.0, h) * sstep(0.2, 0.08, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/rock",
                    1.4,
                    4.0,
                    |h, s, _, _| sstep(4.0, 8.0, h) * sstep(0.6, 0.3, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/rock_large",
                    3.0,
                    0.8,
                    |h, s, _, _| sstep(4.0, 8.0, h) * sstep(0.6, 0.3, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/bush_dry",
                    0.8,
                    3.0,
                    |h, s, _, _| sstep(80.0, 90.0, h) * sstep(0.15, 0.05, s),
                ),
            ],
            placed: vec![],
            lava: false,
            clock: 18.4,
        },
        // Pine forest round a lake: rolling hills under close pines, a cabin and a jetty on the shore.
        Land {
            name: "forest-lake",
            height: Box::new(|x, y| {
                let lake = sstep(
                    260.0,
                    120.0,
                    ((x - 230.0).powi(2) + (y - 300.0).powi(2)).sqrt()
                        + 60.0 * fbm(51, x, y, 120.0),
                );
                14.0 + 22.0 * fbm(52, x, y, 260.0) - lake * 18.0
            }),
            color: Box::new(move |h, slope, x, y| {
                let floor = mix3(
                    [0.1, 0.16, 0.07],
                    [0.2, 0.24, 0.1],
                    0.5 + 0.5 * fbm(53, x, y, 20.0),
                );
                let c = mix3(floor, rock, sstep(0.4, 0.6, slope));
                mix3(
                    c,
                    [0.36, 0.32, 0.22],
                    sstep(3.0, 0.8, h - 0.0) * sstep(-2.0, 0.5, h),
                )
            }),
            water: Some(Box::new(|_, _| 2.0)),
            road_kind: 2.0,
            road_x: Box::new(|y| -10.0 + 30.0 * (y / 210.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/pine_tree",
                    14.0,
                    28.0,
                    |h, s, _, _| sstep(3.5, 5.0, h) * sstep(0.45, 0.3, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/pine_tree_tall",
                    22.0,
                    14.0,
                    |h, s, _, _| sstep(5.0, 8.0, h) * sstep(0.45, 0.3, s),
                ),
                sc("kenney-nature/tree_pineRoundC", 12.0, 8.0, |h, _, _, _| {
                    sstep(3.5, 5.0, h)
                }),
                sc("kenney-nature/log", 1.0, 0.6, |h, _, _, _| {
                    sstep(3.0, 4.0, h)
                }),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/reeds",
                    1.6,
                    30.0,
                    |h, _, _, _| sstep(1.2, 2.2, h) * sstep(3.2, 2.4, h),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/rock_large",
                    2.5,
                    0.5,
                    |_, _, _, _| 1.0,
                ),
            ],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/country_cabin",
                    6.0,
                    Vec3::new(70.0, 210.0, 0.0),
                    0.8,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/pond_with_pier",
                    3.0,
                    Vec3::new(110.0, 230.0, 0.0),
                    0.8,
                ),
                (
                    "kenney-nature/canoe",
                    1.0,
                    Vec3::new(150.0, 260.0, 0.0),
                    0.3,
                ),
            ],
            lava: false,
            clock: 18.8,
        },
        // A high mountain pass: snow fields and bare rock either side of the climbing road, snowy pines below.
        Land {
            name: "snow-pass",
            height: Box::new(|x, y| {
                let valley = (x - 20.0 * (y / 240.0).sin()).abs();
                let ridge = sstep(30.0, 420.0, valley) * (260.0 + 160.0 * fbm(61, x, y, 380.0));
                let jag = (1.0 - fbm(62, x, y, 120.0).abs() * 2.0).max(0.0)
                    * 60.0
                    * sstep(80.0, 300.0, valley);
                y * 0.06 + ridge + jag + 4.0 * fbm(63, x, y, 50.0)
            }),
            color: Box::new(move |h, slope, x, y| {
                let lo = mix3(
                    [0.3, 0.32, 0.2],
                    [0.42, 0.4, 0.32],
                    0.5 + 0.5 * fbm(64, x, y, 30.0),
                );
                let c = mix3(
                    lo,
                    snow,
                    sstep(30.0, 55.0, h) - (slope - 0.45) * 3.0 + 0.3 * fbm(65, x, y, 40.0),
                );
                mix3(c, rock.map(|v| v * 1.1), sstep(0.5, 0.7, slope))
            }),
            water: None,
            road_kind: 0.0,
            road_x: Box::new(|y| 20.0 * (y / 240.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/pine_tree_snowy",
                    12.0,
                    6.0,
                    |h, s, _, _| sstep(80.0, 40.0, h) * sstep(0.45, 0.3, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/rock_snowy",
                    2.5,
                    1.0,
                    |_, s, _, _| sstep(0.5, 0.3, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/bush_snowy",
                    1.2,
                    2.0,
                    |h, s, _, _| sstep(60.0, 30.0, h) * sstep(0.4, 0.2, s),
                ),
            ],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/mountain_cabin_snowy",
                    7.0,
                    Vec3::new(-40.0, 260.0, 0.0),
                    2.6,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/stone_shelter_snowy",
                    4.0,
                    Vec3::new(45.0, 420.0, 0.0),
                    0.4,
                ),
            ],
            lava: false,
            clock: 18.4,
        },
        // Wine country: rolling hills combed with vine rows, cypress lines, a farmhouse on the crest.
        Land {
            name: "vineyards",
            height: Box::new(|x, y| {
                30.0 * fbm(71, x, y, 420.0) + 8.0 * fbm(72, x, y, 120.0) + 20.0
            }),
            color: Box::new(move |_, slope, x, y| {
                let plot = vnoise(73, x / 110.0, y / 110.0);
                let ang = plot * 1.5;
                let across = x * ang.cos() + y * ang.sin();
                let row = (across / 2.6 * std::f32::consts::TAU).sin();
                let vines = mix3([0.42, 0.3, 0.18], [0.24, 0.34, 0.1], sstep(-0.1, 0.5, row));
                let meadow = mix3(dry_grass, grass, 0.5 + 0.5 * fbm(74, x, y, 40.0));
                mix3(
                    mix3(
                        vines,
                        meadow,
                        sstep(
                            0.25,
                            0.4,
                            plot.abs() * 0.5 + 0.5 * fbm(75, x, y, 90.0).abs(),
                        ),
                    ),
                    rock,
                    sstep(0.45, 0.7, slope),
                )
            }),
            water: None,
            road_kind: 2.0,
            road_x: Box::new(|y| 26.0 * (y / 170.0).sin()),
            scatter: vec![
                sc("kenney-nature/tree_cone_dark", 12.0, 0.8, |_, s, _, _| {
                    sstep(0.3, 0.15, s)
                }),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/broadleaf_tree_large",
                    11.0,
                    0.3,
                    |_, _, _, _| 1.0,
                ),
            ],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/small_farmhouse",
                    7.0,
                    Vec3::new(-70.0, 230.0, 0.0),
                    0.5,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/weathered_barn",
                    7.0,
                    Vec3::new(-95.0, 270.0, 0.0),
                    2.0,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/farm_windmill",
                    12.0,
                    Vec3::new(80.0, 380.0, 0.0),
                    0.0,
                ),
            ],
            lava: false,
            clock: 18.7,
        },
        // Farmland: a patchwork of wheat, green crops and ploughed fields, hedgerow trees, barns and silos.
        Land {
            name: "farmland",
            height: Box::new(|x, y| 6.0 * fbm(81, x, y, 500.0) + 1.0 * fbm(82, x, y, 80.0)),
            color: Box::new(move |_, _, x, y| {
                let (fx, fy) = ((x / 120.0).floor(), (y / 90.0).floor());
                let pick = vnoise(83, fx * 7.3 + 0.5, fy * 3.1 + 0.5);
                let (ex, ey) = ((x / 120.0).fract().abs(), (y / 90.0).fract().abs());
                let hedge = ex.min(1.0 - ex) * 120.0 < 2.0 || ey.min(1.0 - ey) * 90.0 < 2.0;
                let rows = (if pick > 0.0 { x } else { y } * 2.4).sin();
                let field = if pick > 0.35 {
                    mix3([0.78, 0.62, 0.28], [0.7, 0.55, 0.22], 0.5 + 0.5 * rows)
                } else if pick > -0.2 {
                    mix3([0.22, 0.38, 0.12], [0.3, 0.44, 0.16], 0.5 + 0.5 * rows)
                } else if pick > -0.5 {
                    mix3([0.35, 0.24, 0.15], [0.42, 0.3, 0.19], 0.5 + 0.5 * rows)
                } else {
                    mix3(grass, dry_grass, 0.3)
                };
                if hedge {
                    [0.12, 0.2, 0.07]
                } else {
                    field
                }
            }),
            water: None,
            road_kind: 2.0,
            road_x: Box::new(|y| 4.0 * (y / 300.0).sin()),
            scatter: vec![sc(
                "kq-nature-countryside-low-poly-3d-models/broadleaf_tree",
                9.0,
                1.2,
                |_, _, x, y| {
                    let (ex, ey) = ((x / 120.0).fract().abs(), (y / 90.0).fract().abs());
                    if ex.min(1.0 - ex) * 120.0 < 3.0 || ey.min(1.0 - ey) * 90.0 < 3.0 {
                        1.0
                    } else {
                        0.0
                    }
                },
            )],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/barn",
                    9.0,
                    Vec3::new(-60.0, 150.0, 0.0),
                    0.0,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/grain_silos_pair",
                    16.0,
                    Vec3::new(-85.0, 175.0, 0.0),
                    0.0,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/small_farmhouse_blue",
                    7.0,
                    Vec3::new(55.0, 300.0, 0.0),
                    1.6,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/farm_windmill",
                    12.0,
                    Vec3::new(70.0, 330.0, 0.0),
                    0.0,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/wooden_water_tower",
                    10.0,
                    Vec3::new(-50.0, 420.0, 0.0),
                    0.0,
                ),
            ],
            lava: false,
            clock: 18.6,
        },
        // Jungle: steep green hills buried in broadleaf trees, palms and banana plants, a waterfall off the cliff.
        Land {
            name: "jungle",
            height: Box::new(|x, y| {
                let valley = (x - 30.0 * (y / 200.0).sin()).abs();
                sstep(20.0, 260.0, valley) * (90.0 + 70.0 * fbm(91, x, y, 220.0))
                    + 6.0 * fbm(92, x, y, 60.0)
            }),
            color: Box::new(move |_, slope, x, y| {
                let c = mix3(
                    [0.08, 0.22, 0.06],
                    [0.16, 0.3, 0.08],
                    0.5 + 0.5 * fbm(93, x, y, 18.0),
                );
                mix3(c, [0.32, 0.22, 0.14], sstep(0.55, 0.75, slope))
            }),
            water: None,
            road_kind: 0.0,
            road_x: Box::new(|y| 30.0 * (y / 200.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/tropical_tree",
                    16.0,
                    18.0,
                    |_, s, _, _| sstep(0.65, 0.4, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/cecropia_tree",
                    18.0,
                    8.0,
                    |_, s, _, _| sstep(0.65, 0.4, s),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/buriti_palm",
                    15.0,
                    4.0,
                    |_, _, _, _| 1.0,
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/banana_plant",
                    3.0,
                    25.0,
                    |_, _, _, _| 1.0,
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/yellow_ipe_tree",
                    12.0,
                    1.0,
                    |_, _, _, _| 1.0,
                ),
            ],
            placed: vec![(
                "kq-nature-countryside-low-poly-3d-models/waterfall",
                30.0,
                Vec3::new(-150.0, 380.0, 0.0),
                0.2,
            )],
            lava: false,
            clock: 18.8,
        },
        // Rice terraces: a whole hillside cut into curving steps that follow its contours, each a flooded paddy
        // mirroring the sky behind a thin earth bank, a village of huts at the foot, the lane along the bottom.
        Land {
            name: "rice-terraces",
            height: Box::new(|x, y| {
                let hill = rice_hill(x, y);
                let t = hill / 4.0;
                if hill < 1.0 {
                    hill
                } else {
                    (t.floor() + sstep(0.92, 1.0, t.fract())) * 4.0
                }
            }),
            color: Box::new(move |h, slope, x, y| {
                let rice = mix3(
                    [0.34, 0.54, 0.16],
                    [0.5, 0.64, 0.22],
                    0.5 + 0.5 * fbm(103, x, y, 12.0),
                );
                let bank = [0.3, 0.36, 0.16];
                let c = mix3(rice, bank, sstep(0.2, 0.45, slope));
                mix3(
                    c,
                    mix3(
                        [0.2, 0.34, 0.1],
                        [0.3, 0.42, 0.14],
                        0.5 + 0.5 * fbm(105, x, y, 20.0),
                    ),
                    sstep(1.0, 0.2, h),
                )
            }),
            water: Some(Box::new(|x, y| {
                // Most paddies stand flooded 30 cm deep, some planted out green.
                let hill = rice_hill(x, y);
                if hill < 4.0
                    || fbm(
                        104,
                        (hill / 4.0).floor() * 37.0,
                        (y / 140.0).floor() * 51.0,
                        1.0,
                    ) > 0.3
                {
                    return f32::MIN;
                }
                (hill / 4.0).floor() * 4.0 + 0.3
            })),
            road_kind: 2.0,
            road_x: Box::new(|y| 30.0 + 10.0 * (y / 200.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/palm_tree",
                    10.0,
                    0.5,
                    |h, s, _, _| sstep(0.3, 0.15, s) * sstep(2.0, 0.5, h),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/banana_plant",
                    3.0,
                    3.0,
                    |h, s, _, _| sstep(0.3, 0.15, s) * sstep(2.0, 0.5, h),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/tropical_tree",
                    14.0,
                    6.0,
                    |h, _, _, _| sstep(150.0, 170.0, h),
                ),
            ],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/thatched_hut",
                    5.0,
                    Vec3::new(55.0, 140.0, 0.0),
                    0.2,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/thatched_hut",
                    5.0,
                    Vec3::new(62.0, 175.0, 0.0),
                    1.4,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/thatched_hut",
                    5.0,
                    Vec3::new(52.0, 210.0, 0.0),
                    2.6,
                ),
                (
                    "kq-nature-countryside-low-poly-3d-models/stilt_lookout_post",
                    7.0,
                    Vec3::new(70.0, 240.0, 0.0),
                    0.0,
                ),
            ],
            lava: false,
            clock: 18.6,
        },
        // The volcano: a tall concave cone scored by gullies, its crater glowing, fresh lava running down its sides
        // in braided channels over black flows of old basalt, ash grey up high, the road skirting its foot.
        Land {
            name: "volcano",
            height: Box::new(|x, y| {
                let (dx, dy) = (x - 560.0, y - 760.0);
                let r = dx.hypot(dy);
                let th = dy.atan2(dx);
                let cone = (1.0 - r / 620.0).max(0.0).powf(1.7) * 480.0;
                let crater = sstep(120.0, 70.0, r) * 85.0;
                let gully = (1.0 - (th * 22.0 + 2.5 * fbm(114, x, y, 200.0)).sin().abs()).powi(4)
                    * sstep(600.0, 260.0, r)
                    * sstep(80.0, 200.0, r)
                    * 16.0;
                // Old flows: lobes of rough basalt a few metres proud of the plain.
                let lobe = sstep(0.05, 0.12, fbm(115, x, y, 160.0)) * 3.0 * sstep(450.0, 800.0, r);
                cone - crater - gully
                    + lobe
                    + 1.5 * fbm(111, x, y, 20.0)
                    + 4.0 * fbm(112, x, y, 150.0)
            }),
            color: Box::new(move |h, slope, x, y| {
                let basalt = mix3(
                    [0.06, 0.05, 0.05],
                    [0.14, 0.12, 0.11],
                    0.5 + 0.5 * fbm(113, x, y, 8.0),
                );
                let ash = mix3(
                    [0.3, 0.27, 0.25],
                    [0.4, 0.35, 0.31],
                    0.5 + 0.5 * fbm(116, x, y, 40.0),
                );
                let rim = [0.42, 0.2, 0.12];
                let c = mix3(basalt, ash, sstep(150.0, 320.0, h));
                let c = mix3(c, rim, sstep(430.0, 470.0, h));
                mix3(c, [0.2, 0.12, 0.1], sstep(0.6, 0.85, slope) * 0.5)
            }),
            water: None,
            road_kind: 0.0,
            road_x: Box::new(|y| -60.0 + 40.0 * (y / 260.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/dead_tree",
                    6.0,
                    0.4,
                    |h, _, _, _| sstep(40.0, 10.0, h),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/rock_large",
                    2.5,
                    0.8,
                    |h, _, _, _| sstep(100.0, 20.0, h),
                ),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/grass_tuft_dry",
                    0.6,
                    4.0,
                    |h, _, _, _| sstep(30.0, 5.0, h),
                ),
            ],
            placed: vec![(
                "kq-retro-town-buildings-low-poly-3d/observation_tower",
                12.0,
                Vec3::new(-80.0, 420.0, 0.0),
                0.3,
            )],
            lava: true,
            clock: 19.3,
        },
        // The delta: flat reed beds threaded with channels, the road on a low causeway, boats in the water.
        Land {
            name: "delta",
            height: Box::new(|x, y| {
                let ch = (fbm(121, x, y, 160.0) + 0.3 * fbm(122, x, y, 40.0)).abs();
                1.2 * sstep(0.03, 0.14, ch) + 0.4 * fbm(123, x, y, 30.0) - 1.0 * sstep(0.1, 0.0, ch)
            }),
            color: Box::new(move |h, _, x, y| {
                let reed = mix3(
                    [0.34, 0.36, 0.16],
                    [0.46, 0.44, 0.2],
                    0.5 + 0.5 * fbm(124, x, y, 10.0),
                );
                mix3([0.26, 0.24, 0.16], reed, sstep(0.3, 0.9, h))
            }),
            water: Some(Box::new(|_, _| 0.5)),
            road_kind: 0.0,
            road_x: Box::new(|y| 8.0 * (y / 400.0).sin()),
            scatter: vec![
                sc(
                    "kq-nature-countryside-low-poly-3d-models/reeds",
                    1.8,
                    90.0,
                    |h, _, _, _| sstep(0.6, 0.9, h),
                ),
                sc("kenney-nature/lily_large", 0.3, 4.0, |h, _, _, _| {
                    sstep(0.4, 0.2, h)
                }),
                sc(
                    "kq-nature-countryside-low-poly-3d-models/broadleaf_tree",
                    8.0,
                    0.4,
                    |h, _, _, _| sstep(1.0, 1.4, h),
                ),
            ],
            placed: vec![
                (
                    "kq-nature-countryside-low-poly-3d-models/stilt_lookout_post",
                    8.0,
                    Vec3::new(50.0, 200.0, 0.0),
                    0.0,
                ),
                (
                    "kenney-watercraft/boat-row-small",
                    1.2,
                    Vec3::new(-40.0, 150.0, 0.0),
                    0.7,
                ),
                (
                    "kenney-watercraft/boat-fishing-small",
                    4.0,
                    Vec3::new(90.0, 300.0, 0.0),
                    2.2,
                ),
            ],
            lava: false,
            clock: 18.9,
        },
    ]
}

/// The terraced hill: rising west of the lane, its contours swinging round spurs and hollows.
fn rice_hill(x: f32, y: f32) -> f32 {
    let base =
        (-x + 10.0 + 70.0 * fbm(101, x, y, 260.0) + 25.0 * (y / 90.0).sin()).clamp(0.0, 500.0);
    base * 0.34 + 8.0 * fbm(102, x, y, 200.0) * sstep(0.0, 60.0, base)
}

/// The land's still: ground, water, road, models, car, from above and behind the car.
fn land_shots(
    gpu: &mut Headless,
    lib: &mut Lib,
    car: &Car,
    out: &Path,
    only: Option<&str>,
    night: bool,
) {
    let mut models: HashMap<String, (MeshData, f32)> = HashMap::new();
    for land in lands_list() {
        if only.is_some_and(|o| o != land.name) {
            continue;
        }
        let (half, cell) = (800.0f32, 2.0f32);
        let g = (2.0 * half / cell) as usize + 1;
        let road_x = &land.road_x;
        // The road's height: the land under its line, smoothed along it.
        let road_z = |y: f32| {
            let mut s = 0.0;
            for k in -6..=6 {
                let yy = y + k as f32 * 12.0;
                s += (land.height)(road_x(yy), yy);
            }
            let z = s / 13.0;
            match &land.water {
                Some(w) => z.max(w(road_x(y), y) + 0.6),
                None => z,
            }
        };
        // A roadside fuel stop on a levelled pad, where the land has room for one.
        let station = (!matches!(
            land.name,
            "jungle" | "snow-pass" | "rice-terraces" | "forest-lake" | "cliffs"
        ))
        .then(|| Vec3::new(road_x(230.0) + 36.0, 230.0, road_z(230.0)));
        let ground = |x: f32, y: f32| {
            let d = (x - road_x(y)).abs();
            let h = (land.height)(x, y);
            let t = sstep(7.0, 22.0, d);
            let g = road_z(y) - 0.12 + (h - road_z(y) + 0.12) * t;
            match station {
                Some(st) => {
                    let k = sstep(44.0, 30.0, (x - st.x).hypot(y - st.y));
                    g + (st.z - 0.1 - g) * k
                }
                None => g,
            }
        };
        let mut hgt = vec![0f32; g * g];
        for j in 0..g {
            for i in 0..g {
                hgt[j * g + i] = ground(i as f32 * cell - half, j as f32 * cell - half);
            }
        }
        let at = |i: usize, j: usize| hgt[j.min(g - 1) * g + i.min(g - 1)];
        let mut mesh = MeshData::default();
        let mut water = MeshData::default();
        for j in 0..g {
            for i in 0..g {
                let (x, y) = (i as f32 * cell - half, j as f32 * cell - half);
                let dx = (at(i + 1, j) - at(i.saturating_sub(1), j)) / (2.0 * cell);
                let dy = (at(i, j + 1) - at(i, j.saturating_sub(1))) / (2.0 * cell);
                let nrm = Vec3::new(-dx, -dy, 1.0).normalize();
                let h = at(i, j);
                mesh.vertices.push(Vertex {
                    pos: [x, y, h],
                    normal: nrm.to_array(),
                    color: (land.color)(h, 1.0 - nrm.z * nrm.z, x, y),
                });
            }
        }
        for j in 0..g - 1 {
            for i in 0..g - 1 {
                let a = (j * g + i) as u32;
                let (b, c, d) = (a + 1, a + g as u32 + 1, a + g as u32);
                mesh.indices.extend([a, b, c, a, c, d]);
                if let Some(w) = &land.water {
                    // One level per cell, taken at its middle, so a cell never slants across two pools.
                    let k = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                    let pts = k.map(|(i, j)| {
                        Vec3::new(i as f32 * cell - half, j as f32 * cell - half, at(i, j))
                    });
                    let level = w(pts[0].x + cell * 0.5, pts[0].y + cell * 0.5);
                    let lo = pts.iter().map(|p| p.z).fold(f32::MAX, f32::min);
                    if level > -1e6 && lo < level {
                        let flat = pts.map(|p| Vec3::new(p.x, p.y, level));
                        let code = pts.map(|p| {
                            [
                                apex_render::endless::WATER_CODE + (level - p.z).clamp(-4.0, 4.0),
                                0.0,
                                0.0,
                            ]
                        });
                        water.quad_colored(flat, code);
                    }
                }
            }
        }
        // Lava: a glowing lake in the crater and braided flows running down from its rim, unlit; kept off the road.
        let mut glow = MeshData::default();
        if land.lava {
            let flows = [
                (-2.3f32, 560.0f32),
                (-2.9, 470.0),
                (2.6, 520.0),
                (-1.6, 500.0),
                (2.0, 380.0),
            ];
            for j in 0..g - 1 {
                for i in 0..g - 1 {
                    let (x, y) = (
                        i as f32 * cell - half + cell * 0.5,
                        j as f32 * cell - half + cell * 0.5,
                    );
                    if (x - road_x(y)).abs() < 60.0 {
                        continue;
                    }
                    let (dx, dy) = (x - 560.0, y - 760.0);
                    let r = dx.hypot(dy);
                    let th = dy.atan2(dx);
                    let mut heat = if r < 62.0 {
                        1.0 - 0.4 * (r / 62.0)
                    } else {
                        0.0
                    };
                    for (k, &(a, len)) in flows.iter().enumerate() {
                        if !(95.0..len).contains(&r) {
                            continue;
                        }
                        let wander = 0.32 * fbm(140 + k as u32, x, y, 260.0)
                            + 0.06 * fbm(150 + k as u32, x, y, 40.0);
                        let mut d = th - a - wander;
                        d = (d + PI).rem_euclid(2.0 * PI) - PI;
                        let dist = d.abs() * r;
                        let width = 3.0 + r * 0.014;
                        // Braids: the channel splits round crusted islands.
                        let braid = sstep(0.06, 0.1, fbm(160 + k as u32, x, y, 25.0).abs());
                        if dist < width {
                            let h = (1.0 - dist / width) * (1.0 - sstep(len * 0.7, len, r)) * braid;
                            heat = heat.max(h);
                        }
                    }
                    if heat > 0.05 {
                        let k = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                        let pts = k.map(|(i, j)| {
                            Vec3::new(
                                i as f32 * cell - half,
                                j as f32 * cell - half,
                                at(i, j) + 0.15,
                            )
                        });
                        glow.quad(pts, [1.0, 0.36, 0.07].map(|v| v * (0.35 + 0.85 * heat)));
                    }
                }
            }
        }
        // The road: 8 m of surface in the road material, a dashed centre line, edge lines.
        let mut road = MeshData::default();
        let mut marks = MeshData::default();
        let step = 4.0;
        let mut y = -half;
        while y < half - step {
            let (x0, x1) = (road_x(y), road_x(y + step));
            let (z0, z1) = (road_z(y), road_z(y + step));
            let dir = Vec3::new(x1 - x0, step, 0.0).normalize();
            let l = Vec3::new(-dir.y, dir.x, 0.0);
            let (p0, p1) = (Vec3::new(x0, y, z0), Vec3::new(x1, y + step, z1));
            let col = |across: f32| {
                [
                    0.5 + 0.5 * dir.x,
                    0.5 + 0.5 * dir.y,
                    (land.road_kind + 0.98 * across) / 6.0,
                ]
            };
            let w = if land.road_kind >= 2.0 { 3.2 } else { 4.0 };
            road.quad_colored(
                [p0 + l * w, p0 - l * w, p1 - l * w, p1 + l * w],
                [col(0.0), col(1.0), col(1.0), col(0.0)],
            );
            if land.road_kind < 2.0 {
                let up = Vec3::Z * 0.02;
                if (y / step) as i32 % 3 == 0 {
                    marks.quad(
                        [
                            p0 + l * 0.08 + up,
                            p0 - l * 0.08 + up,
                            p1 - l * 0.08 + up,
                            p1 + l * 0.08 + up,
                        ],
                        [0.8, 0.78, 0.7],
                    );
                }
                for s in [-1.0f32, 1.0] {
                    let (a, b) = (l * s * (w - 0.35), l * s * (w - 0.2));
                    marks.quad(
                        [p0 + a + up, p0 + b + up, p1 + b + up, p1 + a + up].map(|v| v),
                        [0.8, 0.78, 0.7],
                    );
                }
            }
            y += step;
        }
        // Roadside infrastructure: marker posts, power lines on wooden poles, guard rails where the land falls
        // away or the road bends hard, route signs, and the fuel stop with its forecourt lights.
        let mut infra: Vec<(&str, f32, Vec3, f32)> = Vec::new();
        let mut lamps: Vec<StreetLamp> = Vec::new();
        let w = if land.road_kind >= 2.0 { 3.2 } else { 4.0 };
        let frame = |y: f32| {
            let dir = Vec3::new(road_x(y + 2.0) - road_x(y - 2.0), 4.0, 0.0).normalize();
            (
                Vec3::new(road_x(y), y, road_z(y)),
                dir,
                Vec3::new(-dir.y, dir.x, 0.0),
            )
        };
        let mut y = -half + 20.0;
        while y < half - 20.0 {
            let (p, dir, l) = frame(y);
            let k = (y / 2.0).round() as i32;
            // Marker posts every 50 m, white with a black band and an amber reflector facing the traffic.
            if k % 25 == 0 {
                for sd in [-1.0f32, 1.0] {
                    let q = p + l * sd * (w + 1.3);
                    let gz = ground(q.x, q.y);
                    cube(
                        &mut marks,
                        Vec3::new(q.x, q.y, gz + 0.5),
                        Vec3::new(0.12, 0.12, 1.0),
                        [0.85, 0.85, 0.82],
                    );
                    cube(
                        &mut marks,
                        Vec3::new(q.x, q.y, gz + 0.88),
                        Vec3::new(0.13, 0.13, 0.16),
                        [0.05, 0.05, 0.05],
                    );
                    cube(
                        &mut marks,
                        Vec3::new(q.x, q.y, gz + 0.75) - dir * sd * 0.07,
                        Vec3::new(0.08, 0.02, 0.12),
                        [1.0, 0.55, 0.1],
                    );
                }
            }
            // Guard rails: where the ground beside the road drops or climbs steeply, or the bend is tight.
            let bend = (road_x(y + 20.0) - 2.0 * road_x(y) + road_x(y - 20.0)).abs();
            for sd in [-1.0f32, 1.0] {
                let q = p + l * sd * (w + 3.0);
                let drop = (ground(q.x + l.x * sd * 6.0, q.y + l.y * sd * 6.0) - p.z).abs();
                let outside =
                    (road_x(y + 20.0) - 2.0 * road_x(y) + road_x(y - 20.0)) * sd * l.x < 0.0;
                if drop > 3.0 || (bend > 1.2 && outside) {
                    let (p1, _, l1) = frame(y + 2.0);
                    let (a, b) = (p + l * sd * (w + 0.9), p1 + l1 * sd * (w + 0.9));
                    let grey = [0.62, 0.64, 0.66];
                    let up0 = Vec3::Z * 0.55;
                    let up1 = Vec3::Z * 0.85;
                    marks.quad([a + up0, b + up0, b + up1, a + up1], grey);
                    marks.quad([b + up0, a + up0, a + up1, b + up1], grey);
                    if k % 2 == 0 {
                        cube(
                            &mut marks,
                            a + Vec3::Z * 0.4,
                            Vec3::new(0.12, 0.12, 0.8),
                            [0.4, 0.4, 0.42],
                        );
                    }
                }
            }
            // Power line: a wooden pole every 50 m on the left, three wires sagging between them.
            if k % 25 == 12 {
                let q = p + l * (w + 6.5);
                infra.push((
                    "kq-nature-countryside-low-poly-3d-models/wooden_utility_pole",
                    9.5,
                    Vec3::new(q.x, q.y, 0.0),
                    dir.y.atan2(dir.x),
                ));
                let (p2, _, l2) = frame(y + 50.0);
                let q2 = p2 + l2 * (w + 6.5);
                let (z1, z2) = (ground(q.x, q.y) + 8.9, ground(q2.x, q2.y) + 8.9);
                for off in [-0.8f32, 0.0, 0.8] {
                    let side = l * off;
                    let mut last = Vec3::new(q.x, q.y, z1) + side;
                    for n in 1..=8 {
                        let t = n as f32 / 8.0;
                        let pt = Vec3::new(
                            q.x + (q2.x - q.x) * t,
                            q.y + (q2.y - q.y) * t,
                            z1 + (z2 - z1) * t - 1.1 * (4.0 * t * (1.0 - t)),
                        ) + l2 * off * t
                            + side * (1.0 - t);
                        let thick = Vec3::Z * 0.05;
                        marks.quad(
                            [last - thick, pt - thick, pt + thick, last + thick],
                            [0.08, 0.08, 0.08],
                        );
                        marks.quad(
                            [pt - thick, last - thick, last + thick, pt + thick],
                            [0.08, 0.08, 0.08],
                        );
                        last = pt;
                    }
                }
            }
            // Route signs every 400 m on the right: a green board on two posts.
            if k % 200 == 60 {
                let q = p - l * (w + 2.5);
                let gz = ground(q.x, q.y);
                for o in [-1.1f32, 1.1] {
                    cube(
                        &mut marks,
                        Vec3::new(q.x, q.y, gz + 1.4)
                            + l * o * 0.0
                            + Vec3::new(dir.y, -dir.x, 0.0) * 0.0
                            + l.cross(Vec3::Z) * 0.0
                            + dir.cross(Vec3::Z) * o,
                        Vec3::new(0.1, 0.1, 2.8),
                        [0.55, 0.56, 0.58],
                    );
                }
                let board = Vec3::new(q.x, q.y, gz + 2.6) - dir * 0.08;
                let along = dir.cross(Vec3::Z);
                let (hw, hh) = (1.5f32, 0.7f32);
                let c = [
                    board - along * hw - Vec3::Z * hh,
                    board + along * hw - Vec3::Z * hh,
                    board + along * hw + Vec3::Z * hh,
                    board - along * hw + Vec3::Z * hh,
                ];
                marks.quad(c, [0.06, 0.36, 0.2]);
                marks.quad([c[1], c[0], c[3], c[2]], [0.4, 0.42, 0.44]);
                let inner = |f: f32, z: f32| board - dir * 0.02 + along * f + Vec3::Z * z;
                for (z0, len) in [(0.25f32, 1.1f32), (-0.15, 0.8)] {
                    marks.quad(
                        [
                            inner(-len, z0 - 0.07),
                            inner(len, z0 - 0.07),
                            inner(len, z0 + 0.07),
                            inner(-len, z0 + 0.07),
                        ],
                        [0.9, 0.9, 0.88],
                    );
                }
            }
            y += 2.0;
        }
        if let Some(st) = station {
            let face = -FRAC_PI_2;
            let kq = "kq-retro-town-buildings-low-poly-3d";
            infra.push((
                Box::leak(format!("{kq}/fuel_station").into_boxed_str()),
                -1.0,
                st + Vec3::new(8.0, 0.0, 0.0),
                face,
            ));
            infra.push((
                Box::leak(format!("{kq}/parked_car").into_boxed_str()),
                -1.0,
                st + Vec3::new(-4.0, -14.0, 0.0),
                0.3,
            ));
            infra.push((
                Box::leak(format!("{kq}/parked_car_light").into_boxed_str()),
                -1.0,
                st + Vec3::new(-2.0, 16.0, 0.0),
                1.9,
            ));
            infra.push((
                Box::leak(format!("{kq}/street_light").into_boxed_str()),
                -1.0,
                st + Vec3::new(-14.0, -10.0, 0.0),
                0.0,
            ));
            infra.push((
                Box::leak(format!("{kq}/street_light").into_boxed_str()),
                -1.0,
                st + Vec3::new(-14.0, 10.0, 0.0),
                0.0,
            ));
            // The forecourt: a concrete apron out to the road.
            let gz = st.z - 0.05;
            let (a, b) = (
                Vec3::new(road_x(st.y) + w, st.y - 24.0, gz),
                Vec3::new(st.x + 20.0, st.y + 24.0, gz),
            );
            marks.quad(
                [a, Vec3::new(b.x, a.y, gz), b, Vec3::new(a.x, b.y, gz)],
                [0.32, 0.32, 0.33],
            );
            for o in [-10.0f32, 10.0] {
                lamps.push(lamp_at(st + Vec3::new(-14.0, o, 7.5)));
            }
        }
        // The scatter: a jittered 1 m grid per model, kept where the land's rule rolls under its density.
        if std::env::var("APEX_POSTCARD").is_ok() {
            postcard(
                land.name,
                &ground,
                &|y| Vec3::new(road_x(y), y, road_z(y)),
                &mut glow,
                &mut marks,
                &mut lamps,
                &mut infra,
            );
        }
        let mut props = MeshData::default();
        let mut rng = Rng(0x9e37_79b9 ^ (land.name.len() as u32 * 7919));
        let mut model = |lib: &Lib, key: &str, want: f32| -> (MeshData, f32) {
            models
                .entry(key.to_string())
                .or_insert_with(|| {
                    let m = load_model(&lib.find(key));
                    let (lo, _) = bounds(&m);
                    (m, lo.z)
                })
                .clone()
                .pipe(|(m, lo)| {
                    let (_, hi) = bounds(&m);
                    let s = if want < 0.0 {
                        -want
                    } else {
                        want / (hi.z - lo).max(0.01)
                    };
                    (m, s)
                })
        };
        let near = 600.0f32;
        for s in &land.scatter {
            let (m, scale) = model(lib, s.key, s.height);
            let lo = bounds(&m).0.z;
            let spacing = (10_000.0 / s.per_ha).sqrt();
            let n = (2.0 * near / spacing) as i32;
            for a in 0..n {
                for b in 0..n {
                    let x = -near + (a as f32 + rng.next()) * spacing;
                    let y = -near * 0.5 + (b as f32 + rng.next()) * spacing * 0.75 + 200.0;
                    if (x - road_x(y)).abs() < 9.0
                        || station.is_some_and(|st| (x - st.x).hypot(y - st.y) < 40.0)
                    {
                        continue;
                    }
                    let (i, j) = (((x + half) / cell) as usize, ((y + half) / cell) as usize);
                    let h = at(i, j);
                    let dx = (at(i + 1, j) - at(i.saturating_sub(1), j)) / (2.0 * cell);
                    let dy = (at(i, j + 1) - at(i, j.saturating_sub(1))) / (2.0 * cell);
                    let nz2 = 1.0 / (1.0 + dx * dx + dy * dy);
                    if let Some(w) = &land.water {
                        if h < w(x, y) - 0.2 && !s.key.contains("lily") && !s.key.contains("reeds")
                        {
                            continue;
                        }
                    }
                    if rng.next() > (s.rule)(h, 1.0 - nz2, x, y) {
                        continue;
                    }
                    let k = scale * (0.75 + 0.5 * rng.next());
                    props.append(
                        &m,
                        Mat4::from_scale_rotation_translation(
                            Vec3::splat(k),
                            Quat::from_rotation_z(rng.next() * std::f32::consts::TAU),
                            Vec3::new(x, y, h - lo * k - 0.1),
                        ),
                    );
                }
            }
        }
        for (key, want, p, turn) in land.placed.iter().chain(infra.iter()) {
            let (m, scale) = model(lib, key, *want);
            let lo = bounds(&m).0.z;
            let (i, j) = (
                ((p.x + half) / cell) as usize,
                ((p.y + half) / cell) as usize,
            );
            let mut z = at(i, j);
            if let Some(w) = &land.water {
                if key.contains("watercraft") {
                    z = w(p.x, p.y);
                }
            }
            props.append(
                &m,
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(scale),
                    Quat::from_rotation_z(*turn),
                    Vec3::new(p.x, p.y, z - lo * scale),
                ),
            );
        }
        let ids = [&mesh, &water, &glow, &road, &marks, &props].map(|m| {
            if m.indices.is_empty() {
                None
            } else {
                Some(gpu.renderer.add_mesh(&gpu.device, m))
            }
        });
        let alpha = [1.0, 0.0, 0.0, apex_render::endless::ROAD_MATERIAL, 1.0, 1.0];
        let mut items: Vec<DrawItem> = ids
            .iter()
            .zip(alpha)
            .filter_map(|(id, a)| {
                id.map(|mesh| DrawItem {
                    mesh,
                    model: Mat4::IDENTITY,
                    color: [1.0, 1.0, 1.0, a],
                })
            })
            .collect();
        let cy = 0.0;
        let car_at = Vec3::new(road_x(cy) - 1.8, cy, road_z(cy) + 0.02);
        let ahead = Vec3::new(road_x(cy + 10.0) - road_x(cy), 10.0, 0.0).normalize();
        let heading = ahead.y.atan2(ahead.x);
        car.items(car_at, heading, &mut items);
        let clock = if night { None } else { Some(land.clock) };
        let (mut style, atmo) = look(clock);
        style.fog_density *= 0.25;
        let left = Vec3::new(-ahead.y, ahead.x, 0.0);
        // Turn the wide view towards what the land is about: the sea, the cliff face, the terraced hill.
        let (yaw, lift) = match land.name {
            "beach" => (-0.75, 0.0),
            "cliffs" => (-0.9, 0.0),
            "rice-terraces" => (1.1, 25.0),
            "forest-lake" => (-0.55, 40.0),
            "volcano" => (-0.75, 25.0),
            "dunes" => (0.0, 14.0),
            _ => (0.0, 0.0),
        };
        let views = [
            (
                "wide",
                Camera {
                    eye: car_at - ahead * 30.0 + left * 6.0 + Vec3::Z * (22.0 + lift),
                    target: car_at + (Quat::from_rotation_z(yaw) * ahead) * 160.0 + Vec3::Z * 2.0,
                    near: 0.5,
                    far: 6000.0,
                    fov_scale: 1.0,
                },
            ),
            ("chase", Camera::chase(car_at, ahead, 7.5, 2.4)),
        ];
        // Cliffs from the sea, so the face shows.
        let mut views = views.to_vec();
        if land.name == "cliffs" {
            views.push((
                "from-sea",
                Camera {
                    eye: Vec3::new(420.0, -120.0, 18.0),
                    target: Vec3::new(90.0, 120.0, 22.0),
                    near: 0.5,
                    far: 6000.0,
                    fov_scale: 1.0,
                },
            ));
        }
        if std::env::var("APEX_POSTCARD").is_ok() {
            let road = |y: f32| Vec3::new(road_x(y), y, road_z(y));
            let shot = |eye: Vec3, target: Vec3| Camera {
                eye,
                target,
                near: 0.5,
                far: 6000.0,
                fov_scale: 1.0,
            };
            views.retain(|(v, _)| *v == "chase");
            match land.name {
                "cliffs" => views.push((
                    "postcard",
                    shot(
                        road(40.0) + Vec3::new(-30.0, 0.0, 28.0),
                        Vec3::new(160.0, 260.0, 20.0),
                    ),
                )),
                "canyon" => views.push((
                    "postcard",
                    shot(
                        road(70.0) + Vec3::new(4.0, 0.0, 3.0),
                        road(150.0) + Vec3::Z * 12.0,
                    ),
                )),
                "vineyards" => views.push((
                    "postcard",
                    shot(
                        road(95.0) + Vec3::new(5.0, 0.0, 4.5),
                        road(190.0) + Vec3::new(-30.0, 0.0, 9.0),
                    ),
                )),
                "volcano" => views.push((
                    "postcard",
                    shot(
                        road(150.0) + Vec3::new(-62.0, -66.0, 16.0),
                        Vec3::new(560.0, 760.0, 150.0),
                    ),
                )),
                _ => {}
            }
        }
        for (view, camera) in views {
            let scene = Scene {
                camera,
                items: items.clone(),
                atmosphere: atmo,
                lamp: car.lamp(car_at, heading, &atmo),
                street_lights: street::nearest_lights(&lamps, camera.target, atmo.street.max(1.0)),
                ..Default::default()
            };
            let (w, h) = (1920, 1080);
            gpu.render(w, h, &scene, &style);
            let (px, _) = gpu.render(w, h, &scene, &style);
            let tag = if night { "-night" } else { "" };
            save(out, &format!("land-{}-{view}{tag}", land.name), &px, w, h);
        }
        eprintln!(
            "{}: {} ground tris, {} model tris",
            land.name,
            mesh.indices.len() / 3,
            props.indices.len() / 3
        );
    }
}

/// A box `size` across, its middle at `c`, into `m`.
fn cube(m: &mut MeshData, c: Vec3, size: Vec3, color: [f32; 3]) {
    let h = size * 0.5;
    let p = |x: f32, y: f32, z: f32| c + Vec3::new(x * h.x, y * h.y, z * h.z);
    m.quad(
        [
            p(-1., -1., 1.),
            p(1., -1., 1.),
            p(1., 1., 1.),
            p(-1., 1., 1.),
        ],
        color,
    );
    m.quad(
        [
            p(-1., -1., -1.),
            p(1., -1., -1.),
            p(1., -1., 1.),
            p(-1., -1., 1.),
        ],
        color,
    );
    m.quad(
        [
            p(1., 1., -1.),
            p(-1., 1., -1.),
            p(-1., 1., 1.),
            p(1., 1., 1.),
        ],
        color,
    );
    m.quad(
        [
            p(1., -1., -1.),
            p(1., 1., -1.),
            p(1., 1., 1.),
            p(1., -1., 1.),
        ],
        color,
    );
    m.quad(
        [
            p(-1., 1., -1.),
            p(-1., -1., -1.),
            p(-1., -1., 1.),
            p(-1., 1., 1.),
        ],
        color,
    );
}

trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}
impl<T> Pipe for T {}

/// Postcard places: one-of-a-kind set pieces for the "make the island fun" stills (APEX_POSTCARD=1). A lighthouse
/// with a sweeping beam on the cliffs, a rock arch over the canyon road, a lantern festival with a big wheel in the
/// vineyards, and a bridge over a lava river under the volcano.
#[allow(clippy::too_many_arguments)]
fn postcard(
    name: &str,
    ground: &dyn Fn(f32, f32) -> f32,
    road: &dyn Fn(f32) -> Vec3,
    glow: &mut MeshData,
    marks: &mut MeshData,
    lamps: &mut Vec<StreetLamp>,
    infra: &mut Vec<(&'static str, f32, Vec3, f32)>,
) {
    let warm = |c: [f32; 3], k: f32| c.map(|v| v * k);
    match name {
        "cliffs" => {
            // Tower: 14 rings tapering from 4.4 m to 2.6 m, red and white bands, on the cliff top.
            // On the cliff top, 14 m back from the edge.
            let y = 210.0f32;
            let mut x = 40.0f32;
            while ground(x, y) > 30.0 && x < 300.0 {
                x += 2.0;
            }
            x -= 14.0;
            let z0 = ground(x, y);
            let rings = 14;
            for r in 0..rings {
                let t = r as f32 / rings as f32;
                let wd = 4.4 - 1.8 * t;
                let col = if (r / 2) % 2 == 0 {
                    [0.92, 0.9, 0.86]
                } else {
                    [0.7, 0.12, 0.1]
                };
                cube(
                    marks,
                    Vec3::new(x, y, z0 + 1.0 + r as f32 * 2.0),
                    Vec3::new(wd, wd, 2.0),
                    col,
                );
            }
            let top = z0 + 1.0 + rings as f32 * 2.0;
            cube(
                marks,
                Vec3::new(x, y, top),
                Vec3::new(4.2, 4.2, 0.4),
                [0.15, 0.15, 0.16],
            );
            cube(
                glow,
                Vec3::new(x, y, top + 1.6),
                Vec3::new(2.4, 2.4, 2.6),
                [1.6, 1.35, 0.8],
            );
            cube(
                marks,
                Vec3::new(x, y, top + 3.3),
                Vec3::new(2.8, 2.8, 0.8),
                [0.12, 0.12, 0.13],
            );
            lamps.push(StreetLamp {
                foot: Vec3::new(x, y, z0),
                head: Vec3::new(x, y, top + 1.6),
                color: [1.0, 0.85, 0.55],
                reach: street::LAMP_REACH * 2.5,
            });
            // The beam: a long wedge out to sea, bright at the lamp and fading to nothing.
            let head = Vec3::new(x, y, top + 1.6);
            let dir = Vec3::new(0.9, 0.3, -0.03).normalize();
            let side = dir.cross(Vec3::Z).normalize();
            for (len, wide, k) in [(300.0f32, 10.0f32, 0.8f32)] {
                let far = head + dir * len;
                for up in [side, Vec3::Z] {
                    glow.quad_colored(
                        [
                            head - up * 0.9,
                            head + up * 0.9,
                            far + up * wide,
                            far - up * wide,
                        ],
                        [
                            warm([1.0, 0.85, 0.55], k),
                            warm([1.0, 0.85, 0.55], k),
                            [0.04, 0.035, 0.08],
                            [0.04, 0.035, 0.08],
                        ],
                    );
                    glow.quad_colored(
                        [
                            head + up * 0.9,
                            head - up * 0.9,
                            far - up * wide,
                            far + up * wide,
                        ],
                        [
                            warm([1.0, 0.85, 0.55], k),
                            warm([1.0, 0.85, 0.55], k),
                            [0.04, 0.035, 0.08],
                            [0.04, 0.035, 0.08],
                        ],
                    );
                }
            }
            infra.push((
                "kq-nature-countryside-low-poly-3d-models/stone_shelter",
                4.5,
                Vec3::new(x - 14.0, y - 8.0, 0.0),
                0.4,
            ));
            for (dx, dy) in [(-10.0f32, -2.0f32), (-6.0, 6.0)] {
                cube(
                    glow,
                    Vec3::new(x + dx, y + dy, z0 + 1.2),
                    Vec3::new(0.8, 0.1, 0.6),
                    [1.2, 0.8, 0.4],
                );
            }
        }
        "canyon" => {
            // A natural arch: blocks of banded rock on a half circle over the road, its legs into the floor.
            let c = road(160.0);
            let (r_in, thick) = (17.0f32, 7.0f32);
            let n = 90;
            for i in 0..=n {
                let a = PI * i as f32 / n as f32;
                let rr = r_in + thick * 0.5 + 1.5 * (a * 5.0).sin();
                let p = c + Vec3::new(rr * a.cos(), 0.0, rr * a.sin() * 1.15);
                let band = 0.9 + 0.12 * ((p.z * 0.7).sin());
                let col = [0.72 * band, 0.38 * band, 0.2 * band];
                let deep = 11.0 + 3.0 * (a * 3.0).cos();
                cube(marks, p, Vec3::new(thick * 0.6, deep, thick * 0.9), col);
            }
            for s in [-1.0f32, 1.0] {
                for k in 0..4 {
                    let p = c + Vec3::new(
                        s * (r_in + thick * 0.5 + k as f32 * 2.5),
                        0.0,
                        -2.0 + k as f32,
                    );
                    cube(
                        marks,
                        p,
                        Vec3::new(thick + 3.0, 14.0, 8.0),
                        [0.62, 0.33, 0.18],
                    );
                }
            }
        }
        "vineyards" => {
            // String lights over the road between poles, warm bulbs of a few colours.
            let bulbs = [
                [1.4, 0.95, 0.45],
                [1.3, 0.5, 0.3],
                [0.6, 1.0, 0.6],
                [1.2, 1.1, 0.7],
            ];
            let mut y = 110.0f32;
            let mut k = 0usize;
            while y < 260.0 {
                let p = road(y);
                let (a, b) = (p + Vec3::new(-7.5, 0.0, 0.0), p + Vec3::new(7.5, 0.0, 0.0));
                for q in [a, b] {
                    cube(
                        marks,
                        q + Vec3::Z * 3.2,
                        Vec3::new(0.18, 0.18, 6.4),
                        [0.25, 0.2, 0.15],
                    );
                }
                for n in 0..=14 {
                    let t = n as f32 / 14.0;
                    let pt = a + (b - a) * t + Vec3::Z * (6.2 - 1.4 * 4.0 * t * (1.0 - t));
                    cube(glow, pt, Vec3::splat(0.32), bulbs[(n + k) % 4]);
                }
                k += 1;
                y += 14.0;
            }
            for y in [130.0f32, 190.0, 240.0] {
                let p = road(y);
                lamps.push(StreetLamp {
                    foot: p,
                    head: p + Vec3::Z * 6.0,
                    color: [1.0, 0.75, 0.45],
                    reach: street::LAMP_REACH * 1.6,
                });
            }
            // Market stalls along the left side, each with a lit counter.
            let kq = "kq-retro-town-buildings-low-poly-3d";
            for (i, y) in [125.0f32, 150.0, 175.0, 215.0].into_iter().enumerate() {
                let p = road(y) + Vec3::new(-14.0, 0.0, 0.0);
                infra.push((
                    Box::leak(format!("{kq}/service_tent").into_boxed_str()),
                    3.6,
                    Vec3::new(p.x, p.y, 0.0),
                    FRAC_PI_2,
                ));
                cube(
                    glow,
                    p + Vec3::new(2.5, 0.0, 1.2),
                    Vec3::new(0.3, 3.0, 0.5),
                    bulbs[i % 4],
                );
            }
            // The big wheel: rim, spokes and lit cabins, standing in the field beyond the stalls.
            let (cx, cy) = (road(205.0).x - 48.0, 205.0f32);
            let gz = ground(cx, cy);
            let (rad, hub) = (15.0f32, gz + 18.0);
            for s in [-1.0f32, 1.0] {
                for leg in [-1.0f32, 1.0] {
                    for n in 0..8 {
                        let t = n as f32 / 8.0;
                        let p = Vec3::new(
                            cx + leg * 7.0 * (1.0 - t),
                            cy + s * 2.0,
                            gz + (hub - gz) * t,
                        );
                        cube(marks, p, Vec3::new(0.5, 0.5, 2.6), [0.5, 0.52, 0.55]);
                    }
                }
            }
            let segs = 40;
            for i in 0..segs {
                let a = i as f32 / segs as f32 * std::f32::consts::TAU;
                let p = Vec3::new(cx + rad * a.cos(), cy, hub + rad * a.sin());
                cube(
                    glow,
                    p,
                    Vec3::new(0.9, 0.35, 0.9),
                    if i % 2 == 0 {
                        [1.5, 0.4, 0.6]
                    } else {
                        [0.5, 0.9, 1.5]
                    },
                );
                if i % 5 == 0 {
                    for n in 1..8 {
                        let t = n as f32 / 8.0;
                        cube(
                            marks,
                            Vec3::new(cx + rad * t * a.cos(), cy, hub + rad * t * a.sin()),
                            Vec3::splat(0.35),
                            [0.6, 0.62, 0.65],
                        );
                    }
                    cube(
                        glow,
                        p - Vec3::Z * 1.6,
                        Vec3::new(1.4, 1.2, 1.4),
                        [1.3, 1.0, 0.55],
                    );
                }
            }
            cube(
                glow,
                Vec3::new(cx, cy, hub),
                Vec3::splat(1.2),
                [1.6, 1.4, 1.0],
            );
            lamps.push(StreetLamp {
                foot: Vec3::new(cx, cy, gz),
                head: Vec3::new(cx, cy, hub),
                color: [1.0, 0.55, 0.7],
                reach: street::LAMP_REACH * 3.0,
            });
        }
        "volcano" => {
            // A lava river crossing under the road, wandering across the plain, and a stone bridge over it.
            let yc = 150.0f32;
            let mut x = -420.0f32;
            while x < 420.0 {
                let wob = |x: f32| yc + 18.0 * (x / 70.0).sin() + 9.0 * (x / 23.0).sin();
                let (y0, y1) = (wob(x), wob(x + 3.0));
                let rx = road(y0).x;
                if (x - rx).abs() > 9.0 {
                    let wd = 4.0 + 1.5 * (x / 41.0).sin();
                    for (a, b, k) in [
                        (-wd, wd, 1.0f32),
                        (-wd * 1.8, -wd, 0.35),
                        (wd, wd * 1.8, 0.35),
                    ] {
                        let p = |xx: f32, yy: f32| Vec3::new(xx, yy, ground(xx, yy) + 0.2);
                        glow.quad(
                            [
                                p(x, y0 + a),
                                p(x + 3.0, y1 + a),
                                p(x + 3.0, y1 + b),
                                p(x, y0 + b),
                            ],
                            warm([1.3, 0.42, 0.08], k * (0.8 + 0.3 * (x * 0.37).sin())),
                        );
                    }
                }
                x += 3.0;
            }
            let mut y = yc - 22.0;
            while y < yc + 22.0 {
                let p = road(y);
                for s in [-1.0f32, 1.0] {
                    cube(
                        marks,
                        p + Vec3::new(s * 4.6, 0.0, 0.5),
                        Vec3::new(0.7, 2.1, 1.0),
                        [0.2, 0.19, 0.19],
                    );
                }
                y += 2.0;
            }
            for s in [-1.0f32, 1.0] {
                let p = road(yc + s * 22.0);
                lamps.push(StreetLamp {
                    foot: p,
                    head: p + Vec3::new(5.0, 0.0, 5.0),
                    color: SODIUM,
                    reach: street::LAMP_REACH,
                });
            }
        }
        _ => {}
    }
}
