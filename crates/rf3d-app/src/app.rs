use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, RichText, Slider};
use glam::{Quat, Vec2, Vec3};
use rf3d_core::math::ray_segment_distance;
use rf3d_core::{
    assign_faces_to_group, detect_uv_islands, grow_face_selection, restore_original_uvs,
    select_faces_by_group, select_linked_faces, shrink_face_selection, transform_uv_islands,
    BrushTool, CanvasAction, FaceGroup, HistoryManager, ImportedTexSlot, InputRouter, NodeId,
    PaintChannel, PaintEngine, Scene, TextureSlot, Transform, UndoCommand, ViewportMode,
    WorkerHandle, WorkerJob, WorkerResult,
};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
#[cfg(not(target_os = "android"))]
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use crate::platform;
use crate::renderer::overlay::{GizmoAxis, GizmoMode};
use crate::renderer::RenderState;
use crate::ui::files_ui::draw_file_dialog;
use crate::ui::inspector::draw_inspector;
use crate::ui::outliner::draw_outliner;
use crate::ui::uv_view::UvViewState;
use crate::ui::{
    apply_dark_tablet_theme, draw_tool_icon, ACCENT_AMBER, ACCENT_BLUE, ACCENT_GREEN, ACCENT_RED,
    ActiveTool, BG_BAR, BG_CARD, BG_PANEL, BORDER_SUBTLE, FaceSelectMode, FileDialogKind,
    InspectorTab, TEXT_MUTED, TEXT_PRIMARY, UiAction, UiState,
};

struct GizmoDrag {
    node_id: NodeId,
    axis: GizmoAxis,
    start_transform: Transform,
    start_screen: Vec2,
}

pub struct Rf3dApp {
    window: Option<Arc<Window>>,
    render: Option<RenderState>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    scene: Scene,
    history: HistoryManager,
    paint: PaintEngine,
    input_router: InputRouter,
    worker: WorkerHandle,
    ui: UiState,
    uv_view: UvViewState,
    viewport_rect_pts: egui::Rect,
    gizmo_drag: Option<GizmoDrag>,
    hovered_axis: Option<GizmoAxis>,
    is_suspended: bool,
    // Desktop mouse fallback state
    #[cfg(not(target_os = "android"))]
    mouse_pos: Vec2,
    #[cfg(not(target_os = "android"))]
    mouse_left_down: bool,
    #[cfg(not(target_os = "android"))]
    mouse_right_down: bool,
    #[cfg(not(target_os = "android"))]
    mouse_mid_down: bool,
    shift_held: bool,
}

impl Default for Rf3dApp {
    fn default() -> Self {
        Self::new()
    }
}

impl Rf3dApp {
    pub fn new() -> Self {
        let egui_ctx = egui::Context::default();
        apply_dark_tablet_theme(&egui_ctx);
        let mut ui = UiState::new(platform::default_storage_root());
        ui.has_all_files = platform::has_all_files_access();
        Self {
            window: None,
            render: None,
            egui_ctx,
            egui_state: None,
            scene: Scene::with_starter_assembly(),
            history: HistoryManager::default(),
            paint: PaintEngine::new(),
            input_router: InputRouter::new(),
            worker: WorkerHandle::spawn(),
            ui,
            uv_view: UvViewState::default(),
            viewport_rect_pts: egui::Rect::from_min_size(egui::pos2(280.0, 52.0), egui::vec2(720.0, 620.0)),
            gizmo_drag: None,
            hovered_axis: None,
            is_suspended: false,
            #[cfg(not(target_os = "android"))]
            mouse_pos: Vec2::ZERO,
            #[cfg(not(target_os = "android"))]
            mouse_left_down: false,
            #[cfg(not(target_os = "android"))]
            mouse_right_down: false,
            #[cfg(not(target_os = "android"))]
            mouse_mid_down: false,
            shift_held: false,
        }
    }

    /// True ONLY when `pos` lies outside the 3D viewport or over a real egui window/popup/panel.
    fn is_point_over_ui(&self, pos: egui::Pos2) -> bool {
        if self.ui.file_dialog.is_some() {
            return true;
        }
        if !self.viewport_rect_pts.contains(pos) {
            return true;
        }
        self.egui_ctx
            .layer_id_at(pos)
            .map(|l| l.order != egui::Order::Background)
            .unwrap_or(false)
    }

