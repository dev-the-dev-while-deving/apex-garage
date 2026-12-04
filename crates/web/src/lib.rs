//! The browser side of the game: draws the world into a `<canvas>` with the pixel renderer.
//!
//! The physics runs separately in a Web Worker (`apex-web-sim`) and posts its state each tick; the page
//! passes the newest state to [`Game::set_state`] and calls [`Game::frame`] once per animation frame.

use apex_render::{
    car_items, racing_line_mesh, scenery_items, track_mesh, Camera, CarDims, CarLook, CarMeshes,
    CarPose, DrawItem, EndlessScene, MeshId, Renderer, Scene, StyleDials, WheelPose, PRESETS,
};
use glam::{Mat4, Quat, Vec3};
use wasm_bindgen::prelude::*;

const MX5: &str = include_str!("../../../vehicles/mx5-nd2.json");
const TEST_LOOP: &str = include_str!("../../../tracks/test-loop.json");

/// Camera views the player can cycle through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Chase,
    Far,
    Bonnet,
}

impl View {
    fn from_index(i: u32) -> Self {
        match i % 3 {
            1 => View::Far,
            2 => View::Bonnet,
            _ => View::Chase,
        }
    }
}

/// The renderer plus what it draws, independent of the browser so it can be tested natively.
pub struct World {
    pub track: MeshId,
    /// The track's ground heights, for laying the racing line and the cars' shadows on hills.
    pub terrain: apex_spec::Terrain,
    pub scenery: Vec<DrawItem>,
    pub dims: CarDims,
    pub meshes: CarMeshes,
    pub look: CarLook,
    pub pose: CarPose,
    /// The best-lap ghost's body position and rotation, when one is replaying.
    pub ghost: Option<(Vec3, Quat)>,
    pub ghost_look: CarLook,
    /// Other players' cars in an online race: position, rotation and paint. Drawn with this car's shape.
    pub others: Vec<(Vec3, Quat, [f32; 3])>,
    /// The racing line painted on the track, and whether to draw it.
    pub racing_line: Option<MeshId>,
    pub show_racing_line: bool,
    pub camera: Camera,
    pub view: View,
    camera_ready: bool,
    /// Endless mode's generated world, drawn instead of the track while it is set.
    pub endless: Option<EndlessScene>,
    /// Whether the endless world still needs its first full build.
    endless_fresh: bool,
}

impl World {
    pub fn new(renderer: &mut Renderer, device: &wgpu::Device) -> Result<Self, String> {
        let spec = apex_spec::parse_vehicle(MX5).map_err(|e| e.to_string())?;
        let track = apex_spec::parse_track(TEST_LOOP).map_err(|e| e.to_string())?;
        let dims = CarDims::from_spec(&spec).ok_or("vehicle has no body or tyres")?;
        let meshes = CarMeshes::new(renderer, device, &dims);
        let track_id = renderer.add_mesh(device, &track_mesh(&track));
        let scenery = scenery_items(&track, renderer.box_mesh(), renderer.cone_mesh());
        let start = track.centreline(2.0)[0];
        let heading = start.dir[1].atan2(start.dir[0]) as f32;
        let position = Vec3::new(start.pos[0] as f32, start.pos[1] as f32, dims.cg_height);
        let pose = CarPose {
            position,
            rotation: Quat::from_rotation_z(heading),
            wheels: rest_wheels(&dims),
            ground_z: 0.0,
        };
        Ok(Self {
            track: track_id,
            terrain: apex_spec::Terrain::new(&track),
            scenery,
            dims,
            meshes,
            ghost: None,
            ghost_look: CarLook {
                paint: [0.55, 0.85, 1.0],
                ghost: true,
                ..Default::default()
            },
            look: CarLook::default(),
            others: Vec::new(),
            racing_line: None,
            show_racing_line: false,
            pose,
            camera: Camera::default(),
            view: View::Chase,
            camera_ready: false,
            endless: None,
            endless_fresh: false,
        })
    }

