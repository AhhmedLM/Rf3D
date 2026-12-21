pub mod overlay;
pub mod pbr;

use std::sync::Arc;

use egui_wgpu::ScreenDescriptor;
use rf3d_core::{Scene, ViewportMode};
use winit::window::Window;

use self::overlay::{GizmoAxis, GizmoMode, OverlayRenderer};
use self::pbr::{CameraUniform, PbrRenderer};

pub struct RenderState {
    pub instance: wgpu::Instance,
    pub adapter_name: String,
    pub backend_label: &'static str,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
    depth_format: wgpu::TextureFormat,
    depth_view: wgpu::TextureView,
    pbr: PbrRenderer,
    overlay: OverlayRenderer,
    pub egui_renderer: egui_wgpu::Renderer,
}

impl RenderState {
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        // Prefer Vulkan on Android / Mali-G68 with automatic GLES fallback.
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            ..Default::default()
        });

        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(|e| format!("create_surface failed: {e}"))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            // Explicit GLES fallback if Vulkan surface adapter wasn't returned.
            let gl_inst = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                backends: wgpu::Backends::GL,
                ..Default::default()
            });
            let _ = gl_inst;
            None
        })
        .ok_or_else(|| "No compatible Vulkan or GLES GPU adapter found".to_string())?;

        let info = adapter.get_info();
        let backend_label = match info.backend {
            wgpu::Backend::Vulkan => "VK",
            wgpu::Backend::Gl => "GL",
            wgpu::Backend::Metal => "MTL",
            wgpu::Backend::Dx12 => "DX12",
            _ => "GPU",
        };
        log::info!("Rf3D adapter: {} ({:?})", info.name, info.backend);

        let limits = if info.backend == wgpu::Backend::Gl {
            wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits())
        } else {
            wgpu::Limits::default().using_resolution(adapter.limits())
        };

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("rf3d_device"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::MemoryUsage,
            },
            None,
        ))
        .map_err(|e| format!("request_device failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let color_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: color_format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let depth_format = wgpu::TextureFormat::Depth32Float;
        let depth_view = create_depth_view(&device, width, height, depth_format);

        let pbr = PbrRenderer::new(&device, &queue, color_format, depth_format);
        let overlay = OverlayRenderer::new(&device, &pbr.camera_bgl, color_format, depth_format);
        let egui_renderer = egui_wgpu::Renderer::new(&device, color_format, None, 1, false);

        Ok(Self {
            instance,
            adapter_name: info.name,
            backend_label,
            device,
            queue,
            surface,
            config,
            depth_format,
            depth_view,
            pbr,
            overlay,
            egui_renderer,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth_view = create_depth_view(&self.device, width, height, self.depth_format);
    }

    pub fn recreate_surface(&mut self, window: Arc<Window>) {
        if let Ok(surf) = self.instance.create_surface(Arc::clone(&window)) {
            self.surface = surf;
            let size = window.inner_size();
            self.resize(size.width.max(1), size.height.max(1));
        }
    }

    pub fn render_frame(
        &mut self,
        scene: &mut Scene,
        viewport_rect_px: [u32; 4],
        gizmo_mode: GizmoMode,
        active_axis: Option<GizmoAxis>,
        egui_ctx: &egui::Context,
        full_output: egui::FullOutput,
        pixels_per_point: f32,
    ) {
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            Err(_) => return,
        };
        let view = frame.texture.create_view(&Default::default());

        self.pbr.sync_scene(&self.device, &self.queue, scene);

        let [vx, vy, vw, vh] = viewport_rect_px;
        let vw = vw.max(1).min(self.config.width);
        let vh = vh.max(1).min(self.config.height);
        let aspect = vw as f32 / vh as f32;
        let mode_f = match scene.viewport_mode {
            ViewportMode::MaterialPreview => 0.0,
            ViewportMode::FullPreview => 1.0,
        };
        let cam_u = CameraUniform {
            view_proj: scene.camera.view_proj(aspect).to_cols_array_2d(),
            eye_pos: scene.camera.eye().extend(1.0).to_array(),
            mode_params: [mode_f, scene.light.intensity, scene.light.ambient_fill, 0.0],
            light_dir: scene.light.direction_to_light().extend(0.0).to_array(),
            light_color: [scene.light.color[0], scene.light.color[1], scene.light.color[2], 1.0],
        };
        self.pbr.update_camera(&self.queue, &cam_u);

        let paint_jobs = egui_ctx.tessellate(full_output.shapes, pixels_per_point);
        let screen_desc = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };

        for (id, delta) in &full_output.textures_delta.set {
            self.egui_renderer.update_texture(&self.device, &self.queue, *id, delta);
        }

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rf3d_frame_encoder"),
        });

        let draw_list = self.pbr.prepare(&self.device, &self.queue, scene);

        // 1. 3D scene pass scoped strictly to the viewport rect so panels don't cover the center.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rf3d_3d_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.086,
                            g: 0.094,
                            b: 0.114,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_viewport(vx as f32, vy as f32, vw as f32, vh as f32, 0.0, 1.0);
            pass.set_scissor_rect(vx, vy, vw, vh);
            self.pbr.render(&mut pass, &draw_list);
            self.overlay.render(&self.device, &mut pass, &self.pbr.camera_bg, scene, gizmo_mode, active_axis);
        }

        // 2. egui dark tablet UI pass
        let cmd_bufs = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &paint_jobs,
            &screen_desc,
        );
        {
            let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rf3d_egui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let mut rpass = rpass.forget_lifetime();
            self.egui_renderer.render(&mut rpass, &paint_jobs, &screen_desc);
        }

        self.queue.submit(cmd_bufs.into_iter().chain(std::iter::once(encoder.finish())));
        frame.present();

        for id in &full_output.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
    }
}

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32, format: wgpu::TextureFormat) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rf3d_depth"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    tex.create_view(&Default::default())
}
