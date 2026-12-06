//! The GPU renderer: three passes.
//!
//! 1. Scene: the 3D world at screen size divided by the pixel size, into colour plus a small G-buffer.
//! 2. Pixel pass: sky, outlines, colour grade, palette and dithering, still at low resolution.
//! 3. Upscale: the low-resolution image blown up to the screen with square pixels.
//!
//! Only features that also work on WebGL2 are used (no compute, no storage buffers, 8-bit render targets),
//! so the same renderer runs on WebGPU and the WebGL2 fallback.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::mesh::{MeshData, Vertex};
use crate::scene::{MeshId, Scene};
use crate::style::{parse_hex, StyleDials, MAX_PALETTE};

const LOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Headlight brightness on a surface they face, at the lamp (fading to nothing at [`LAMP_RANGE`] m).
const LAMP_STRENGTH: f32 = 1.4;
const LAMP_RANGE: f32 = 70.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    fog: [f32; 4],
    lamp_pos: [f32; 4],
    lamp_dir: [f32; 4],
    extra: [f32; 4],
    liveries: [crate::livery::LiveryGpu; crate::livery::MAX_LIVERIES],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sky_top: [f32; 4],
    sky_horizon: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    outline: [f32; 4],
    grade: [f32; 4],
    info: [f32; 4],
    palette: [[f32; 4]; MAX_PALETTE],
    /// The film look (see `Film`): last frame's view-projection for motion blur, then x = flare, y = focus m,
    /// z = depth of field, w = motion blur; the lift (w: sun on screen, 0 or 1) and gain (w unused); and the
    /// sun's place on screen in low-res pixels.
    prev_view_proj: [[f32; 4]; 4],
    film: [f32; 4],
    lift: [f32; 4],
    gain: [f32; 4],
    sun_px: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UpUniform {
    info: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    color: [f32; 4],
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    /// A sphere around every vertex (centre, radius), in the mesh's own space: for skipping what is off screen.
    bounds: (Vec3, f32),
}

