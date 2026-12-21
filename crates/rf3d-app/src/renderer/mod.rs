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
    pub surface: Option<wgpu::Surface<'static>>,
    pub config: wgpu::SurfaceConfiguration,
    depth_format: wgpu::TextureFormat,
    depth_view: wgpu::TextureView,
    sky_pipeline: wgpu::RenderPipeline,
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

        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rf3d_sky_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sky.wgsl").into()),
        });
        let sky_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rf3d_sky_pl"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });
        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rf3d_sky_pipeline"),
            layout: Some(&sky_pl),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        let pbr = PbrRenderer::new(&device, &queue, color_format, depth_format);
        let overlay = OverlayRenderer::new(&device, &pbr.camera_bgl, color_format, depth_format);
        let egui_renderer = egui_wgpu::Renderer::new(&device, color_format, None, 1, false);

        Ok(Self {
            instance,
            adapter_name: info.name,
            backend_label,
            device,
            queue,
            surface: Some(surface),
            config,
            depth_format,
            depth_view,
            sky_pipeline,
            pbr,
            overlay,
            egui_renderer,
        })
    }

    /// Drops the active swapchain surface before Android destroys `ANativeWindow`
    /// (prevents `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR` and segfaults during SAF picker/settings).
    pub fn suspend(&mut self) {
        self.surface = None;
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        if let Some(ref surface) = self.surface {
            surface.configure(&self.device, &self.config);
        }
        self.depth_view = create_depth_view(&self.device, width, height, self.depth_format);
    }

    pub fn recreate_surface(&mut self, window: Arc<Window>) {
        // Guarantee old VkSurfaceKHR is completely destroyed BEFORE creating the replacement.
        self.surface = None;
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        match self.instance.create_surface(Arc::clone(&window)) {
            Ok(surf) => {
                self.config.width = size.width.max(1);
                self.config.height = size.height.max(1);
                surf.configure(&self.device, &self.config);
                self.depth_view = create_depth_view(&self.device, self.config.width, self.config.height, self.depth_format);
                self.surface = Some(surf);
                log::info!("Rf3D surface recreated ({}x{})", self.config.width, self.config.height);
            }
            Err(e) => {
                log::error!("recreate_surface failed: {e}");
            }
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
        let Some(ref surface) = self.surface else {
            return;
        };
        if self.config.width == 0 || self.config.height == 0 {
            return;
        }
        let frame = match surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                surface.configure(&self.device, &self.config);
                return;
            }
            Err(_) => return,
        };
        let view = frame.texture.create_view(&Default::default());

        self.pbr.sync_scene(&self.device, &self.queue, scene);

        // Strictly clamp viewport & scissor so vx + vw <= config.width and vy + vh <= config.height.
        let [raw_vx, raw_vy, raw_vw, raw_vh] = viewport_rect_px;
        let vx = raw_vx.min(self.config.width.saturating_sub(1));
        let vy = raw_vy.min(self.config.height.saturating_sub(1));
        let vw = raw_vw.clamp(1, self.config.width.saturating_sub(vx).max(1));
        let vh = raw_vh.clamp(1, self.config.height.saturating_sub(vy).max(1));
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

        // 1. 3D scene pass with studio gradient backdrop + PBR + overlay
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rf3d_3d_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.075,
                            g: 0.088,
                            b: 0.118,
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
            pass.set_pipeline(&self.sky_pipeline);
            pass.draw(0..3, 0..1);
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