    fn poll_platform_and_worker(&mut self) {
        // 1. Drain SAF picker results from Kotlin Activity
        for pr in platform::drain_picker_results() {
            if pr.tag == "import" {
                self.ui.pending_events.push(UiAction::ImportModels(pr.paths));
            } else if pr.tag == "open_project" {
                if let Some(p) = pr.paths.into_iter().next() {
                    self.ui.pending_events.push(UiAction::OpenProject(p));
                }
            } else if pr.tag == "save_project" {
                if let Some(p) = pr.paths.into_iter().next() {
                    self.ui.pending_events.push(UiAction::SaveProject(p));
                }
            } else if pr.tag == "export" {
                if let Some(p) = pr.paths.into_iter().next() {
                    let opts = self.ui.export_opts.clone();
                    self.ui.pending_events.push(UiAction::ExportScene(p, opts));
                }
            } else if let Some(rest) = pr.tag.strip_prefix("tex:") {
                let parts: Vec<&str> = rest.split(':').collect();
                if parts.len() == 2 {
                    if let (Ok(mid), Ok(slot_idx), Some(path)) = (
                        parts[0].parse::<u32>(),
                        parts[1].parse::<u8>(),
                        pr.paths.into_iter().next(),
                    ) {
                        self.ui.pending_events.push(UiAction::LoadTexture {
                            material_id: mid,
                            slot_idx,
                            path,
                        });
                    }
                }
            }
            self.ui.file_dialog = None;
        }

        // 2. Drain Android raw S Pen / Finger MotionEvents (exact TOOL_TYPE separation)
        let pointer_events = platform::drain_pointer_events();
        let ppp = self.egui_ctx.pixels_per_point().max(1.0);
        for mut ev in pointer_events {
            // Convert Android physical pixels -> egui logical dp (including touch_major!)
            ev.x /= ppp;
            ev.y /= ppp;
            ev.touch_major /= ppp;
            let over_ui = self.is_point_over_ui(egui::pos2(ev.x, ev.y));
            let actions = self.input_router.process(ev, over_ui);
            for a in actions {
                self.handle_canvas_action(a);
            }
        }

        // 3. Poll background worker results
        while let Some(res) = self.worker.poll() {
            match res {
                WorkerResult::ModelImported { name, imported } => {
                    let mut mat_remap = HashMap::new();
                    let tex_ids: Vec<_> = imported
                        .textures
                        .into_iter()
                        .map(|t| self.scene.textures.insert(t))
                        .collect();
                    let mut mats = imported.materials;
                    for (mi, slot, ti) in imported.material_textures {
                        if let (Some(m), Some(&tid)) = (mats.get_mut(mi), tex_ids.get(ti)) {
                            match slot {
                                ImportedTexSlot::Albedo => m.albedo_map = Some(tid),
                                ImportedTexSlot::Roughness => m.roughness_map = Some(tid),
                                ImportedTexSlot::Metallic => m.metallic_map = Some(tid),
                                ImportedTexSlot::Normal => m.normal_map = Some(tid),
                            }
                        }
                    }
                    for (mi, m) in mats.into_iter().enumerate() {
                        let sid = self.scene.insert_material(m);
                        mat_remap.insert(mi, sid);
                    }
                    let mut node_remap: HashMap<usize, NodeId> = HashMap::new();
                    let mut last_id = None;
                    for (idx, inode) in imported.nodes.into_iter().enumerate() {
                        let parent = inode.parent_idx.and_then(|pi| node_remap.get(&pi).copied());
                        let mat_id = inode
                            .material_idx
                            .and_then(|mi| mat_remap.get(&mi).copied())
                            .unwrap_or(0);
                        let nid = if let Some(mut g) = inode.mesh {
                            g.id = self.scene.alloc_mesh_id();
                            self.scene.add_mesh_node(inode.name, g, mat_id, parent)
                        } else {
                            self.scene.add_empty_node(inode.name, parent)
                        };
                        if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                            n.local_transform = inode.transform;
                        }
                        node_remap.insert(idx, nid);
                        last_id = Some(nid);
                    }
                    if let Some(id) = last_id {
                        self.scene.selected_node = Some(id);
                        if let Some(n) = self.scene.nodes.get(&id.0) {
                            self.scene.selected_material_id = n.material_id;
                        }
                    }
                    self.scene.focus_all();
                    self.ui.toast(format!("Imported {name}"), false);
                }
                WorkerResult::ModelExported { path, summary } => {
                    platform::commit_saf_output(&path);
                    self.ui.toast(summary, false);
                }
                WorkerResult::ProjectLoaded { path, scene } => {
                    self.scene = *scene;
                    self.history.clear();
                    self.ui.current_project_path = Some(path.clone());
                    self.ui.toast(format!("Opened {}", path.display()), false);
                }
                WorkerResult::ProjectSaved { path, bytes } => {
                    platform::commit_saf_output(&path);
                    self.ui.current_project_path = Some(path.clone());
                    self.ui.toast(
                        format!("Saved {:.2} MB", bytes as f32 / (1024.0 * 1024.0)),
                        false,
                    );
                }
                WorkerResult::UvUnwrapped {
                    node_id,
                    mesh,
                    message,
                } => {
                    if let Some(n) = self.scene.nodes.get_mut(&node_id.0) {
                        if let Some(before) = n.mesh.clone() {
                            let after = Arc::new(mesh);
                            n.mesh = Some(Arc::clone(&after));
                            self.history.push(UndoCommand::ReplaceMesh {
                                node_id,
                                before,
                                after,
                            });
                        }
                    }
                    self.ui.selected_uv_islands.clear();
                    self.ui.toast(message, false);
                }
                WorkerResult::AtlasBaked { result } => {
                    let alb_id = self.scene.textures.insert(result.albedo);
                    let rgh_id = self.scene.textures.insert(result.roughness);
                    let met_id = self.scene.textures.insert(result.metallic);
                    let nrm_id = self.scene.textures.insert(result.normal);
                    let mut m = rf3d_core::PbrMaterial::new(0, "Unified Atlas".into());
                    m.albedo_factor = [1.0, 1.0, 1.0, 1.0];
                    m.roughness_factor = 1.0;
                    m.metallic_factor = 1.0;
                    m.albedo_map = Some(alb_id);
                    m.roughness_map = Some(rgh_id);
                    m.metallic_map = Some(met_id);
                    m.normal_map = Some(nrm_id);
                    m.paint_resolution = result.atlas_size;
                    let new_mat_id = self.scene.insert_material(m);
                    for (nid, new_mesh) in result.updated_meshes {
                        if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                            let mut nm = new_mesh;
                            for g in &mut nm.groups {
                                g.material_id = new_mat_id;
                            }
                            n.mesh = Some(Arc::new(nm));
                            n.material_id = new_mat_id;
                        }
                    }
                    self.scene.selected_material_id = new_mat_id;
                    self.ui.toast(
                        format!("Unified {}x{} Atlas baked", result.atlas_size, result.atlas_size),
                        false,
                    );
                }
                WorkerResult::TextureLoaded {
                    material_id,
                    slot,
                    name,
                    texture,
                } => {
                    let tid = self.scene.textures.insert(texture);
                    if let Some(m) = self.scene.materials.get_mut(&material_id) {
                        match slot {
                            TextureSlot::Albedo => m.albedo_map = Some(tid),
                            TextureSlot::Roughness => m.roughness_map = Some(tid),
                            TextureSlot::Metallic => m.metallic_map = Some(tid),
                            TextureSlot::Normal => m.normal_map = Some(tid),
                        }
                        if let Some(ch) = slot.channel() {
                            m.composite_channel(ch, &mut self.scene.textures, None);
                        }
                        m.bump_revision();
                    }
                    self.ui.toast(format!("Loaded texture {name}"), false);
                }
                WorkerResult::Error { job, message } => {
                    self.ui.toast(format!("{job} failed: {message}"), true);
                }
            }
        }
    }

    fn process_ui_actions(&mut self) {
        let actions = std::mem::take(&mut self.ui.pending_events);
        for act in actions {
            match act {
                UiAction::NewScene => {
                    self.scene = Scene::new();
                    self.history.clear();
                    self.ui.current_project_path = None;
                    self.ui.toast("New scene created", false);
                }
                UiAction::Undo => {
                    if let Some(lbl) = self.history.undo(&mut self.scene) {
                        self.ui.toast(format!("Undo: {lbl}"), false);
                    }
                }
                UiAction::Redo => {
                    if let Some(lbl) = self.history.redo(&mut self.scene) {
                        self.ui.toast(format!("Redo: {lbl}"), false);
                    }
                }
                UiAction::Focus => self.scene.focus_selected(),
                UiAction::SetCameraPreset(preset) => {
                    match preset {
                        0 => {
                            self.scene.camera.yaw = 0.65;
                            self.scene.camera.pitch = 0.42;
                        }
                        1 => {
                            self.scene.camera.yaw = 0.0;
                            self.scene.camera.pitch = 0.0;
                        }
                        2 => {
                            self.scene.camera.yaw = std::f32::consts::FRAC_PI_2;
                            self.scene.camera.pitch = 0.0;
                        }
                        _ => {
                            self.scene.camera.yaw = 0.0;
                            self.scene.camera.pitch = 1.48;
                        }
                    }
                    self.scene.focus_all();
                }
                UiAction::GroundSelected => {
                    if let Some(id) = self.scene.selected_node {
                        if let Some((before, after)) = self.scene.ground_to_zero(id) {
                            self.history.push(UndoCommand::Transform {
                                node_id: id,
                                before,
                                after,
                            });
                            self.ui.toast("Grounded to Y = 0", false);
                        }
                    }
                }
                UiAction::ToggleSnap => self.scene.snap.enabled = !self.scene.snap.enabled,
                UiAction::ImportModels(paths) => {
                    for p in paths {
                        self.worker.submit(WorkerJob::ImportModel { path: p });
                    }
                }
                UiAction::OpenProject(path) => {
                    self.worker.submit(WorkerJob::LoadProject { path });
                }
                UiAction::SaveProject(path) => {
                    self.worker.submit(WorkerJob::SaveProject {
                        path,
                        scene: Box::new(self.scene.clone()),
                    });
                }
                UiAction::ExportScene(path, options) => {
                    self.worker.submit(WorkerJob::ExportModel {
                        path,
                        scene: Box::new(self.scene.clone()),
                        options,
                    });
                }
                UiAction::LoadTexture {
                    material_id,
                    slot_idx,
                    path,
                } => {
                    let slot = match slot_idx {
                        0 => TextureSlot::Albedo,
                        1 => TextureSlot::Roughness,
                        2 => TextureSlot::Metallic,
                        _ => TextureSlot::Normal,
                    };
                    self.worker.submit(WorkerJob::LoadTexture {
                        material_id,
                        slot,
                        path,
                    });
                }
                UiAction::RunAutoUnwrap(nid) => {
                    if let Some(mesh) = self.scene.nodes.get(&nid.0).and_then(|n| n.mesh.clone()) {
                        self.worker.submit(WorkerJob::AutoUnwrapUv {
                            node_id: nid,
                            mesh,
                            config: self.ui.unwrap_cfg.clone(),
                        });
                    }
                }
                UiAction::RestoreOriginalUvs(nid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(before) = n.mesh.clone() {
                            let mut cloned = before.as_ref().clone();
                            if restore_original_uvs(&mut cloned) {
                                let after = Arc::new(cloned);
                                n.mesh = Some(Arc::clone(&after));
                                self.history.push(UndoCommand::ReplaceMesh {
                                    node_id: nid,
                                    before,
                                    after,
                                });
                                self.ui.toast("Restored original UVs", false);
                            }
                        }
                    }
                }
                UiAction::RepackUvs(nid) => {
                    if let Some(mesh) = self.scene.nodes.get(&nid.0).and_then(|n| n.mesh.clone()) {
                        self.worker.submit(WorkerJob::RepackUv {
                            node_id: nid,
                            mesh,
                            padding: self.ui.unwrap_cfg.padding,
                            resolution: self.ui.unwrap_cfg.resolution,
                        });
                    }
                }
                UiAction::BakeAtlas => {
                    let nodes: Vec<NodeId> = if self.ui.atlas_all_visible {
                        self.scene
                            .ordered_node_ids()
                            .into_iter()
                            .map(|(id, _)| id)
                            .filter(|id| {
                                self.scene.is_effectively_visible(*id)
                                    && self.scene.nodes.get(&id.0).and_then(|n| n.mesh.as_ref()).is_some()
                            })
                            .collect()
                    } else {
                        self.scene.selected_node.into_iter().collect()
                    };
                    self.worker.submit(WorkerJob::BakeAtlas {
                        scene: Box::new(self.scene.clone()),
                        nodes,
                        size: self.ui.atlas_size,
                        padding: self.ui.atlas_padding,
                    });
                }
                UiAction::DeleteNode(nid) => {
                    let removed = self.scene.delete_node_recursive(nid);
                    if !removed.is_empty() {
                        self.history.push(UndoCommand::DeleteNodes { nodes: removed });
                    }
                }
                UiAction::DuplicateNode(nid) => {
                    if let Some(new_id) = self.scene.duplicate_node(nid) {
                        if let Some(n) = self.scene.nodes.get(&new_id.0).cloned() {
                            self.history.push(UndoCommand::AddNode { node: n });
                        }
                    }
                }
                UiAction::RenameNode(nid, new_name) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        let before = std::mem::replace(&mut n.name, new_name.clone());
                        if before != new_name {
                            self.history.push(UndoCommand::RenameNode {
                                node_id: nid,
                                before,
                                after: new_name,
                            });
                        }
                    }
                }
                UiAction::ReparentNode(nid, new_parent) => {
                    let before_parent = self.scene.nodes.get(&nid.0).and_then(|n| n.parent);
                    let before_t = self.scene.nodes.get(&nid.0).map(|n| n.local_transform);
                    if self.scene.reparent(nid, new_parent, true) {
                        if let (Some(bt), Some(at)) = (
                            before_t,
                            self.scene.nodes.get(&nid.0).map(|n| n.local_transform),
                        ) {
                            self.history.push(UndoCommand::ReparentNode {
                                node_id: nid,
                                before_parent,
                                before_transform: bt,
                                after_parent: new_parent,
                                after_transform: at,
                            });
                        }
                    }
                }
                UiAction::ToggleVisibility(nid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        let before = n.visible;
                        n.visible = !n.visible;
                        self.history.push(UndoCommand::ToggleVisibility {
                            node_id: nid,
                            before,
                            after: n.visible,
                        });
                    }
                }
                UiAction::SnapPartToPart(src, dst, axis) => {
                    if let Some((before, after)) = self.scene.snap_part_to_part(src, dst, axis) {
                        self.history.push(UndoCommand::Transform {
                            node_id: src,
                            before,
                            after,
                        });
                        self.ui.toast("Snapped bounds flush", false);
                    }
                }
                UiAction::CreateFaceGroupFromSelection(nid, name, mat_id) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(ref mut mesh_arc) = n.mesh {
                            if !n.selected_faces.is_empty() {
                                let mesh = Arc::make_mut(mesh_arc);
                                let gid = mesh.next_group_id();
                                mesh.groups.push(FaceGroup {
                                    id: gid,
                                    name: name.clone(),
                                    color: [0.38, 0.72, 0.95],
                                    material_id: mat_id,
                                });
                                assign_faces_to_group(mesh, &n.selected_faces, gid);
                                self.ui.toast(format!("Created Face Group '{name}'"), false);
                            }
                        }
                    }
                }
                UiAction::AssignFacesToGroup(nid, gid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(ref mut mesh_arc) = n.mesh {
                            assign_faces_to_group(Arc::make_mut(mesh_arc), &n.selected_faces, gid);
                        }
                    }
                }
                UiAction::SelectGroupFaces(nid, gid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(ref mesh) = n.mesh {
                            n.selected_faces = select_faces_by_group(mesh, gid);
                        }
                    }
                }
                UiAction::GrowFaces(nid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(ref mesh) = n.mesh {
                            grow_face_selection(mesh, &mut n.selected_faces);
                        }
                    }
                }
                UiAction::ShrinkFaces(nid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(ref mesh) = n.mesh {
                            shrink_face_selection(mesh, &mut n.selected_faces);
                        }
                    }
                }
                UiAction::SelectAllFaces(nid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(ref mesh) = n.mesh {
                            n.selected_faces = (0..mesh.triangle_count() as u32).collect();
                        }
                    }
                }
                UiAction::InvertFaces(nid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        if let Some(ref mesh) = n.mesh {
                            let all = mesh.triangle_count() as u32;
                            let next = (0..all)
                                .filter(|t| !n.selected_faces.contains(t))
                                .collect();
                            n.selected_faces = next;
                        }
                    }
                }
                UiAction::ClearFaces(nid) => {
                    if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                        n.selected_faces.clear();
                    }
                }
                UiAction::TransformUvIslands {
                    translate,
                    rotate_deg,
                    scale,
                } => {
                    if let Some(nid) = self.scene.selected_node {
                        if let Some(n) = self.scene.nodes.get_mut(&nid.0) {
                            if let Some(ref mut mesh_arc) = n.mesh {
                                let mesh = Arc::make_mut(mesh_arc);
                                let islands = detect_uv_islands(mesh);
                                let mut pivot = Vec2::ZERO;
                                let mut cnt = 0.0;
                                for &ii in &self.ui.selected_uv_islands {
                                    if let Some(isl) = islands.get(ii) {
                                        pivot += isl.center();
                                        cnt += 1.0;
                                    }
                                }
                                if cnt > 0.0 {
                                    pivot /= cnt;
                                    transform_uv_islands(
                                        mesh,
                                        &islands,
                                        &self.ui.selected_uv_islands,
                                        Vec2::from(translate),
                                        rotate_deg.to_radians(),
                                        Vec2::splat(scale),
                                        pivot,
                                    );
                                }
                            }
                        }
                    }
                }
                UiAction::RequestAllFilesAccess => platform::request_all_files_access(),
                UiAction::LaunchSafOpen { tag, multi } => platform::launch_open_document(&tag, multi),
                UiAction::LaunchSafCreate { tag, name, mime } => {
                    platform::launch_create_document(&tag, &name, &mime)
                }
            }
        }
    }

    fn pick_gizmo_axis(&self, local_x: f32, local_y: f32) -> Option<GizmoAxis> {
        let mode = self.ui.tool.gizmo_mode();
        if mode == GizmoMode::None {
            return None;
        }
        let sel_id = self.scene.selected_node?;
        let wm = self.scene.world_matrix(sel_id);
        let origin = wm.w_axis.truncate();
        let vw = self.viewport_rect_pts.width().max(1.0);
        let vh = self.viewport_rect_pts.height().max(1.0);
        let ray = self.scene.camera.screen_ray(local_x, local_y, vw, vh);
        let dist = self.scene.camera.eye().distance(origin).max(0.5);
        let len = dist * 0.18;
        let threshold = len * 0.22;

        let mut best = None;
        let mut best_d = threshold;
        for (dir, axis) in [
            (Vec3::X, GizmoAxis::X),
            (Vec3::Y, GizmoAxis::Y),
            (Vec3::Z, GizmoAxis::Z),
        ] {
            let (d, _, _) = ray_segment_distance(&ray, origin, origin + dir * len);
            if d < best_d {
                best_d = d;
                best = Some(axis);
            }
        }
        best
    }

    fn handle_canvas_action(&mut self, action: CanvasAction) {
        let vr = self.viewport_rect_pts;
        let vw = vr.width().max(1.0);
        let vh = vr.height().max(1.0);

        match action {
            CanvasAction::Orbit { dx, dy } => self.scene.camera.orbit(dx, dy),
            CanvasAction::Pan { dx, dy } => self.scene.camera.pan(dx, dy, vh),
            CanvasAction::Zoom { delta } => self.scene.camera.zoom(delta),
            CanvasAction::StylusDown {
                x,
                y,
                pressure,
                eraser,
                ..
            } => {
                let lx = x - vr.left();
                let ly = y - vr.top();
                if matches!(self.ui.tool, ActiveTool::Move | ActiveTool::Rotate | ActiveTool::Scale) {
                    if let Some(axis) = self.pick_gizmo_axis(lx, ly) {
                        if let Some(sel_id) = self.scene.selected_node {
                            if let Some(n) = self.scene.nodes.get(&sel_id.0) {
                                self.gizmo_drag = Some(GizmoDrag {
                                    node_id: sel_id,
                                    axis,
                                    start_transform: n.local_transform,
                                    start_screen: Vec2::new(lx, ly),
                                });
                                self.hovered_axis = Some(axis);
                                return;
                            }
                        }
                    }
                }
                match self.ui.tool {
                    ActiveTool::Select | ActiveTool::Move | ActiveTool::Rotate | ActiveTool::Scale => {
                        let ray = self.scene.camera.screen_ray(lx, ly, vw, vh);
                        if let Some((nid, _, _, _, _)) = self.scene.raycast(&ray) {
                            self.scene.selected_node = Some(nid);
                            if let Some(n) = self.scene.nodes.get(&nid.0) {
                                self.scene.selected_material_id = n.material_id;
                            }
                        }
                    }
                    ActiveTool::FaceSelect => self.apply_face_select(lx, ly, vw, vh),
                    ActiveTool::Paint => {
                        if let Some(sel_id) = self.scene.selected_node {
                            let mat_id = self
                                .scene
                                .nodes
                                .get(&sel_id.0)
                                .map(|n| n.material_id)
                                .unwrap_or(self.scene.selected_material_id);
                            if self.ui.brush.tool == BrushTool::Eyedropper && !eraser {
                                let ray = self.scene.camera.screen_ray(lx, ly, vw, vh);
                                if let Some((tri, bary, _)) = self.scene.raycast_node(sel_id, &ray) {
                                    if let Some(mesh) = self.scene.nodes.get(&sel_id.0).and_then(|n| n.mesh.as_ref()) {
                                        let uv = mesh.triangle_uv(tri as usize, bary);
                                        if let Some(col) = PaintEngine::pick_at_uv(&self.scene, mat_id, self.ui.brush.channel, uv) {
                                            if self.ui.brush.channel == PaintChannel::Albedo {
                                                self.ui.brush.color = col;
                                            } else {
                                                self.ui.brush.scalar_value = col[0];
                                            }
                                            self.ui.toast("Picked color", false);
                                        }
                                    }
                                }
                            } else {
                                self.paint.begin_stroke(
                                    &mut self.scene,
                                    mat_id,
                                    self.ui.active_paint_layer_id,
                                    &self.ui.brush,
                                    Vec2::new(lx, ly),
                                    eraser,
                                );
                                self.paint.stroke_3d(
                                    &mut self.scene,
                                    sel_id,
                                    Vec2::new(lx, ly),
                                    vw,
                                    vh,
                                    pressure,
                                    &self.ui.brush,
                                );
                            }
                        }
                    }
                }
            }
            CanvasAction::StylusMove {
                x, y, pressure, ..
            } => {
                let lx = x - vr.left();
                let ly = y - vr.top();
                if let Some(ref drag) = self.gizmo_drag {
                    let delta = Vec2::new(lx, ly) - drag.start_screen;
                    let axis_vec = match drag.axis {
                        GizmoAxis::X => Vec3::X,
                        GizmoAxis::Y => Vec3::Y,
                        GizmoAxis::Z => Vec3::Z,
                    };
                    let sens = (self.scene.camera.distance * 0.0045).max(0.002);
                    let mut next = drag.start_transform;
                    let amount = (delta.x - delta.y) * sens;
                    match self.ui.tool {
                        ActiveTool::Move => {
                            next.position = self.scene.snap.snap_vec3(drag.start_transform.position + axis_vec * amount);
                        }
                        ActiveTool::Rotate => {
                            let deg = self.scene.snap.snap_angle_deg((delta.x - delta.y) * 0.45);
                            let q = Quat::from_axis_angle(axis_vec, deg.to_radians());
                            next.rotation = (q * drag.start_transform.rotation).normalize();
                        }
                        ActiveTool::Scale => {
                            let s = drag.start_transform.scale + axis_vec * amount;
                            next.scale = self.scene.snap.snap_scale(s.max(Vec3::splat(0.02)));
                        }
                        _ => {}
                    }
                    if let Some(n) = self.scene.nodes.get_mut(&drag.node_id.0) {
                        n.local_transform = next;
                    }
                } else if self.ui.tool == ActiveTool::Paint && self.paint.is_stroking() {
                    if let Some(sel_id) = self.scene.selected_node {
                        self.paint.stroke_3d(
                            &mut self.scene,
                            sel_id,
                            Vec2::new(lx, ly),
                            vw,
                            vh,
                            pressure,
                            &self.ui.brush,
                        );
                    }
                } else if self.ui.tool == ActiveTool::FaceSelect
                    && self.ui.face_select_mode == FaceSelectMode::Brush
                {
                    self.apply_face_select(lx, ly, vw, vh);
                }
            }
            CanvasAction::StylusUp { .. } => {
                if let Some(drag) = self.gizmo_drag.take() {
                    if let Some(after) = self.scene.nodes.get(&drag.node_id.0).map(|n| n.local_transform) {
                        if after != drag.start_transform {
                            self.history.push(UndoCommand::Transform {
                                node_id: drag.node_id,
                                before: drag.start_transform,
                                after,
                            });
                        }
                    }
                }
                self.hovered_axis = None;
                if self.paint.is_stroking() {
                    if let Some(delta) = self.paint.end_stroke(&self.scene, self.ui.brush.seam_bleed_px) {
                        self.history.push(UndoCommand::PaintDelta(delta));
                    }
                }
            }
            CanvasAction::Ignored => {}
        }
    }

    fn apply_face_select(&mut self, lx: f32, ly: f32, vw: f32, vh: f32) {
        let Some(sel_id) = self.scene.selected_node else { return };
        let ray = self.scene.camera.screen_ray(lx, ly, vw, vh);
        let Some((tri, _bary, hit_wp)) = self.scene.raycast_node(sel_id, &ray) else { return };
        let mode = self.ui.face_select_mode;
        let angle = self.ui.face_linked_angle_deg;
        let brush_r = self.ui.face_brush_radius_px;
        let wm = self.scene.world_matrix(sel_id);
        let world_r = (brush_r / vh.max(1.0)) * self.scene.camera.distance * 0.9;

        if let Some(node) = self.scene.nodes.get_mut(&sel_id.0) {
            if let Some(ref mesh) = node.mesh {
                match mode {
                    FaceSelectMode::Single => {
                        if !node.selected_faces.insert(tri) {
                            node.selected_faces.remove(&tri);
                        }
                    }
                    FaceSelectMode::Linked => {
                        let linked = select_linked_faces(mesh, tri, angle);
                        for t in linked {
                            node.selected_faces.insert(t);
                        }
                    }
                    FaceSelectMode::Brush => {
                        if let Some(ref bvh) = mesh.bvh {
                            let local_c = wm.inverse().transform_point3(hit_wp);
                            let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.pos).collect();
                            let mut hits = Vec::new();
                            bvh.query_sphere(local_c, world_r, &positions, &mesh.indices, &mut hits);
                            for t in hits {
                                node.selected_faces.insert(t);
                            }
                        } else {
                            node.selected_faces.insert(tri);
                        }
                    }
                }
            }
        }
    }

    fn build_ui(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let is_narrow = screen.width() < 860.0;
        let backend_lbl = self.render.as_ref().map(|r| r.backend_label).unwrap_or("...");

        // --- TOP STUDIO BAR (52dp, uncluttered) ---
        egui::TopBottomPanel::top("rf3d_top_bar")
            .exact_height(52.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_BAR)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand badge
                    egui::Frame::new()
                        .fill(Color32::from_rgb(28, 46, 82))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Rf3D")
                                    .strong()
                                    .size(15.5)
                                    .color(Color32::from_rgb(147, 197, 253)),
                            );
                        });

                    ui.add_space(4.0);
                    let import_btn = egui::Button::new(
                        RichText::new("Import").strong().color(Color32::WHITE),
                    )
                    .fill(ACCENT_BLUE)
                    .min_size(egui::vec2(72.0, 34.0));
                    if ui.add(import_btn).clicked() {
                        self.ui.has_all_files = platform::has_all_files_access();
                        self.ui.invalidate_dir_cache();
                        self.ui.file_dialog = Some(FileDialogKind::ImportModels);
                    }
                    if ui
                        .add(egui::Button::new("Export").min_size(egui::vec2(66.0, 34.0)))
                        .clicked()
                    {
                        self.ui.has_all_files = platform::has_all_files_access();
                        self.ui.browser_filename = "rf3d_export.glb".into();
                        self.ui.file_dialog = Some(FileDialogKind::ExportScene);
                    }
                    egui::menu::menu_button(ui, "Project", |ui| {
                        if ui.button("New Scene").clicked() {
                            self.ui.pending_events.push(UiAction::NewScene);
                            ui.close_menu();
                        }
                        if ui.button("Open .rf3d...").clicked() {
                            self.ui.has_all_files = platform::has_all_files_access();
                            self.ui.invalidate_dir_cache();
                            self.ui.file_dialog = Some(FileDialogKind::OpenProject);
                            ui.close_menu();
                        }
                        if ui.button("Save .rf3d...").clicked() {
                            self.ui.has_all_files = platform::has_all_files_access();
                            self.ui.browser_filename = "scene.rf3d".into();
                            self.ui.file_dialog = Some(FileDialogKind::SaveProject);
                            ui.close_menu();
                        }
                    });

                    ui.separator();
                    if ui
                        .add_enabled(self.history.can_undo(), egui::Button::new("Undo").min_size(egui::vec2(54.0, 34.0)))
                        .clicked()
                    {
                        self.ui.pending_events.push(UiAction::Undo);
                    }
                    if ui
                        .add_enabled(self.history.can_redo(), egui::Button::new("Redo").min_size(egui::vec2(54.0, 34.0)))
                        .clicked()
                    {
                        self.ui.pending_events.push(UiAction::Redo);
                    }

                    ui.separator();
                    let is_hdri = self.scene.viewport_mode == ViewportMode::MaterialPreview;
                    if ui.selectable_label(is_hdri, "Studio HDRI").clicked() {
                        self.scene.viewport_mode = ViewportMode::MaterialPreview;
                    }
                    if ui.selectable_label(!is_hdri, "Single Light").clicked() {
                        self.scene.viewport_mode = ViewportMode::FullPreview;
                    }
                    if !is_hdri && ui.small_button("Light").clicked() {
                        self.ui.show_light_popover = !self.ui.show_light_popover;
                    }

                    if !is_narrow {
                        ui.separator();
                        if ui.selectable_label(self.ui.uv_split_open, "UV 2D").clicked() {
                            self.ui.uv_split_open = !self.ui.uv_split_open;
                        }
                        if ui.button("Focus").clicked() {
                            self.ui.pending_events.push(UiAction::Focus);
                        }
                        if ui.button("Y=0").clicked() {
                            self.ui.pending_events.push(UiAction::GroundSelected);
                        }
                        if ui.selectable_label(self.scene.snap.enabled, "Snap").clicked() {
                            self.ui.pending_events.push(UiAction::ToggleSnap);
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // GPU backend pill
                        egui::Frame::new()
                            .fill(Color32::from_rgb(20, 48, 38))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.label(RichText::new(backend_lbl).size(11.5).strong().color(ACCENT_GREEN));
                            });
                        if ui
                            .selectable_label(self.ui.show_inspector, "Inspector")
                            .clicked()
                        {
                            self.ui.show_inspector = !self.ui.show_inspector;
                        }
                        if ui
                            .selectable_label(self.ui.show_outliner, "Scene")
                            .clicked()
                        {
                            self.ui.show_outliner = !self.ui.show_outliner;
                        }
                        if self.worker.is_busy() {
                            ui.spinner();
                            ui.label(RichText::new(self.worker.status()).size(12.0).color(ACCENT_AMBER));
                        }
                    });
                });
            });

        // --- LEFT VERTICAL VECTOR TOOL RAIL (56dp) ---
        egui::SidePanel::left("rf3d_tool_rail")
            .exact_width(56.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(BG_BAR)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(6, 10)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    for tool in [
                        ActiveTool::Select,
                        ActiveTool::Move,
                        ActiveTool::Rotate,
                        ActiveTool::Scale,
                        ActiveTool::FaceSelect,
                        ActiveTool::Paint,
                    ] {
                        let active = self.ui.tool == tool;
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::click());
                        let fill = if active {
                            ACCENT_BLUE
                        } else if resp.hovered() {
                            Color32::from_rgb(42, 50, 68)
                        } else {
                            Color32::from_rgb(28, 33, 45)
                        };
                        let stroke = if active {
                            egui::Stroke::new(1.4_f32, Color32::from_rgb(147, 197, 253))
                        } else {
                            egui::Stroke::new(1.0_f32, BORDER_SUBTLE)
                        };
                        ui.painter().rect(rect, egui::CornerRadius::same(10), fill, stroke, egui::StrokeKind::Inside);
                        let icon_col = if active { Color32::WHITE } else { TEXT_PRIMARY };
                        draw_tool_icon(ui.painter(), rect, tool, icon_col);
                        if resp.on_hover_text(tool.label()).clicked() {
                            self.ui.tool = tool;
                            if tool == ActiveTool::Paint {
                                self.ui.tab = InspectorTab::Paint;
                                self.ui.show_inspector = true;
                            } else if tool == ActiveTool::FaceSelect {
                                self.ui.tab = InspectorTab::Faces;
                                self.ui.show_inspector = true;
                            }
                        }
                        ui.add_space(6.0);
                    }
                });
            });

        // --- COLLAPSIBLE SCENE OUTLINER ---
        if self.ui.show_outliner {
            egui::SidePanel::left("rf3d_outliner")
                .default_width(220.0)
                .width_range(175.0..=300.0)
                .frame(
                    egui::Frame::new()
                        .fill(BG_PANEL)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::same(10)),
                )
                .show(ctx, |ui| {
                    draw_outliner(ui, &mut self.scene, &mut self.ui);
                });
        }

        // --- COLLAPSIBLE INSPECTOR ---
        if self.ui.show_inspector {
            egui::SidePanel::right("rf3d_inspector")
                .default_width(275.0)
                .width_range(225.0..=360.0)
                .frame(
                    egui::Frame::new()
                        .fill(BG_PANEL)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::same(10)),
                )
                .show(ctx, |ui| {
                    draw_inspector(ui, &mut self.scene, &mut self.ui);
                });
        }

        // --- OPTIONAL 2D UV SPLIT VIEW ---
        if self.ui.uv_split_open {
            egui::SidePanel::right("rf3d_uv_split")
                .default_width((screen.width() * 0.34).clamp(240.0, 480.0))
                .frame(
                    egui::Frame::new()
                        .fill(BG_PANEL)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::same(10)),
                )
                .show(ctx, |ui| {
                    self.uv_view.show(ui, &mut self.scene, &mut self.ui, &mut self.paint, &mut self.history);
                });
        }

        // IMPORTANT: No CentralPanel! Compute viewport rect directly so egui never places
        // a background layer that would block 3D viewport touch/stylus hit-testing.
        let vp = ctx.available_rect();
        self.viewport_rect_pts = vp;

        // --- FLOATING BOTTOM-CENTER VIEWPORT HUD PILL ---
        let hud_y = (vp.bottom() - 52.0).max(vp.top() + 8.0);
        egui::Area::new(egui::Id::new("rf3d_hud_pills"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(vp.center().x, hud_y))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_premultiplied(20, 24, 34, 228))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(egui::CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let nav_lbl = if self.input_router.allow_single_finger_orbit {
                                "1F Orbit • 2F Pan/Zoom"
                            } else {
                                "Strict 2F Only"
                            };
                            if ui
                                .add(egui::Button::new(RichText::new(nav_lbl).size(12.0)).frame(false))
                                .on_hover_text("Toggle 1-Finger Orbit vs Strict 2-Finger Camera")
                                .clicked()
                            {
                                self.input_router.allow_single_finger_orbit =
                                    !self.input_router.allow_single_finger_orbit;
                                self.input_router.reset_touches();
                            }
                            ui.separator();
                            for (p, lbl) in [(0u8, "Persp"), (1, "Front"), (2, "Side"), (3, "Top")] {
                                if ui.small_button(lbl).clicked() {
                                    self.ui.pending_events.push(UiAction::SetCameraPreset(p));
                                }
                            }
                            if let Some((ref msg, is_err)) = self.ui.status_toast {
                                ui.separator();
                                let col = if is_err { ACCENT_RED } else { TEXT_MUTED };
                                ui.label(RichText::new(msg).size(12.0).color(col));
                            }
                        });
                    });
            });

        // Subtle active tool chip top-left of viewport
        egui::Area::new(egui::Id::new("rf3d_vp_badge"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(vp.left() + 10.0, vp.top() + 10.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_premultiplied(20, 24, 34, 200))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{}  •  S Pen edits / Finger navigates", self.ui.tool.label()))
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    });
            });

        // --- LIGHT POPOVER FOR FULL PREVIEW ---
        if self.ui.show_light_popover && self.scene.viewport_mode == ViewportMode::FullPreview {
            egui::Window::new("Single Light (Full Preview)")
                .collapsible(false)
                .default_pos(egui::pos2(screen.center().x - 130.0, 62.0))
                .show(ctx, |ui| {
                    egui::Frame::new().fill(BG_CARD).corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                        ui.add(Slider::new(&mut self.scene.light.azimuth_deg, -180.0..=180.0).text("Azimuth"));
                        ui.add(Slider::new(&mut self.scene.light.elevation_deg, -30.0..=89.0).text("Elevation"));
                        ui.add(Slider::new(&mut self.scene.light.intensity, 0.2..=8.0).text("Intensity"));
                        ui.add(Slider::new(&mut self.scene.light.ambient_fill, 0.0..=1.0).text("Ambient"));
                        ui.horizontal(|ui| {
                            ui.label("Color");
                            ui.color_edit_button_rgb(&mut self.scene.light.color);
                        });
                    });
                    if ui.button("Close").clicked() {
                        self.ui.show_light_popover = false;
                    }
                });
        }

        // --- EXTERNAL STORAGE / SAF / EXPORT MODAL ---
        draw_file_dialog(ctx, &mut self.ui);
    }
}