/// A sphere holding every vertex: the middle of the box around them, out to the farthest one.
fn bounding_sphere(vertices: &[Vertex]) -> (Vec3, f32) {
    if vertices.is_empty() {
        return (Vec3::ZERO, 0.0);
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for v in vertices {
        let p = Vec3::from(v.pos);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let c = (lo + hi) * 0.5;
    let r = vertices
        .iter()
        .map(|v| Vec3::from(v.pos).distance_squared(c))
        .fold(0.0f32, f32::max)
        .sqrt();
    (c, r)
}

/// Whether a sphere (world space) is at least partly inside the view: tested against the four side planes and
/// the far plane of `view_proj` (the near plane is left out: a car right at the lens still has to draw).
pub fn sphere_in_view(view_proj: &Mat4, centre: Vec3, radius: f32) -> bool {
    let r = view_proj.row(3);
    let planes = [
        r + view_proj.row(0),
        r - view_proj.row(0),
        r + view_proj.row(1),
        r - view_proj.row(1),
        // Reversed depth: the far plane is where clip z reaches 0.
        view_proj.row(2),
    ];
    let p = centre.extend(1.0);
    planes.iter().all(|pl| {
        let len = pl.truncate().length();
        len <= 0.0 || pl.dot(p) / len >= -radius
    })
}

struct Targets {
    width: u32,
    height: u32,
    pixel_size: u32,
    low: (u32, u32),
    color: wgpu::TextureView,
    gbuf: wgpu::TextureView,
    depth: wgpu::TextureView,
    finished: wgpu::TextureView,
    post_bind: wgpu::BindGroup,
    up_bind: wgpu::BindGroup,
}

/// Frame statistics, for tests and the debug overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameInfo {
    /// Resolution the 3D world was drawn at.
    pub low_res: (u32, u32),
    pub draw_calls: u32,
    pub instances: u32,
}

pub struct Renderer {
    output_format: wgpu::TextureFormat,
    scene_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    up_pipeline: wgpu::RenderPipeline,
    post_layout: wgpu::BindGroupLayout,
    up_layout: wgpu::BindGroupLayout,
    globals: wgpu::Buffer,
    globals_bind: wgpu::BindGroup,
    post_uniform: wgpu::Buffer,
    up_uniform: wgpu::Buffer,
    meshes: Vec<GpuMesh>,
    instances: wgpu::Buffer,
    instance_capacity: u64,
    targets: Option<Targets>,
    film: crate::film::Film,
    prev_view_proj: Option<Mat4>,
    box_mesh: MeshId,
    wheel_mesh: MeshId,
    cone_mesh: MeshId,
}

fn uniform_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl Renderer {
    /// Create a renderer that draws into textures of `output_format` (the surface format in the browser).
    pub fn new(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/scene.wgsl").into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let up_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("upscale"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/upscale.wgsl").into()),
        });

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1),
                texture_entry(2),
            ],
        });
        let up_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("upscale"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1),
            ],
        });

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let post_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post"),
            size: std::mem::size_of::<PostUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let up_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("upscale"),
            size: std::mem::size_of::<UpUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let instance_attrs = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
            7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4
        ];
        let buffers = [
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertex_attrs,
            },
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instance_attrs,
            },
        ];
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let low_target = Some(wgpu::ColorTargetState {
            format: LOW_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let scene_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &scene_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &buffers.map(Some),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &scene_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[low_target.clone(), low_target.clone()],
            }),
            multiview_mask: None,
            cache: None,
        });
        let fullscreen = |label: &str,
                          shader: &wgpu::ShaderModule,
                          layout: &wgpu::BindGroupLayout,
                          format: wgpu::TextureFormat| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let post_pipeline = fullscreen("post", &post_shader, &post_layout, LOW_FORMAT);
        let up_pipeline = fullscreen("upscale", &up_shader, &up_layout, output_format);

        let instance_capacity = 1024;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: instance_capacity * std::mem::size_of::<Instance>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut r = Self {
            output_format,
            scene_pipeline,
            post_pipeline,
            up_pipeline,
            post_layout,
            up_layout,
            globals,
            globals_bind,
            post_uniform,
            up_uniform,
            meshes: Vec::new(),
            instances,
            instance_capacity,
            targets: None,
            film: crate::film::Film::OFF,
            prev_view_proj: None,
            box_mesh: MeshId(0),
            wheel_mesh: MeshId(0),
            cone_mesh: MeshId(0),
        };
        r.box_mesh = r.add_mesh(device, &MeshData::unit_box());
        r.wheel_mesh = r.add_mesh(device, &MeshData::wheel(12));
        r.cone_mesh = r.add_mesh(device, &MeshData::cone(7));
        r
    }

    /// Upload a mesh. Meshes stay on the GPU for the renderer's lifetime.
    pub fn add_mesh(&mut self, device: &wgpu::Device, data: &MeshData) -> MeshId {
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh vertices"),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh indices"),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.meshes.push(GpuMesh {
            vertices,
            indices,
            count: data.indices.len() as u32,
            bounds: bounding_sphere(&data.vertices),
        });
        MeshId(self.meshes.len() as u32 - 1)
    }

    /// Replace an uploaded mesh's contents (the old buffers are freed).
    pub fn replace_mesh(&mut self, device: &wgpu::Device, id: MeshId, data: &MeshData) {
        let new = self.add_mesh(device, data);
        let gpu = self.meshes.swap_remove(new.0 as usize);
        self.meshes[id.0 as usize] = gpu;
    }

    /// A 1 m cube centred on the origin.
    pub fn box_mesh(&self) -> MeshId {
        self.box_mesh
    }

    /// A wheel 1 m across and 1 m wide, its axle along y.
    pub fn wheel_mesh(&self) -> MeshId {
        self.wheel_mesh
    }

    /// A cone 1 m across and 1 m tall, standing on z = 0.
    pub fn cone_mesh(&self) -> MeshId {
        self.cone_mesh
    }

    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32, pixel_size: u32) {
        if let Some(t) = &self.targets {
            if t.width == width && t.height == height && t.pixel_size == pixel_size {
                return;
            }
        }
        let low = (
            width.div_ceil(pixel_size).max(1),
            height.div_ceil(pixel_size).max(1),
        );
        let make = |label: &str, format: wgpu::TextureFormat| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: low.0,
                        height: low.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let color = make("low colour", LOW_FORMAT);
        let gbuf = make("low gbuffer", LOW_FORMAT);
        let depth = make("low depth", DEPTH_FORMAT);
        let finished = make("low finished", LOW_FORMAT);
        let post_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout: &self.post_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.post_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&color),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&gbuf),
                },
            ],
        });
        let up_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("upscale"),
            layout: &self.up_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.up_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&finished),
                },
            ],
        });
        self.targets = Some(Targets {
            width,
            height,
            pixel_size,
            low,
            color,
            gbuf,
            depth,
            finished,
            post_bind,
            up_bind,
        });
    }

    /// The film look for the next frames (`Film::OFF` for none). `cut`: the camera jumped to a new shot, so
    /// there is no movement since the last frame to blur.
    pub fn set_film(&mut self, film: crate::film::Film, cut: bool) {
        self.film = film;
        if cut {
            self.prev_view_proj = None;
        }
    }

    /// Draw a frame into `target`, a `width` x `height` texture of the renderer's output format.
    #[allow(clippy::too_many_arguments)] // The GPU handles, the target and what to draw: all needed, none related.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
        scene: &Scene,
        style: &StyleDials,
    ) -> FrameInfo {
        let style = style.sanitized();
        let atmo = scene.atmosphere;
        self.ensure_targets(device, width.max(1), height.max(1), style.pixel_size);

        // Uniforms.
        let cam = &scene.camera;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let view_proj = cam.view_proj(aspect, style.fov_deg);
        let sun = style.sun_dir();
        let rgb = |h: &str, fallback: [f32; 3]| parse_hex(h).unwrap_or(fallback);
        let sun_color = rgb(&style.sun_color, [1.0; 3]);
        let horizon = rgb(&style.sky_horizon, [0.8, 0.9, 1.0]);
        let top = rgb(&style.sky_top, [0.3, 0.5, 0.8]);
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, cam.far],
            sun_dir: [sun[0], sun[1], sun[2], style.light_steps as f32],
            sun_color: [sun_color[0], sun_color[1], sun_color[2], style.ambient],
            fog: [horizon[0], horizon[1], horizon[2], style.fog_density],
            lamp_pos: match scene.lamp {
                Some(l) => [
                    l.position.x,
                    l.position.y,
                    l.position.z,
                    LAMP_STRENGTH * l.strength,
                ],
                None => [0.0; 4],
            },
            lamp_dir: match scene.lamp {
                Some(l) => [l.direction.x, l.direction.y, l.direction.z, LAMP_RANGE],
                None => [0.0, 0.0, -1.0, 1.0],
            },
            extra: [atmo.wet, atmo.night, atmo.step_dither, 0.0],
            liveries: {
                let mut l = [[[0.0; 4]; 5]; crate::livery::MAX_LIVERIES];
                for (dst, src) in l.iter_mut().zip(&scene.liveries) {
                    *dst = *src;
                }
                l
            },
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        let palette = style.palette_rgb();
        let mut pal = [[0.0f32; 4]; MAX_PALETTE];
        for (i, c) in palette.iter().enumerate() {
            pal[i] = [c[0], c[1], c[2], 1.0];
        }
        let targets = self.targets.as_ref().expect("targets");
        let low = targets.low;
        let post = PostUniform {
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, 1.0],
            sky_top: [top[0], top[1], top[2], 1.0],
            sky_horizon: [horizon[0], horizon[1], horizon[2], 1.0],
            sun_dir: [sun[0], sun[1], sun[2], atmo.disc],
            sun_color: [
                atmo.disc_color[0],
                atmo.disc_color[1],
                atmo.disc_color[2],
                1.0,
            ],
            outline: [
                style.outline as f32,
                style.outline_strength,
                cam.far,
                style.fog_density,
            ],
            grade: [
                style.saturation,
                style.contrast,
                style.dither,
                style.dither_size as f32,
            ],
            info: [palette.len() as f32, low.0 as f32, low.1 as f32, atmo.stars],
            palette: pal,
            prev_view_proj: self.prev_view_proj.unwrap_or(view_proj).to_cols_array_2d(),
            film: [
                self.film.flare * atmo.disc,
                self.film.focus.max(0.5),
                self.film.dof,
                self.film.blur,
            ],
            lift: [self.film.lift[0], self.film.lift[1], self.film.lift[2], 0.0],
            gain: [self.film.gain[0], self.film.gain[1], self.film.gain[2], 0.0],
            sun_px: {
                // Where the sun's disc lands on the low-res image (w 1 when it is in front of the camera).
                let far = cam.eye + Vec3::from(sun) * cam.far * 0.5;
                let c = view_proj * far.extend(1.0);
                if c.w > 0.0 {
                    let (x, y) = (c.x / c.w, c.y / c.w);
                    [
                        (x * 0.5 + 0.5) * low.0 as f32,
                        (0.5 - y * 0.5) * low.1 as f32,
                        0.0,
                        1.0,
                    ]
                } else {
                    [0.0; 4]
                }
            },
        };
        self.prev_view_proj = Some(view_proj);
        queue.write_buffer(&self.post_uniform, 0, bytemuck::bytes_of(&post));
        let srgb = if self.output_format.is_srgb() {
            1.0
        } else {
            0.0
        };
        queue.write_buffer(
            &self.up_uniform,
            0,
            bytemuck::bytes_of(&UpUniform {
                info: [style.pixel_size as f32, srgb, 0.0, 0.0],
            }),
        );

        // Instances, grouped by mesh so each mesh is one draw call.
        // Off-screen instances are skipped: on a track lined with trees, posts and grandstands most of them are
        // behind or beside the camera, and each one costs a matrix inverse here and its triangles on the GPU.
        let meshes = &self.meshes;
        let mut order: Vec<usize> = (0..scene.items.len())
            .filter(|&i| {
                let it = &scene.items[i];
                let Some(m) = meshes.get(it.mesh.0 as usize) else {
                    return false;
                };
                let (c, r) = m.bounds;
                let scale = it
                    .model
                    .x_axis
                    .truncate()
                    .length()
                    .max(it.model.y_axis.truncate().length())
                    .max(it.model.z_axis.truncate().length());
                sphere_in_view(&view_proj, it.model.transform_point3(c), r * scale + 0.5)
            })
            .collect();
        order.sort_by_key(|&i| scene.items[i].mesh);
        let data: Vec<Instance> = order
            .iter()
            .map(|&i| {
                let it = &scene.items[i];
                let n = Mat4::from_mat3(glam::Mat3::from_mat4(it.model).inverse().transpose());
                let nc = n.to_cols_array_2d();
                Instance {
                    model: it.model.to_cols_array_2d(),
                    normal: [nc[0], nc[1], nc[2]],
                    color: it.color,
                }
            })
            .collect();
        if data.len() as u64 > self.instance_capacity {
            self.instance_capacity = (data.len() as u64).next_power_of_two();
            self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("instances"),
                size: self.instance_capacity * std::mem::size_of::<Instance>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !data.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&data));
        }
        let mut ranges: Vec<(MeshId, u32, u32)> = Vec::new();
        for (k, &i) in order.iter().enumerate() {
            let mesh = scene.items[i].mesh;
            match ranges.last_mut() {
                Some((m, _, end)) if *m == mesh => *end = k as u32 + 1,
                _ => ranges.push((mesh, k as u32, k as u32 + 1)),
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        let targets = self.targets.as_ref().expect("targets");
        {
            // Alpha 1 in both targets decodes to the far depth, which the pixel pass reads as sky.
            let clear = wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &targets.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &targets.gbuf,
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear,
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        // Reversed depth (near = 1, far = 0): float depth keeps its precision far away, so
                        // kerbs, lines and the road edge don't flicker against the ground in the distance.
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.scene_pipeline);
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (mesh, start, end) in &ranges {
                let m = &self.meshes[mesh.0 as usize];
                pass.set_vertex_buffer(0, m.vertices.slice(..));
                pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..m.count, 0, *start..*end);
            }
        }
        let fullscreen_pass = |encoder: &mut wgpu::CommandEncoder,
                               label: &str,
                               view: &wgpu::TextureView,
                               pipeline: &wgpu::RenderPipeline,
                               bind: &wgpu::BindGroup| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        };
        fullscreen_pass(
            &mut encoder,
            "pixel pass",
            &targets.finished,
            &self.post_pipeline,
            &targets.post_bind,
        );
        fullscreen_pass(
            &mut encoder,
            "upscale",
            target,
            &self.up_pipeline,
            &targets.up_bind,
        );
        queue.submit([encoder.finish()]);
        FrameInfo {
            low_res: low,
            draw_calls: ranges.len() as u32 + 2,
            instances: data.len() as u32,
        }
    }
}

