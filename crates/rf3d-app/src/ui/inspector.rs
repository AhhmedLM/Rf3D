use egui::{Color32, RichText, ScrollArea, Slider, Ui};
use rf3d_core::{
    BrushTool, PaintChannel, Scene, SnapAxis,
};

use super::{ActiveTool, FaceSelectMode, FileDialogKind, InspectorTab, UiAction, UiState};

pub fn draw_inspector(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    ui.horizontal_wrapped(|ui| {
        for (tab, label) in [
            (InspectorTab::Transform, "Xform"),
            (InspectorTab::Material, "PBR"),
            (InspectorTab::Uv, "UV"),
            (InspectorTab::Faces, "Faces"),
            (InspectorTab::Paint, "Paint"),
        ] {
            if ui.selectable_label(state.tab == tab, label).clicked() {
                state.tab = tab;
                if tab == InspectorTab::Paint {
                    state.tool = ActiveTool::Paint;
                } else if tab == InspectorTab::Faces {
                    state.tool = ActiveTool::FaceSelect;
                }
            }
        }
    });
    ui.separator();

    ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| match state.tab {
        InspectorTab::Transform => draw_transform_tab(ui, scene, state),
        InspectorTab::Material => draw_material_tab(ui, scene, state),
        InspectorTab::Uv => draw_uv_tab(ui, scene, state),
        InspectorTab::Faces => draw_faces_tab(ui, scene, state),
        InspectorTab::Paint => draw_paint_tab(ui, scene, state),
    });
}

fn draw_transform_tab(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    let Some(sel_id) = scene.selected_node else {
        ui.label("Select a part in the scene or Outliner.");
        return;
    };
    let Some(node) = scene.nodes.get_mut(&sel_id.0) else { return };

    ui.label(RichText::new(&node.name).strong());
    ui.add_space(4.0);

    ui.label("Position");
    let mut pos = node.local_transform.position;
    ui.horizontal(|ui| {
        ui.label(RichText::new("X").color(Color32::from_rgb(248, 113, 113)));
        ui.add(egui::DragValue::new(&mut pos.x).speed(0.02));
        ui.label(RichText::new("Y").color(Color32::from_rgb(74, 222, 128)));
        ui.add(egui::DragValue::new(&mut pos.y).speed(0.02));
        ui.label(RichText::new("Z").color(Color32::from_rgb(96, 165, 250)));
        ui.add(egui::DragValue::new(&mut pos.z).speed(0.02));
    });
    node.local_transform.position = pos;

    ui.label("Rotation (deg)");
    let mut rot = node.local_transform.euler_degrees();
    ui.horizontal(|ui| {
        ui.label(RichText::new("X").color(Color32::from_rgb(248, 113, 113)));
        ui.add(egui::DragValue::new(&mut rot.x).speed(0.5));
        ui.label(RichText::new("Y").color(Color32::from_rgb(74, 222, 128)));
        ui.add(egui::DragValue::new(&mut rot.y).speed(0.5));
        ui.label(RichText::new("Z").color(Color32::from_rgb(96, 165, 250)));
        ui.add(egui::DragValue::new(&mut rot.z).speed(0.5));
    });
    node.local_transform.set_euler_degrees(rot);

    ui.label("Scale");
    let mut scl = node.local_transform.scale;
    ui.horizontal(|ui| {
        ui.label("X");
        ui.add(egui::DragValue::new(&mut scl.x).speed(0.02).range(0.01..=100.0));
        ui.label("Y");
        ui.add(egui::DragValue::new(&mut scl.y).speed(0.02).range(0.01..=100.0));
        ui.label("Z");
        ui.add(egui::DragValue::new(&mut scl.z).speed(0.02).range(0.01..=100.0));
    });
    node.local_transform.scale = scl;

    ui.add_space(6.0);
    if ui.button("Ground to Y = 0").clicked() {
        state.pending_events.push(UiAction::GroundSelected);
    }

    ui.separator();
    ui.label(RichText::new("Grid Snap").strong());
    ui.checkbox(&mut scene.snap.enabled, "Enable Snap");
    ui.add(Slider::new(&mut scene.snap.translate_step, 0.05..=2.0).text("Move"));
    ui.add(Slider::new(&mut scene.snap.rotate_step_deg, 1.0..=90.0).text("Rot deg"));
    ui.add(Slider::new(&mut scene.snap.scale_step, 0.05..=1.0).text("Scale"));

    ui.separator();
    ui.label(RichText::new("Snap Bounds to Part").strong());
    let others: Vec<(rf3d_core::NodeId, String)> = scene
        .ordered_node_ids()
        .into_iter()
        .filter(|(id, _)| *id != sel_id)
        .filter_map(|(id, _)| scene.nodes.get(&id.0).map(|n| (id, n.name.clone())))
        .collect();
    if others.is_empty() {
        ui.label("Import another part to snap flush.");
    } else {
        if state.snap_target_node.is_none() || state.snap_target_node == Some(sel_id) {
            state.snap_target_node = Some(others[0].0);
        }
        let target_id = state.snap_target_node.unwrap();
        let target_name = others
            .iter()
            .find(|(id, _)| *id == target_id)
            .map(|(_, s)| s.as_str())
            .unwrap_or("Target");
        egui::ComboBox::from_id_salt("snap_target_cb")
            .selected_text(target_name)
            .show_ui(ui, |ui| {
                for (id, name) in &others {
                    if ui.selectable_label(state.snap_target_node == Some(*id), name).clicked() {
                        state.snap_target_node = Some(*id);
                    }
                }
            });
        ui.horizontal_wrapped(|ui| {
            for (lbl, ax) in [
                ("+X", SnapAxis::PosX),
                ("-X", SnapAxis::NegX),
                ("+Y", SnapAxis::PosY),
                ("-Y", SnapAxis::NegY),
                ("+Z", SnapAxis::PosZ),
                ("-Z", SnapAxis::NegZ),
            ] {
                if ui.small_button(lbl).clicked() {
                    state.pending_events.push(UiAction::SnapPartToPart(sel_id, target_id, ax));
                }
            }
        });
    }
}

