//! Waves on open water round the car (see `shaders/waves.wgsl`): a 64 m square heightfield that follows the car,
//! stepped on the GPU with the wave equation in two passes a frame (into the second texture and back), so the
//! scene always reads the first. The wheels and body stir it where they plough through water.

use bytemuck::{Pod, Zeroable};

/// Cells across the square.
pub const CELLS: u32 = 128;
/// Size of a cell, m.
pub const CELL_M: f32 = 0.5;
/// Most sources stirring the water at once.
pub const MAX_SOURCES: usize = 8;
/// Speed ripples run at, m/s (estimated: shallow-water waves go at the square root of g times the depth, about
/// 3 m/s in a metre of water; a little faster reads better over a 64 m square).
const WAVE_SPEED: f32 = 4.0;
/// Share of a wave kept each step (estimated: ripples die out over a few seconds).
const DAMPING: f32 = 0.994;
/// Cells of soft edge round the square that soak waves up.
const EDGE: f32 = 10.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WaveUniform {
    step: [f32; 4],
    info: [f32; 4],
    src: [[f32; 4]; MAX_SOURCES],
}

/// Something stirring the water: where (world x, y), how wide (m) and how hard (how fast it pushes the surface
/// down, m/s).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wake {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub push: f32,
}

pub struct Waves {
    /// Whether the GPU can draw into float textures (WebGL2 without them, or an 8-bit scene, goes without).
    on: bool,
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
    uniforms: [wgpu::Buffer; 2],
    binds: [wgpu::BindGroup; 2],
    pipeline: Option<wgpu::RenderPipeline>,
    /// The cell at the square's corner, in whole cells of the world; None until the first frame over water.
    origin: Option<[i32; 2]>,
    /// The square's corner the scene reads from (the origin the textures were last stepped to), world m.
    shown: Option<[f32; 2]>,
}

impl Waves {
    pub fn new(device: &wgpu::Device, on: bool) -> Self {
        let format = crate::renderer::HDR_FORMAT;
        let size = if on { CELLS } else { 1 };
        let usage = if on {
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT
        } else {
            wgpu::TextureUsages::TEXTURE_BINDING
        };
        let make = |label: &str| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let textures = [make("waves a"), make("waves b")];
        let views = [0, 1].map(|i| textures[i].create_view(&Default::default()));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("waves"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let uniforms = [0, 1].map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("waves"),
                size: std::mem::size_of::<WaveUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        // Step 0 reads a and draws into b; step 1 reads b and draws back into a.
        let binds = [0, 1].map(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("waves"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniforms[i].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&views[i]),
                    },
                ],
            })
        });
        let pipeline = on.then(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("waves"),
                source: wgpu::ShaderSource::Wgsl(include_str!("shaders/waves.wgsl").into()),
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("waves"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("waves"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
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
        });
        Self {
            on,
            textures,
            views,
            uniforms,
            binds,
            pipeline,
            origin: None,
            shown: None,
        }
    }

    /// The texture the scene reads (heights in r).
    pub fn view(&self) -> &wgpu::TextureView {
        &self.views[0]
    }

    /// For the scene's uniforms: the square's corner (world x, y), its size (m) and 1 when there are waves to
    /// read (all 0 otherwise).
    pub fn window(&self) -> [f32; 4] {
        match self.shown {
            Some([x, y]) if self.on => [x, y, CELLS as f32 * CELL_M, 1.0],
            _ => [0.0; 4],
        }
    }

    /// Move the square to `centre` (world x, y; None leaves the water alone, as on dry land) and step the waves
    /// `dt` seconds on, stirred by `wakes`.
    pub fn step(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        centre: Option<[f32; 2]>,
        wakes: &[Wake],
        dt: f32,
    ) {
        let (Some(pipeline), Some(c)) = (self.pipeline.as_ref(), centre) else {
            self.shown = None;
            return;
        };
        let half = CELLS as i32 / 2;
        let origin = [
            (c[0] / CELL_M).floor() as i32 - half,
            (c[1] / CELL_M).floor() as i32 - half,
        ];
        // How far the square moved, in cells; a jump right off it (a reset, a new run) starts on calm water.
        let moved = self
            .origin
            .map_or([i32::MAX; 2], |o| [origin[0] - o[0], origin[1] - o[1]]);
        let calm = moved[0].unsigned_abs() >= CELLS || moved[1].unsigned_abs() >= CELLS;
        self.origin = Some(origin);
        self.shown = Some([origin[0] as f32 * CELL_M, origin[1] as f32 * CELL_M]);
        // Two steps of half the frame each (kept stable: c dt / dx stays well under 0.7).
        let h = (dt * 0.5).clamp(0.0, 1.0 / 60.0);
        let courant = (WAVE_SPEED * h / CELL_M).powi(2);
        let mut src = [[0.0f32; 4]; MAX_SOURCES];
        let n = wakes.len().min(MAX_SOURCES);
        for (s, w) in src.iter_mut().zip(wakes) {
            *s = [
                w.x / CELL_M - origin[0] as f32,
                w.y / CELL_M - origin[1] as f32,
                w.radius / CELL_M,
                w.push * h,
            ];
        }
        for k in 0..2 {
            let step = if k == 0 && !calm {
                [moved[0] as f32, moved[1] as f32]
            } else {
                [0.0, 0.0]
            };
            // Starting over: read from far off the square, which reads as flat water.
            let step = if k == 0 && calm {
                [CELLS as f32 * 2.0, 0.0]
            } else {
                step
            };
            let u = WaveUniform {
                step: [step[0], step[1], courant, DAMPING],
                info: [n as f32, CELLS as f32, EDGE, 0.0],
                src,
            };
            queue.write_buffer(&self.uniforms[k], 0, bytemuck::bytes_of(&u));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("waves"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.views[1 - k],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.binds[k], &[]);
            pass.draw(0..3, 0..1);
        }
        let _ = &self.textures;
    }
}
