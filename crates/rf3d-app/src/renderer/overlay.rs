use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use rf3d_core::Scene;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct OverlayVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoMode {
    None,
    Move,
    Rotate,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoAxis {
    X,
    Y,
    Z,
}

pub struct OverlayRenderer {
    line_pipeline: wgpu::RenderPipeline,
    line_ontop_pipeline: wgpu::RenderPipeline,
    tri_pipeline: wgpu::RenderPipeline,
    grid_vbuf: wgpu::Buffer,
    grid_vcount: u32,
}

impl OverlayRenderer {
    pub fn new(
        device: &wgpu::Device,
        camera_bgl: &wgpu::BindGroupLayout,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rf3d_overlay_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/overlay.wgsl").into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rf3d_overlay_pl"),
            bind_group_layouts: &[camera_bgl],
            push_constant_ranges: &[],
        });

        let make_pipe = |label: &str, topology: wgpu::PrimitiveTopology, depth_compare: wgpu::CompareFunction, depth_write: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<OverlayVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 12, shader_location: 1 },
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
                    topology,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: depth_write,
                    depth_compare,
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: -2,
                        slope_scale: -1.0,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };

        let line_pipeline = make_pipe("rf3d_grid_lines", wgpu::PrimitiveTopology::LineList, wgpu::CompareFunction::LessEqual, false);
        let line_ontop_pipeline = make_pipe("rf3d_gizmo_lines", wgpu::PrimitiveTopology::LineList, wgpu::CompareFunction::Always, false);
        let tri_pipeline = make_pipe("rf3d_face_hl", wgpu::PrimitiveTopology::TriangleList, wgpu::CompareFunction::LessEqual, false);

        let mut grid_verts = Vec::new();
        let half = 10i32;
        for i in -half..=half {
            let f = i as f32;
            let is_axis = i == 0;
            let c = if is_axis { [0.35, 0.38, 0.44, 0.85] } else { [0.22, 0.24, 0.28, 0.55] };
            let cx = if is_axis { [0.85, 0.25, 0.25, 0.95] } else { c };
            let cz = if is_axis { [0.25, 0.50, 0.95, 0.95] } else { c };
            grid_verts.push(OverlayVertex { pos: [-half as f32, 0.0, f], color: cx });
            grid_verts.push(OverlayVertex { pos: [half as f32, 0.0, f], color: cx });
            grid_verts.push(OverlayVertex { pos: [f, 0.0, -half as f32], color: cz });
            grid_verts.push(OverlayVertex { pos: [f, 0.0, half as f32], color: cz });
        }
        let grid_vcount = grid_verts.len() as u32;
        let grid_vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rf3d_grid_vb"),
            contents: bytemuck::cast_slice(&grid_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });

        Self {
            line_pipeline,
            line_ontop_pipeline,
            tri_pipeline,
            grid_vbuf,
            grid_vcount,
        }
    }

    pub fn render<'a>(
        &'a self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bg: &'a wgpu::BindGroup,
        scene: &Scene,
        gizmo_mode: GizmoMode,
        active_axis: Option<GizmoAxis>,
    ) {
        // 1. Ground grid at Y = 0
        pass.set_pipeline(&self.line_pipeline);
        pass.set_bind_group(0, camera_bg, &[]);
        pass.set_vertex_buffer(0, self.grid_vbuf.slice(..));
        pass.draw(0..self.grid_vcount, 0..1);

        // 2. Selected face highlight overlay (translucent amber)
        if let Some(sel_id) = scene.selected_node {
            if let Some(node) = scene.nodes.get(&sel_id.0) {
                if !node.selected_faces.is_empty() {
                    if let Some(ref mesh) = node.mesh {
                        let wm = scene.world_matrix(sel_id);
                        let mut tris = Vec::with_capacity(node.selected_faces.len() * 3);
                        let hl = [0.98, 0.58, 0.14, 0.42];
                        for &ti in &node.selected_faces {
                            let base = ti as usize * 3;
                            if base + 2 < mesh.indices.len() {
                                for k in 0..3 {
                                    let p = wm.transform_point3(Vec3::from(mesh.vertices[mesh.indices[base + k] as usize].pos));
                                    tris.push(OverlayVertex { pos: p.to_array(), color: hl });
                                }
                            }
                        }
                        if !tris.is_empty() {
                            let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("rf3d_face_hl_vb"),
                                contents: bytemuck::cast_slice(&tris),
                                usage: wgpu::BufferUsages::VERTEX,
                            });
                            pass.set_pipeline(&self.tri_pipeline);
                            pass.set_bind_group(0, camera_bg, &[]);
                            pass.set_vertex_buffer(0, vb.slice(..));
                            pass.draw(0..tris.len() as u32, 0..1);
                        }
                    }
                }
            }
        }

        // 3. Transform Gizmo (depth-always on top)
        if gizmo_mode != GizmoMode::None {
            if let Some(sel_id) = scene.selected_node {
                let wm = scene.world_matrix(sel_id);
                let origin = wm.w_axis.truncate();
                let dist = scene.camera.eye().distance(origin).max(0.5);
                let len = dist * 0.18;
                let verts = build_gizmo_lines(origin, wm, gizmo_mode, active_axis, len);
                if !verts.is_empty() {
                    let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("rf3d_gizmo_vb"),
                        contents: bytemuck::cast_slice(&verts),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    pass.set_pipeline(&self.line_ontop_pipeline);
                    pass.set_bind_group(0, camera_bg, &[]);
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.draw(0..verts.len() as u32, 0..1);
                }
            }
        }
    }
}