fn draw_material_tab(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    let mut mat_ids: Vec<u32> = scene.materials.keys().copied().collect();
    mat_ids.sort();
    let active_mid = scene.selected_material_id;
    let active_name = scene
        .materials
        .get(&active_mid)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| "Material".into());

    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("mat_select_cb")
            .selected_text(&active_name)
            .width(155.0)
            .show_ui(ui, |ui| {
                for &mid in &mat_ids {
                    let name = scene.materials[&mid].name.clone();
                    if ui.selectable_label(active_mid == mid, &name).clicked() {
                        scene.selected_material_id = mid;
                        if let Some(sel) = scene.selected_node {
                            if let Some(n) = scene.nodes.get_mut(&sel.0) {
                                n.material_id = mid;
                            }
                        }
                    }
                }
            });
        if ui.small_button("+ New").clicked() {
            let new_id = scene.add_material(format!("Material_{}", mat_ids.len()));
            scene.selected_material_id = new_id;
            if let Some(sel) = scene.selected_node {
                if let Some(n) = scene.nodes.get_mut(&sel.0) {
                    n.material_id = new_id;
                }
            }
        }
    });

    let Some(mat) = scene.materials.get_mut(&scene.selected_material_id) else { return };
    ui.separator();

    ui.horizontal(|ui| {
        ui.label("Albedo");
        let mut rgb = [mat.albedo_factor[0], mat.albedo_factor[1], mat.albedo_factor[2]];
        if ui.color_edit_button_rgb(&mut rgb).changed() {
            mat.albedo_factor[0] = rgb[0];
            mat.albedo_factor[1] = rgb[1];
            mat.albedo_factor[2] = rgb[2];
            mat.bump_revision();
        }
    });
    tex_slot_row(ui, "Albedo Map", mat.albedo_map.is_some(), mat.id, 0, &mut mat.albedo_map, state);

    ui.add_space(4.0);
    if ui.add(Slider::new(&mut mat.roughness_factor, 0.0..=1.0).text("Roughness")).changed() {
        mat.bump_revision();
    }
    tex_slot_row(ui, "Roughness Map", mat.roughness_map.is_some(), mat.id, 1, &mut mat.roughness_map, state);

    ui.add_space(4.0);
    if ui.add(Slider::new(&mut mat.metallic_factor, 0.0..=1.0).text("Metallic")).changed() {
        mat.bump_revision();
    }
    tex_slot_row(ui, "Metallic Map", mat.metallic_map.is_some(), mat.id, 2, &mut mat.metallic_map, state);

    ui.add_space(4.0);
    if ui.add(Slider::new(&mut mat.normal_strength, 0.0..=2.0).text("Normal Str")).changed() {
        mat.bump_revision();
    }
    tex_slot_row(ui, "Normal Map", mat.normal_map.is_some(), mat.id, 3, &mut mat.normal_map, state);

    ui.separator();
    ui.label(RichText::new("UV Tiling").strong());
    ui.horizontal(|ui| {
        ui.label("Scale");
        ui.add(egui::DragValue::new(&mut mat.uv_scale[0]).speed(0.05).range(0.01..=50.0).prefix("U:"));
        ui.add(egui::DragValue::new(&mut mat.uv_scale[1]).speed(0.05).range(0.01..=50.0).prefix("V:"));
    });
    ui.horizontal(|ui| {
        ui.label("Offset");
        ui.add(egui::DragValue::new(&mut mat.uv_offset[0]).speed(0.02).prefix("U:"));
        ui.add(egui::DragValue::new(&mut mat.uv_offset[1]).speed(0.02).prefix("V:"));
    });
}

