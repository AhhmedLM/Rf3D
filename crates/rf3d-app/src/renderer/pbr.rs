use std::collections::{HashMap, HashSet};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec4};
use rf3d_core::{PaintChannel, PbrMaterial, Scene, TextureData, TextureId, Vertex};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub eye_pos: [f32; 4],
    pub mode_params: [f32; 4],
    pub light_dir: [f32; 4],
    pub light_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ObjectUniform {
    pub model: [[f32; 4]; 4],
    pub normal_mat: [[f32; 4]; 4],
    pub albedo_factor: [f32; 4],
    pub pbr_params: [f32; 4],
    pub uv_xform: [f32; 4],
    pub tex_flags: [f32; 4],
}

struct GpuMesh {
    revision: u64,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    index_count: u32,
}

struct GpuTexture {
    revision: u64,
    width: u32,
    height: u32,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

pub struct PbrRenderer {
    pipeline: wgpu::RenderPipeline,
    pub camera_bgl: wgpu::BindGroupLayout,
    pub camera_buf: wgpu::Buffer,
    pub camera_bg: wgpu::BindGroup,
    object_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    fallback_white: GpuTexture,
    fallback_normal: GpuTexture,
    meshes: HashMap<u32, GpuMesh>,
    textures: HashMap<u32, GpuTexture>,
    object_uniforms: HashMap<u32, (wgpu::Buffer, wgpu::BindGroup, u64, [Option<u32>; 4])>,
}

impl PbrRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rf3d_pbr_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/pbr.wgsl").into()),
        });

        let camera_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rf3d_camera_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let object_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rf3d_object_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_entry(2),
                tex_entry(3),
                tex_entry(4),
                tex_entry(5),
            ],
        });

        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rf3d_pbr_pl"),
            bind_group_layouts: &[&camera_bgl, &object_bgl],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rf3d_pbr_pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 24, shader_location: 2 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 40, shader_location: 3 },
                    ],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None, // Double-sided rendering for messy AI meshes
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        let camera_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rf3d_camera_buf"),
            contents: bytemuck::bytes_of(&CameraUniform {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                eye_pos: [0.0, 2.0, 4.0, 1.0],
                mode_params: [0.0, 3.0, 0.2, 0.0],
                light_dir: [0.5, 0.7, 0.5, 0.0],
                light_color: [1.0, 0.96, 0.9, 1.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rf3d_camera_bg"),
            layout: &camera_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buf.as_entire_binding(),
            }],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rf3d_pbr_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let fallback_white = upload_full_texture(device, queue, &TextureData::solid(1, 1, [255, 255, 255, 255], true));
        let fallback_normal = upload_full_texture(device, queue, &TextureData::solid(1, 1, [128, 128, 255, 255], false));

        Self {
            pipeline,
            camera_bgl,
            camera_buf,
            camera_bg,
            object_bgl,
            sampler,
            fallback_white,
            fallback_normal,
            meshes: HashMap::new(),
            textures: HashMap::new(),
            object_uniforms: HashMap::new(),
        }
    }

    pub fn update_camera(&self, queue: &wgpu::Queue, uniform: &CameraUniform) {
        queue.write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(uniform));
    }

    /// Uploads only dirty meshes/textures (using sub-rectangle `write_texture` during S Pen painting)
    /// and evicts deleted GPU resources to protect 6GB tablet RAM.
    pub fn sync_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &mut Scene) {
        let mut live_meshes = HashSet::new();
        let mut live_nodes = HashSet::new();

        for (&nid, node) in &scene.nodes {
            live_nodes.insert(nid);
            if let Some(ref mesh) = node.mesh {
                live_meshes.insert(mesh.id);
                let needs_upload = self
                    .meshes
                    .get(&mesh.id)
                    .map(|g| g.revision != mesh.revision)
                    .unwrap_or(true);
                if needs_upload && !mesh.vertices.is_empty() && !mesh.indices.is_empty() {
                    let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("rf3d_mesh_vb"),
                        contents: bytemuck::cast_slice(&mesh.vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("rf3d_mesh_ib"),
                        contents: bytemuck::cast_slice(&mesh.indices),
                        usage: wgpu::BufferUsages::INDEX,
                    });
                    self.meshes.insert(
                        mesh.id,
                        GpuMesh {
                            revision: mesh.revision,
                            vbuf,
                            ibuf,
                            index_count: mesh.indices.len() as u32,
                        },
                    );
                }
            }
        }

        // Sync textures (with partial dirty_rect uploads!).
        let live_tex_ids: HashSet<u32> = scene.textures.textures.keys().copied().collect();
        self.textures.retain(|id, _| live_tex_ids.contains(id));

        for (&tid, tex_arc) in scene.textures.textures.iter() {
            let needs_create_or_update = match self.textures.get(&tid) {
                None => true,
                Some(g) => g.revision != tex_arc.revision || g.width != tex_arc.width || g.height != tex_arc.height,
            };
            if needs_create_or_update {
                if let Some(g) = self.textures.get_mut(&tid) {
                    if g.width == tex_arc.width && g.height == tex_arc.height {
                        if let Some([rx, ry, rw, rh]) = tex_arc.dirty_rect {
                            upload_sub_rect(queue, &g._texture, tex_arc, [rx, ry, rw, rh]);
                            g.revision = tex_arc.revision;
                            continue;
                        }
                    }
                }
                let g = upload_full_texture(device, queue, tex_arc);
                self.textures.insert(tid, g);
            }
        }

        // Clear dirty rects after upload so subsequent frames skip re-upload.
        let dirty_keys: Vec<u32> = scene
            .textures
            .textures
            .iter()
            .filter_map(|(&k, v)| if v.dirty_rect.is_some() { Some(k) } else { None })
            .collect();
        for k in dirty_keys {
            if let Some(t) = scene.textures.get_mut(TextureId(k)) {
                t.clear_dirty();
            }
        }

        self.meshes.retain(|id, _| live_meshes.contains(id));
        self.object_uniforms.retain(|id, _| live_nodes.contains(id));
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
    ) -> Vec<(u32, u32)> {
        let mut draw_list = Vec::new();
        for (nid, _) in scene.ordered_node_ids() {
            if !scene.is_effectively_visible(nid) {
                continue;
            }
            let Some(node) = scene.nodes.get(&nid.0) else { continue };
            let Some(ref mesh) = node.mesh else { continue };
            if !self.meshes.contains_key(&mesh.id) {
                continue;
            }
            let mat = scene
                .materials
                .get(&node.material_id)
                .or_else(|| scene.materials.get(&0));
            let Some(mat) = mat else { continue };

            let wm = scene.world_matrix(nid);
            let nm = if wm.determinant().abs() > 1e-8 {
                wm.inverse().transpose()
            } else {
                Mat4::IDENTITY
            };
            let alb_id = mat.active_texture_id(PaintChannel::Albedo).map(|t| t.0);
            let rgh_id = mat.active_texture_id(PaintChannel::Roughness).map(|t| t.0);
            let met_id = mat.active_texture_id(PaintChannel::Metallic).map(|t| t.0);
            let nrm_id = mat.normal_map.map(|t| t.0);

            let has_alb_layers = mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Albedo);
            let has_rgh_layers = mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Roughness);
            let has_met_layers = mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Metallic);

            let u = ObjectUniform {
                model: wm.to_cols_array_2d(),
                normal_mat: nm.to_cols_array_2d(),
                albedo_factor: if has_alb_layers {
                    [1.0, 1.0, 1.0, mat.albedo_factor[3]]
                } else {
                    mat.albedo_factor
                },
                pbr_params: [
                    if has_rgh_layers { 1.0 } else { mat.roughness_factor },
                    if has_met_layers { 1.0 } else { mat.metallic_factor },
                    mat.normal_strength,
                    if scene.selected_node == Some(nid) { 1.0 } else { 0.0 },
                ],
                uv_xform: Vec4::new(
                    mat.uv_scale[0],
                    mat.uv_scale[1],
                    mat.uv_offset[0],
                    mat.uv_offset[1],
                )
                .to_array(),
                tex_flags: [
                    if alb_id.is_some() { 1.0 } else { 0.0 },
                    if rgh_id.is_some() { 1.0 } else { 0.0 },
                    if met_id.is_some() { 1.0 } else { 0.0 },
                    if nrm_id.is_some() { 1.0 } else { 0.0 },
                ],
            };

            let tex_key = [alb_id, rgh_id, met_id, nrm_id];
            let tex_rev_sum = [alb_id, rgh_id, met_id, nrm_id]
                .into_iter()
                .flatten()
                .map(|id| self.textures.get(&id).map(|t| t.revision).unwrap_or(0))
                .sum::<u64>();

            let need_rebind = self
                .object_uniforms
                .get(&nid.0)
                .map(|(_, _, r, k)| *k != tex_key || *r != tex_rev_sum)
                .unwrap_or(true);

            if need_rebind {
                let buf = self
                    .object_uniforms
                    .get(&nid.0)
                    .map(|(b, _, _, _)| b.clone())
                    .unwrap_or_else(|| {
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("rf3d_obj_buf"),
                            contents: bytemuck::bytes_of(&u),
                            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        })
                    });
                let alb_v = alb_id.and_then(|id| self.textures.get(&id)).unwrap_or(&self.fallback_white);
                let rgh_v = rgh_id.and_then(|id| self.textures.get(&id)).unwrap_or(&self.fallback_white);
                let met_v = met_id.and_then(|id| self.textures.get(&id)).unwrap_or(&self.fallback_white);
                let nrm_v = nrm_id.and_then(|id| self.textures.get(&id)).unwrap_or(&self.fallback_normal);
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("rf3d_obj_bg"),
                    layout: &self.object_bgl,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&alb_v.view) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&rgh_v.view) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&met_v.view) },
                        wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&nrm_v.view) },
                    ],
                });
                self.object_uniforms.insert(nid.0, (buf, bg, tex_rev_sum, tex_key));
            }
            if let Some((buf, _, _, _)) = self.object_uniforms.get(&nid.0) {
                queue.write_buffer(buf, 0, bytemuck::bytes_of(&u));
            }
            draw_list.push((nid.0, mesh.id));
        }

        let _ = PbrMaterial::default;
        draw_list
    }

    pub fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, draw_list: &[(u32, u32)]) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.camera_bg, &[]);
        for &(nid, mesh_id) in draw_list {
            if let (Some((_, bg, _, _)), Some(gm)) = (self.object_uniforms.get(&nid), self.meshes.get(&mesh_id)) {
                pass.set_bind_group(1, bg, &[]);
                pass.set_vertex_buffer(0, gm.vbuf.slice(..));
                pass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..gm.index_count, 0, 0..1);
            }
        }
    }
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn upload_full_texture(device: &wgpu::Device, queue: &wgpu::Queue, data: &TextureData) -> GpuTexture {
    let max_dim = device.limits().max_texture_dimension_2d.max(256);
    let expected = (data.width as usize)
        .saturating_mul(data.height as usize)
        .saturating_mul(4);

    let (w, h, owned_pixels): (u32, u32, Option<Vec<u8>>) =
        if data.width == 0 || data.height == 0 || data.pixels.len() != expected {
            (1, 1, Some(vec![220, 220, 225, 255]))
        } else if data.width > max_dim || data.height > max_dim {
            let scale = (data.width.max(data.height) as f32 / max_dim as f32).max(1.0);
            let nw = ((data.width as f32 / scale).floor() as u32).clamp(1, max_dim);
            let nh = ((data.height as f32 / scale).floor() as u32).clamp(1, max_dim);
            let mut down = vec![0u8; (nw as usize) * (nh as usize) * 4];
            for y in 0..nh {
                let sy = ((y as u64 * data.height as u64) / nh as u64).min((data.height - 1) as u64) as u32;
                for x in 0..nw {
                    let sx = ((x as u64 * data.width as u64) / nw as u64).min((data.width - 1) as u64) as u32;
                    let src = (sy as usize * data.width as usize + sx as usize) * 4;
                    let dst = (y as usize * nw as usize + x as usize) * 4;
                    down[dst..dst + 4].copy_from_slice(&data.pixels[src..src + 4]);
                }
            }
            (nw, nh, Some(down))
        } else {
            (data.width, data.height, None)
        };

    let pixels: &[u8] = owned_pixels.as_deref().unwrap_or(&data.pixels);
    let format = if data.srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rf3d_tex"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        size,
    );
    let view = texture.create_view(&Default::default());
    GpuTexture {
        revision: data.revision,
        width: w,
        height: h,
        _texture: texture,
        view,
    }
}

fn upload_sub_rect(queue: &wgpu::Queue, texture: &wgpu::Texture, data: &TextureData, rect: [u32; 4]) {
    let [rx, ry, rw, rh] = rect;
    let x1 = (rx + rw).min(data.width);
    let y1 = (ry + rh).min(data.height);
    let aw = x1.saturating_sub(rx);
    let ah = y1.saturating_sub(ry);
    if aw == 0 || ah == 0 {
        return;
    }
    let slice = data.extract_rect([rx, ry, aw, ah]);
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x: rx, y: ry, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        &slice,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(aw * 4),
            rows_per_image: Some(ah),
        },
        wgpu::Extent3d {
            width: aw,
            height: ah,
            depth_or_array_layers: 1,
        },
    );
}