fn build_gizmo_lines(origin: Vec3, _wm: Mat4, mode: GizmoMode, active: Option<GizmoAxis>, len: f32) -> Vec<OverlayVertex> {
    let mut v = Vec::new();
    let cx = if active == Some(GizmoAxis::X) { [1.0, 0.92, 0.35, 1.0] } else { [0.95, 0.25, 0.25, 1.0] };
    let cy = if active == Some(GizmoAxis::Y) { [1.0, 0.92, 0.35, 1.0] } else { [0.30, 0.88, 0.35, 1.0] };
    let cz = if active == Some(GizmoAxis::Z) { [1.0, 0.92, 0.35, 1.0] } else { [0.28, 0.56, 0.98, 1.0] };

    match mode {
        GizmoMode::Move | GizmoMode::Scale => {
            for (dir, col) in [(Vec3::X, cx), (Vec3::Y, cy), (Vec3::Z, cz)] {
                let tip = origin + dir * len;
                v.push(OverlayVertex { pos: origin.to_array(), color: col });
                v.push(OverlayVertex { pos: tip.to_array(), color: col });
                // Small arrowhead / cube tip lines for clear touch targeting.
                let perp = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X }.cross(dir).normalize() * (len * 0.08);
                let perp2 = dir.cross(perp).normalize() * (len * 0.08);
                let back = if mode == GizmoMode::Move { tip - dir * (len * 0.16) } else { tip };
                for p in [perp, -perp, perp2, -perp2] {
                    v.push(OverlayVertex { pos: tip.to_array(), color: col });
                    v.push(OverlayVertex { pos: (back + p).to_array(), color: col });
                }
            }
        }
        GizmoMode::Rotate => {
            let segs = 40;
            for (axis, col) in [(Vec3::X, cx), (Vec3::Y, cy), (Vec3::Z, cz)] {
                let q = Quat::from_rotation_arc(Vec3::Z, axis);
                for i in 0..segs {
                    let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
                    let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
                    let p0 = origin + q * (Vec3::new(a0.cos(), a0.sin(), 0.0) * len * 0.85);
                    let p1 = origin + q * (Vec3::new(a1.cos(), a1.sin(), 0.0) * len * 0.85);
                    v.push(OverlayVertex { pos: p0.to_array(), color: col });
                    v.push(OverlayVertex { pos: p1.to_array(), color: col });
                }
            }
        }
        GizmoMode::None => {}
    }
    v
}