fn tex_slot_row(
    ui: &mut Ui,
    label: &str,
    has_tex: bool,
    mat_id: u32,
    slot_idx: u8,
    slot: &mut Option<rf3d_core::TextureId>,
    state: &mut UiState,
) {
    ui.horizontal(|ui| {
        let status = if has_tex { "Loaded" } else { "None" };
        ui.label(RichText::new(format!("{label}: {status}")).small().color(Color32::from_rgb(170, 178, 192)));
        if ui.small_button("Pick").clicked() {
            state.file_dialog = Some(FileDialogKind::LoadTexture { material_id: mat_id, slot_idx });
        }
        if has_tex && ui.small_button("Clear").clicked() {
            *slot = None;
        }
    });
}

fn draw_uv_tab(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    let Some(sel_id) = scene.selected_node else {
        ui.label("Select a mesh part to edit UVs.");
        return;
    };
    let (has_valid, has_overlap, has_backup, vert_cnt, tri_cnt) = {
        let Some(m) = scene.nodes.get(&sel_id.0).and_then(|n| n.mesh.as_ref()) else {
            ui.label("Selected node has no mesh.");
            return;
        };
        (m.has_valid_uvs, m.has_overlapping_uvs, m.uv_backup.is_some(), m.vertex_count(), m.triangle_count())
    };

    let (badge, col) = if !has_valid {
        ("UVs Missing / Broken", Color32::from_rgb(248, 113, 113))
    } else if has_overlap {
        ("Overlapping UVs Detected", Color32::from_rgb(251, 191, 36))
    } else {
        ("UVs Valid (Non-overlapping)", Color32::from_rgb(74, 222, 128))
    };
    ui.label(RichText::new(badge).strong().color(col));
    ui.label(RichText::new(format!("{vert_cnt} verts | {tri_cnt} tris")).small());
    ui.separator();

    ui.label(RichText::new("xatlas-rs Auto Unwrap & Pack").strong());
    ui.add(Slider::new(&mut state.unwrap_cfg.padding, 0..=16).text("Padding px"));
    egui::ComboBox::from_id_salt("uv_res_cb")
        .selected_text(format!("Atlas: {}px", state.unwrap_cfg.resolution))
        .show_ui(ui, |ui| {
            for r in [512u32, 1024, 2048, 4096] {
                if ui.selectable_label(state.unwrap_cfg.resolution == r, format!("{r} x {r}")).clicked() {
                    state.unwrap_cfg.resolution = r;
                }
            }
        });
    ui.checkbox(&mut state.unwrap_cfg.respect_face_groups, "Respect Face Groups");
    ui.checkbox(&mut state.unwrap_cfg.rotate_charts, "Rotate Charts to Pack");

    ui.add_space(4.0);
    if ui.button(RichText::new("Auto Unwrap & Pack").strong()).clicked() {
        state.pending_events.push(UiAction::RunAutoUnwrap(sel_id));
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled(has_backup, egui::Button::new("Restore Original UVs"))
            .clicked()
        {
            state.pending_events.push(UiAction::RestoreOriginalUvs(sel_id));
        }
        if ui.button("Repack Islands").clicked() {
            state.pending_events.push(UiAction::RepackUvs(sel_id));
        }
    });

    ui.separator();
    ui.checkbox(&mut state.uv_split_open, "2D UV Split View");
    if !state.selected_uv_islands.is_empty() {
        ui.label(format!("{} UV island(s) selected", state.selected_uv_islands.len()));
        ui.add(Slider::new(&mut state.uv_drag_rotate_deg, -180.0..=180.0).text("Rot deg"));
        ui.add(Slider::new(&mut state.uv_drag_scale, 0.25..=2.5).text("Scale"));
        if ui.button("Apply Island Transform").clicked() {
            state.pending_events.push(UiAction::TransformUvIslands {
                translate: [0.0, 0.0],
                rotate_deg: state.uv_drag_rotate_deg,
                scale: state.uv_drag_scale,
            });
            state.uv_drag_rotate_deg = 0.0;
            state.uv_drag_scale = 1.0;
        }
    } else {
        ui.label(RichText::new("Open 2D UV Split View and tap islands with S Pen to Move/Rotate/Scale.").small());
    }
}

