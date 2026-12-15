//! Rendering without a window, for tests, the sample-frame tool and future thumbnail generation.

use crate::{FrameInfo, Renderer, Scene, StyleDials};

/// A GPU device with an offscreen target that renders frames to RGBA bytes.
pub struct Headless {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: Renderer,
    pub adapter_info: wgpu::AdapterInfo,
}

impl Headless {
    /// Open any available GPU (a software one such as lavapipe works). Returns `None` when there is none.
    pub fn new() -> Option<Self> {
        pollster::block_on(async {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    force_fallback_adapter: false,
                    ..Default::default()
                })
                .await
                .ok()?;
            let adapter_info = adapter.get_info();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("apex-render headless"),
                    required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .ok()?;
            // APEX_HDR=0 draws the scene 8-bit (as on a device without float targets); APEX_TRACE=0/1/2 sets the
            // screen-space tracing quality (default full): for before/after stills.
            let scene_format = if std::env::var("APEX_HDR").is_ok_and(|v| v == "0") {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                crate::renderer::HDR_FORMAT
            };
            let mut renderer = Renderer::with_scene_format(
                &device,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                scene_format,
            );
            if let Some(level) = std::env::var("APEX_TRACE")
                .ok()
                .and_then(|v| v.parse().ok())
            {
                renderer.set_trace_level(level);
            }
            Some(Self {
                device,
                queue,
                renderer,
                adapter_info,
            })
        })
    }

    /// Render one frame and read it back as tightly packed sRGB RGBA bytes, `width * height * 4` long.
    pub fn render(
        &mut self,
        width: u32,
        height: u32,
        scene: &Scene,
        style: &StyleDials,
    ) -> (Vec<u8>, FrameInfo) {
        let format = self.renderer.output_format();
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let info = self.renderer.render(
            &self.device,
            &self.queue,
            &view,
            width,
            height,
            scene,
            style,
        );

        let row = width * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let index = self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback buffer"));
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
            .expect("wait for GPU");
        let data = slice.get_mapped_range().expect("read mapped buffer");
        let mut out = Vec::with_capacity((row * height) as usize);
        for y in 0..height {
            let start = (y * padded) as usize;
            out.extend_from_slice(&data[start..start + row as usize]);
        }
        drop(data);
        buffer.unmap();
        (out, info)
    }
}