    /// Use a different vehicle (after the garage fits parts): rebuilds the body for its dimensions.
    pub fn set_vehicle(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        spec: &apex_spec::Vehicle,
    ) -> Result<(), String> {
        let dims = CarDims::from_spec(spec).ok_or("vehicle has no body or tyres")?;
        if dims != self.dims {
            self.dims = dims;
            self.meshes = CarMeshes::new(renderer, device, &dims);
            self.pose.wheels = rest_wheels(&dims);
        }
        Ok(())
    }

    /// Lay out a different track (from the editor or a shared link): rebuilds the ground and scenery.
    pub fn set_track(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        track: &apex_spec::Track,
    ) {
        renderer.replace_mesh(device, self.track, &track_mesh(track));
        self.scenery = scenery_items(track, renderer.box_mesh(), renderer.cone_mesh());
        self.terrain = apex_spec::Terrain::new(track);
        self.camera_ready = false;
    }

    /// Paint the racing line from `[x, y, speed, phase, ...]` (see `apex-web-sim`'s `SimCore::racing_line`).
    pub fn set_racing_line(
        &mut self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        points: &[f32],
    ) {
        let ter = &self.terrain;
        let mesh = racing_line_mesh(points, |x, y| ter.height(x as f64, y as f64) as f32);
        match self.racing_line {
            Some(id) => renderer.replace_mesh(device, id, &mesh),
            None => self.racing_line = Some(renderer.add_mesh(device, &mesh)),
        }
    }

    /// Take the car's pose from the physics state array (see `apex-web-sim`'s `Session::state`).
    pub fn set_state(&mut self, s: &[f32]) {
        if s.len() < 27 {
            return;
        }
        self.pose.position = Vec3::new(s[0], s[1], s[2]);
        self.pose.ground_z = self.ground_z(self.pose.position);
        self.pose.rotation = Quat::from_xyzw(s[3], s[4], s[5], s[6]).normalize();
        for i in 0..4 {
            let o = 7 + i * 5;
            self.pose.wheels[i] = WheelPose {
                centre: Vec3::new(s[o], s[o + 1], s[o + 2]),
                spin: s[o + 3],
                steer: s[o + 4],
            };
        }
    }

    fn ground_z(&self, p: Vec3) -> f32 {
        if let Some(e) = &self.endless {
            return e.height(p.x, p.y);
        }
        self.terrain.height(p.x as f64, p.y as f64) as f32
    }

    fn target_camera(&self) -> Camera {
        let fwd = self.pose.rotation * Vec3::X;
        let flat = Vec3::new(fwd.x, fwd.y, 0.0).normalize_or(Vec3::X);
        let pos = self.pose.position;
        match self.view {
            View::Chase => Camera::chase(pos, flat, 7.5, 2.6),
            View::Far => Camera::chase(pos, flat, 13.0, 5.0),
            View::Bonnet => {
                let up = self.pose.rotation * Vec3::Z;
                let eye = pos + fwd * 0.2 + up * (1.05 - self.dims.cg_height + 0.25);
                Camera {
                    eye,
                    target: eye + fwd * 20.0 - up * 0.8,
                    near: 0.1,
                    ..Default::default()
                }
            }
        }
    }

    /// Switch to Endless mode's world generated from `seed` (`None` goes back to the track).
    pub fn set_endless(&mut self, seed: Option<u64>) {
        self.endless = seed.map(EndlessScene::new);
        self.endless_fresh = true;
        self.camera_ready = false;
    }

    /// Build the endless world around the car: everything in view the first time, then two tiles a frame.
    pub fn update_endless(&mut self, renderer: &mut Renderer, device: &wgpu::Device) {
        let car = self.pose.position;
        if let Some(e) = &mut self.endless {
            let budget = if self.endless_fresh { 1000 } else { 2 };
            e.update(renderer, device, car, budget);
            self.endless_fresh = false;
        }
    }

    /// Move the camera towards its view for a frame of `dt` seconds.
    pub fn update_camera(&mut self, dt: f32) {
        let target = self.target_camera();
        if !self.camera_ready || self.view == View::Bonnet {
            self.camera = target;
            self.camera_ready = true;
            return;
        }
        // Frame-rate independent easing.
        let k_eye = 1.0 - (-dt * 7.0).exp();
        let k_target = 1.0 - (-dt * 12.0).exp();
        self.camera.eye = self.camera.eye.lerp(target.eye, k_eye);
        self.camera.target = self.camera.target.lerp(target.target, k_target);
        self.camera.near = target.near;
    }