fn draw_faces_tab(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    let Some(sel_id) = scene.selected_node else {
        ui.label("Select a mesh part to manage faces & groups.");
        return;
    };
    let (sel_count, groups, mat_names) = {
        let Some(node) = scene.nodes.get(&sel_id.0) else { return };
        let Some(mesh) = node.mesh.as_ref() else {
            ui.label("Selected node has no mesh.");
            return;
        };
        let mats: Vec<(u32, String)> = scene
            .materials
            .iter()
            .map(|(&k, m)| (k, m.name.clone()))
            .collect();
        (node.selected_faces.len(), mesh.groups.clone(), mats)
    };

    ui.label(RichText::new(format!("Selected Faces: {sel_count}")).strong());
    ui.horizontal_wrapped(|ui| {
        for (m, lbl) in [
            (FaceSelectMode::Single, "Single"),
            (FaceSelectMode::Brush, "Brush"),
            (FaceSelectMode::Linked, "Linked"),
        ] {
            if ui.selectable_label(state.face_select_mode == m, lbl).clicked() {
                state.face_select_mode = m;
                state.tool = ActiveTool::FaceSelect;
            }
        }
    });
    if state.face_select_mode == FaceSelectMode::Brush {
        ui.add(Slider::new(&mut state.face_brush_radius_px, 8.0..=90.0).text("Brush px"));
    } else if state.face_select_mode == FaceSelectMode::Linked {
        ui.add(Slider::new(&mut state.face_linked_angle_deg, 5.0..=90.0).text("Angle deg"));
    }
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("All").clicked() {
            state.pending_events.push(UiAction::SelectAllFaces(sel_id));
        }
        if ui.small_button("Invert").clicked() {
            state.pending_events.push(UiAction::InvertFaces(sel_id));
        }
        if ui.small_button("Grow").clicked() {
            state.pending_events.push(UiAction::GrowFaces(sel_id));
        }
        if ui.small_button("Shrink").clicked() {
            state.pending_events.push(UiAction::ShrinkFaces(sel_id));
        }
        if ui.small_button("Clear").clicked() {
            state.pending_events.push(UiAction::ClearFaces(sel_id));
        }
    });

    ui.separator();
    ui.label(RichText::new("Face / Material Groups").strong());
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut state.new_group_name).desired_width(110.0));
        if ui.button("Create").clicked() {
            state.pending_events.push(UiAction::CreateFaceGroupFromSelection(
                sel_id,
                state.new_group_name.clone(),
                scene.selected_material_id,
            ));
        }
    });
    for g in groups {
        let mname = mat_names
            .iter()
            .find(|(k, _)| *k == g.material_id)
            .map(|(_, s)| s.as_str())
            .unwrap_or("Default");
        ui.horizontal(|ui| {
            ui.label(format!("{} -> {mname}", g.name));
            if ui.small_button("Sel").clicked() {
                state.pending_events.push(UiAction::SelectGroupFaces(sel_id, g.id));
            }
            if ui.small_button("Assign").clicked() {
                state.pending_events.push(UiAction::AssignFacesToGroup(sel_id, g.id));
            }
        });
    }

    ui.separator();
    ui.label(RichText::new("Merge Materials into 1 Atlas").strong());
    ui.checkbox(&mut state.atlas_all_visible, "All Visible Parts");
    egui::ComboBox::from_id_salt("atlas_res_cb")
        .selected_text(format!("{} x {}", state.atlas_size, state.atlas_size))
        .show_ui(ui, |ui| {
            for s in [512u32, 1024, 2048] {
                if ui.selectable_label(state.atlas_size == s, format!("{s} x {s}")).clicked() {
                    state.atlas_size = s;
                }
            }
        });
    ui.add(Slider::new(&mut state.atlas_padding, 2..=12).text("Padding px"));
    if ui.button(RichText::new("Bake Unified Texture Atlas").strong()).clicked() {
        state.pending_events.push(UiAction::BakeAtlas);
    }
}