impl ApplicationHandler for Rf3dApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.is_suspended = false;
        self.ui.has_all_files = platform::has_all_files_access();
        self.ui.invalidate_dir_cache();

        if self.window.is_none() {
            let attrs = Window::default_attributes()
                .with_title("Rf3D")
                .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
            let win = Arc::new(event_loop.create_window(attrs).expect("create_window failed"));
            let egui_state = egui_winit::State::new(
                self.egui_ctx.clone(),
                egui::ViewportId::ROOT,
                &win,
                Some(win.scale_factor() as f32),
                None,
                None,
            );
            let render = match RenderState::new(Arc::clone(&win)) {
                Ok(r) => Some(r),
                Err(e) => {
                    log::error!("RenderState::new failed: {e}");
                    None
                }
            };
            self.window = Some(win);
            self.egui_state = Some(egui_state);
            self.render = render;
        } else if let (Some(win), Some(ref mut render)) = (self.window.clone(), self.render.as_mut()) {
            render.recreate_surface(win);
        }
        if let Some(ref win) = self.window {
            win.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _window_id: WindowId, event: WindowEvent) {
        // On Android, only pass touches to egui when hitting UI controls so 3D viewport gestures
        // (1F orbit / 2F pan+zoom / S Pen paint) never get fought or swallowed by egui_winit.
        #[cfg(target_os = "android")]
        let forward_to_egui = match &event {
            WindowEvent::Touch(t) => {
                let ppp = self.egui_ctx.pixels_per_point().max(1.0);
                let pos = egui::pos2(t.location.x as f32 / ppp, t.location.y as f32 / ppp);
                self.is_point_over_ui(pos) || self.egui_ctx.wants_pointer_input()
            }
            _ => true,
        };
        #[cfg(not(target_os = "android"))]
        let forward_to_egui = true;

        if forward_to_egui {
            if let Some(ref mut es) = self.egui_state {
                if let Some(ref win) = self.window {
                    let res = es.on_window_event(win, &event);
                    if res.consumed {
                        if let WindowEvent::RedrawRequested = event {
                            // Continue to render below.
                        } else {
                            if !self.is_suspended {
                                win.request_redraw();
                            }
                            return;
                        }
                    }
                }
            }
        }

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if !self.is_suspended {
                    if let Some(ref mut render) = self.render {
                        render.resize(size.width, size.height);
                    }
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.shift_held = m.state().shift_key();
            }
            // Desktop mouse fallback (on Android, S Pen/Finger come strictly through InputRouter via JNI)
            #[cfg(not(target_os = "android"))]
            WindowEvent::CursorMoved { position, .. } => {
                let ppp = self.egui_ctx.pixels_per_point().max(1.0);
                let next = Vec2::new(position.x as f32 / ppp, position.y as f32 / ppp);
                let delta = next - self.mouse_pos;
                self.mouse_pos = next;
                if self.mouse_right_down && !self.shift_held {
                    self.handle_canvas_action(CanvasAction::Orbit { dx: delta.x, dy: delta.y });
                } else if self.mouse_mid_down || (self.mouse_right_down && self.shift_held) {
                    self.handle_canvas_action(CanvasAction::Pan { dx: delta.x, dy: delta.y });
                } else if self.mouse_left_down {
                    self.handle_canvas_action(CanvasAction::StylusMove {
                        x: next.x,
                        y: next.y,
                        pressure: 1.0,
                        eraser: false,
                        primary_btn: false,
                    });
                }
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::MouseInput { state, button, .. } => {
                let over_ui = self.is_point_over_ui(egui::pos2(self.mouse_pos.x, self.mouse_pos.y));
                match button {
                    MouseButton::Left => {
                        if state == ElementState::Pressed && !over_ui {
                            self.mouse_left_down = true;
                            self.handle_canvas_action(CanvasAction::StylusDown {
                                x: self.mouse_pos.x,
                                y: self.mouse_pos.y,
                                pressure: 1.0,
                                eraser: false,
                                primary_btn: false,
                            });
                        } else if state == ElementState::Released && self.mouse_left_down {
                            self.mouse_left_down = false;
                            self.handle_canvas_action(CanvasAction::StylusUp {
                                x: self.mouse_pos.x,
                                y: self.mouse_pos.y,
                                eraser: false,
                            });
                        }
                    }
                    MouseButton::Right => self.mouse_right_down = state == ElementState::Pressed && !over_ui,
                    MouseButton::Middle => self.mouse_mid_down = state == ElementState::Pressed && !over_ui,
                    _ => {}
                }
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::MouseWheel { delta, .. } => {
                if !self.is_point_over_ui(egui::pos2(self.mouse_pos.x, self.mouse_pos.y)) {
                    let y = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y * 0.12,
                        MouseScrollDelta::PixelDelta(p) => p.y as f32 * 0.002,
                    };
                    self.handle_canvas_action(CanvasAction::Zoom { delta: y });
                }
            }
            WindowEvent::RedrawRequested => {
                if self.is_suspended {
                    return;
                }
                self.poll_platform_and_worker();
                self.process_ui_actions();

                let Some(win) = self.window.clone() else { return };
                let raw_input = match self.egui_state.as_mut() {
                    Some(es) => es.take_egui_input(&win),
                    None => return,
                };
                let egui_ctx = self.egui_ctx.clone();
                let full_output = egui_ctx.run(raw_input, |ctx| self.build_ui(ctx));
                if let Some(es) = self.egui_state.as_mut() {
                    es.handle_platform_output(&win, full_output.platform_output.clone());
                }

                let ppp = full_output.pixels_per_point.max(1.0);
                let vr = self.viewport_rect_pts;
                let vp_px = [
                    (vr.left() * ppp).max(0.0) as u32,
                    (vr.top() * ppp).max(0.0) as u32,
                    (vr.width() * ppp).max(1.0) as u32,
                    (vr.height() * ppp).max(1.0) as u32,
                ];
                let gizmo_mode = self.ui.tool.gizmo_mode();
                let active_axis = self.hovered_axis;
                if let Some(render) = self.render.as_mut() {
                    render.render_frame(&mut self.scene, vp_px, gizmo_mode, active_axis, &egui_ctx, full_output, ppp);
                }
                if !self.is_suspended {
                    win.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.is_suspended = true;
        self.input_router.reset_touches();
        // Release VkSurfaceKHR immediately before Android destroys ANativeWindow
        if let Some(ref mut render) = self.render {
            render.suspend();
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if !self.is_suspended {
            if let Some(ref win) = self.window {
                win.request_redraw();
            }
        }
    }
}