    pub fn scene(&self, renderer: &Renderer) -> Scene {
        let mut items = Vec::with_capacity(self.scenery.len() + 160);
        if let Some(e) = &self.endless {
            e.items(&mut items);
        } else {
            items.push(DrawItem {
                mesh: self.track,
                model: Mat4::IDENTITY,
                color: [1.0; 4],
            });
            if let (Some(mesh), true) = (self.racing_line, self.show_racing_line) {
                items.push(DrawItem {
                    mesh,
                    model: Mat4::IDENTITY,
                    color: [1.0; 4],
                });
            }
            items.extend(self.scenery.iter().copied());
        }
        let _ = renderer;
        items.extend(car_items(&self.dims, &self.pose, &self.look, &self.meshes));
        if let Some((position, rotation)) = self.ghost {
            let pose = CarPose {
                position,
                rotation,
                wheels: rest_wheels(&self.dims),
                ground_z: self.ground_z(position),
            };
            items.extend(car_items(&self.dims, &pose, &self.ghost_look, &self.meshes));
        }
        for &(position, rotation, paint) in &self.others {
            let pose = CarPose {
                position,
                rotation,
                wheels: rest_wheels(&self.dims),
                ground_z: self.ground_z(position),
            };
            let look = CarLook {
                paint,
                ..Default::default()
            };
            items.extend(car_items(&self.dims, &pose, &look, &self.meshes));
        }
        Scene {
            camera: self.camera,
            items,
        }
    }
}

/// Wheels at rest, for a car that isn't driven by the physics (the starting grid, the ghost).
fn rest_wheels(d: &CarDims) -> [WheelPose; 4] {
    let wheel = |x: f32, y: f32| WheelPose {
        centre: Vec3::new(x, y, d.tyre_radius - d.cg_height),
        spin: 0.0,
        steer: 0.0,
    };
    let (front, rear, half) = (d.cg_to_front, d.cg_to_front - d.wheelbase, d.width * 0.43);
    [
        wheel(front, half),
        wheel(front, -half),
        wheel(rear, half),
        wheel(rear, -half),
    ]
}

/// The game's renderer, bound to a canvas.
#[wasm_bindgen]
pub struct Game {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    world: World,
    style: StyleDials,
    backend: String,
}