fn draw_paint_tab(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    ui.label(RichText::new("S Pen Direct Paint").strong());
    ui.horizontal_wrapped(|ui| {
        for (t, lbl) in [
            (BrushTool::Brush, "Brush"),
            (BrushTool::Eraser, "Eraser"),
            (BrushTool::Eyedropper, "Picker"),
        ] {
            if ui.selectable_label(state.brush.tool == t, lbl).clicked() {
                state.brush.tool = t;
                state.tool = ActiveTool::Paint;
            }
        }
    });

    ui.horizontal_wrapped(|ui| {
        for ch in [PaintChannel::Albedo, PaintChannel::Roughness, PaintChannel::Metallic] {
            if ui.selectable_label(state.brush.channel == ch, ch.label()).clicked() {
                state.brush.channel = ch;
            }
        }
    });

    if state.brush.channel == PaintChannel::Albedo {
        ui.horizontal(|ui| {
            ui.label("Color");
            ui.color_edit_button_rgb(&mut state.brush.color);
        });
    } else {
        ui.add(Slider::new(&mut state.brush.scalar_value, 0.0..=1.0).text("Value"));
    }

    ui.add(Slider::new(&mut state.brush.radius_px, 2.0..=96.0).text("Size px"));
    ui.add(Slider::new(&mut state.brush.opacity, 0.05..=1.0).text("Opacity"));
    ui.add(Slider::new(&mut state.brush.hardness, 0.0..=0.98).text("Hardness"));
    ui.add(Slider::new(&mut state.brush.seam_bleed_px, 0..=10).text("Seam Bleed"));
    ui.checkbox(&mut state.brush.pressure_size, "S Pen Pressure -> Size");
    ui.checkbox(&mut state.brush.pressure_opacity, "S Pen Pressure -> Opacity");

    ui.separator();
    ui.label(RichText::new("Paint Layers & Masks").strong());
    let Some(mat) = scene.materials.get_mut(&scene.selected_material_id) else { return };
    ui.horizontal(|ui| {
        if ui.button("+ Layer").clicked() {
            let n = mat.paint_layers.len() + 1;
            let lid = mat.add_paint_layer(format!("{} {n}", state.brush.channel.label()), state.brush.channel, false);
            state.active_paint_layer_id = Some(lid);
        }
        if ui.button("+ Mask").clicked() {
            let n = mat.paint_layers.len() + 1;
            let lid = mat.add_paint_layer(format!("Mask {n}"), state.brush.channel, true);
            state.active_paint_layer_id = Some(lid);
        }
    });

    let mut remove_idx = None;
    let mut dirty_channels = Vec::new();
    for (idx, layer) in mat.paint_layers.iter_mut().enumerate().rev() {
        let is_active = state.active_paint_layer_id == Some(layer.id);
        super::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.checkbox(&mut layer.visible, "").changed() {
                    dirty_channels.push(layer.channel);
                }
                let kind = if layer.is_mask { "Mask" } else { "Layer" };
                let kind_col = if layer.is_mask { super::ACCENT_AMBER } else { super::ACCENT_BLUE };
                ui.label(RichText::new(kind).size(11.0).strong().color(kind_col));
                if ui.selectable_label(is_active, &layer.name).clicked() {
                    state.active_paint_layer_id = Some(layer.id);
                    state.brush.channel = layer.channel;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(RichText::new("Del").color(super::ACCENT_RED)).clicked() {
                        remove_idx = Some(idx);
                        dirty_channels.push(layer.channel);
                    }
                });
            });
            if ui.add(Slider::new(&mut layer.opacity, 0.0..=1.0).text("Opacity")).changed() {
                dirty_channels.push(layer.channel);
            }
        });
    }
    if let Some(i) = remove_idx {
        mat.paint_layers.remove(i);
    }
    for ch in dirty_channels {
        mat.composite_channel(ch, &mut scene.textures, None);
    }
}