#[cfg(test)]
mod cull_tests {
    use super::*;
    use crate::scene::Camera;

    #[test]
    fn only_what_the_camera_can_see_is_drawn() {
        let cam = Camera {
            eye: Vec3::new(0.0, 0.0, 1.5),
            target: Vec3::new(10.0, 0.0, 1.5),
            ..Camera::default()
        };
        let vp = cam.view_proj(16.0 / 9.0, 60.0);
        // Ahead: drawn. Behind, far off to the side or past the far plane: skipped.
        assert!(sphere_in_view(&vp, Vec3::new(30.0, 0.0, 0.0), 1.0));
        assert!(!sphere_in_view(&vp, Vec3::new(-30.0, 0.0, 0.0), 1.0));
        assert!(!sphere_in_view(&vp, Vec3::new(5.0, 60.0, 0.0), 1.0));
        assert!(!sphere_in_view(
            &vp,
            Vec3::new(cam.far + 50.0, 0.0, 0.0),
            1.0
        ));
        // A big object whose middle is behind the camera but which reaches into view still draws.
        assert!(sphere_in_view(&vp, Vec3::new(-5.0, 0.0, 0.0), 20.0));
        // Right at the lens (the near plane is not tested).
        assert!(sphere_in_view(&vp, Vec3::new(0.05, 0.0, 1.5), 0.01));
    }

    #[test]
    fn depth_is_reversed() {
        let cam = Camera {
            eye: Vec3::ZERO,
            target: Vec3::X,
            ..Camera::default()
        };
        let vp = cam.view_proj(1.0, 60.0);
        let depth = |x: f32| {
            let c = vp * Vec3::new(x, 0.0, 0.0).extend(1.0);
            c.z / c.w
        };
        assert!((depth(cam.near) - 1.0).abs() < 1e-4);
        assert!(depth(cam.far).abs() < 1e-4);
        assert!(depth(10.0) > depth(100.0));
    }
}