#[wasm_bindgen]
impl Game {
    /// Set up WebGPU (or WebGL2 where WebGPU is missing) on `canvas`.
    #[cfg(target_arch = "wasm32")]
    pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<Game, JsError> {
        console_error_panic_hook::set_once();
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
        let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        })
        .await;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| JsError::new(&format!("canvas: {e}")))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| JsError::new(&format!("no graphics adapter: {e}")))?;
        let backend = match adapter.get_info().backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU",
            _ => "WebGL2",
        }
        .to_string();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("apex"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| JsError::new(&format!("graphics device: {e}")))?;
        let caps = surface.get_capabilities(&adapter);
        // Prefer a plain (non-sRGB) format; the renderer converts when the target is sRGB.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: Default::default(),
            width,
            height,
            desired_maximum_frame_latency: 2,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let mut renderer = Renderer::new(&device, format);
        let world = World::new(&mut renderer, &device).map_err(|e| JsError::new(&e))?;
        Ok(Game {
            surface,
            config,
            device,
            queue,
            renderer,
            world,
            style: StyleDials::preset("arcade").unwrap_or_default(),
            backend,
        })
    }

    /// "WebGPU" or "WebGL2".
    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    /// Replace the style dials with a JSON object (as in the preset files). Missing dials take defaults.
    pub fn set_style(&mut self, json: &str) -> Result<(), JsError> {
        self.style = StyleDials::from_json(json)
            .map_err(|e| JsError::new(&e.to_string()))?
            .sanitized();
        Ok(())
    }

    pub fn style_json(&self) -> String {
        self.style.to_json()
    }

    /// The built-in preset `name` as JSON, or undefined.
    pub fn preset(name: &str) -> Option<String> {
        StyleDials::preset(name).map(|s| s.to_json())
    }

    pub fn preset_names() -> Vec<String> {
        PRESETS.iter().map(|(n, _)| n.to_string()).collect()
    }

    pub fn set_state(&mut self, state: &[f32]) {
        self.world.set_state(state);
    }

    /// 0 chase, 1 far chase, 2 bonnet.
    pub fn set_view(&mut self, view: u32) {
        self.world.view = View::from_index(view);
    }

    pub fn set_paint(&mut self, r: f32, g: f32, b: f32) {
        self.world.look.paint = [r, g, b];
    }

    /// Place the best-lap ghost: `[x, y, z, qx, qy, qz, qw]`. An empty array hides it.
    pub fn set_ghost(&mut self, pose: &[f32]) {
        self.world.ghost = (pose.len() >= 7).then(|| {
            (
                Vec3::new(pose[0], pose[1], pose[2]),
                Quat::from_xyzw(pose[3], pose[4], pose[5], pose[6]).normalize(),
            )
        });
    }

    /// Place the other players' cars: 10 numbers each, `[x, y, z, qx, qy, qz, qw, r, g, b]`. Empty hides them.
    pub fn set_others(&mut self, cars: &[f32]) {
        self.world.others = cars
            .chunks_exact(10)
            .map(|c| {
                (
                    Vec3::new(c[0], c[1], c[2]),
                    Quat::from_xyzw(c[3], c[4], c[5], c[6]).normalize(),
                    [c[7], c[8], c[9]],
                )
            })
            .collect();
    }

    /// Paint the racing line: `[x, y, speed, phase, ...]` from the physics worker.
    pub fn set_racing_line(&mut self, points: &[f32]) {
        self.world
            .set_racing_line(&mut self.renderer, &self.device, points);
    }

    /// Show or hide the racing line.
    pub fn show_racing_line(&mut self, show: bool) {
        self.world.show_racing_line = show;
    }

    /// Switch to another track file (JSON). The physics worker must be restarted on the same track.
    pub fn set_track(&mut self, json: &str) -> Result<(), JsError> {
        let track = apex_spec::parse_track(json).map_err(|e| JsError::new(&e.to_string()))?;
        let problems = track.problems();
        if !problems.is_empty() {
            return Err(JsError::new(&problems.join("; ")));
        }
        self.world
            .set_track(&mut self.renderer, &self.device, &track);
        Ok(())
    }

    /// Draw Endless mode's world generated from `seed` (the physics worker must run the same seed).
    pub fn set_endless(&mut self, seed: u32) {
        self.world.set_endless(Some(seed as u64));
    }

    /// Go back to drawing the track after Endless mode.
    pub fn clear_endless(&mut self) {
        self.world.set_endless(None);
    }

    /// Switch to another vehicle file (JSON), e.g. the garage's current build.
    pub fn set_vehicle(&mut self, json: &str) -> Result<(), JsError> {
        let spec = apex_spec::parse_vehicle(json).map_err(|e| JsError::new(&e.to_string()))?;
        self.world
            .set_vehicle(&mut self.renderer, &self.device, &spec)
            .map_err(|e| JsError::new(&e))
    }

    /// Draw one frame at the canvas's current size. `dt` is the time since the last frame, s.
    /// Returns the resolution the world was drawn at, as `[width, height]`.
    pub fn frame(&mut self, width: u32, height: u32, dt: f32) -> Vec<u32> {
        let (width, height) = (width.max(1), height.max(1));
        if width != self.config.width || height != self.config.height {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
        self.world.update_endless(&mut self.renderer, &self.device);
        self.world.update_camera(dt.clamp(0.0, 0.1));
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return vec![0, 0];
            }
            _ => return vec![0, 0],
        };
        let view = texture.texture.create_view(&Default::default());
        let scene = self.world.scene(&self.renderer);
        let info = self.renderer.render(
            &self.device,
            &self.queue,
            &view,
            width,
            height,
            &scene,
            &self.style,
        );
        self.queue.present(texture);
        vec![info.low_res.0, info.low_res.1]
    }
}
