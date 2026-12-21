use egui::{Color32, RichText, ScrollArea, Ui};
use rf3d_core::{NodeId, Scene};

use super::{FileDialogKind, UiAction, UiState};

pub fn draw_outliner(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Outliner").strong().size(15.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("+ Import").clicked() {
                state.file_dialog = Some(FileDialogKind::ImportModels);
            }
        });
    });
    ui.separator();

    let ordered = scene.ordered_node_ids();
    let all_ids: Vec<(NodeId, String)> = ordered
        .iter()
        .filter_map(|(id, _)| scene.nodes.get(&id.0).map(|n| (*id, n.name.clone())))
        .collect();

    ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        for (nid, depth) in ordered {
            let Some(node) = scene.nodes.get(&nid.0) else { continue };
            let is_sel = scene.selected_node == Some(nid);
            let visible = node.visible;
            let name = node.name.clone();
            let has_mesh = node.mesh.is_some();
            let tris = node.mesh.as_ref().map(|m| m.triangle_count()).unwrap_or(0);
            let parent = node.parent;

            ui.horizontal(|ui| {
                ui.add_space(depth as f32 * 14.0);
                let eye_txt = if visible { "O" } else { "-" };
                let eye_col = if visible {
                    Color32::from_rgb(130, 200, 140)
                } else {
                    Color32::from_rgb(110, 115, 125)
                };
                if ui
                    .small_button(RichText::new(eye_txt).color(eye_col).strong())
                    .on_hover_text("Toggle Visibility")
                    .clicked()
                {
                    state.pending_events.push(UiAction::ToggleVisibility(nid));
                }

                let is_renaming = state.rename_node.as_ref().map(|(id, _)| *id) == Some(nid);
                if is_renaming {
                    if let Some((_, ref mut buf)) = state.rename_node {
                        let resp = ui.add(egui::TextEdit::singleline(buf).desired_width(110.0));
                        if resp.lost_focus() {
                            let new_name = buf.trim().to_string();
                            if !new_name.is_empty() {
                                state.pending_events.push(UiAction::RenameNode(nid, new_name));
                            }
                            state.rename_node = None;
                        }
                    }
                } else {
                    let badge = if has_mesh { "" } else { "[G] " };
                    let resp = ui.selectable_label(is_sel, format!("{badge}{name}"));
                    if resp.clicked() {
                        scene.selected_node = Some(nid);
                        if let Some(n) = scene.nodes.get(&nid.0) {
                            if n.mesh.is_some() {
                                scene.selected_material_id = n.material_id;
                            }
                        }
                    }
                    if resp.double_clicked() {
                        state.rename_node = Some((nid, name.clone()));
                    }
                    resp.on_hover_ui(|ui| {
                        if has_mesh {
                            ui.label(format!("{tris} triangles"));
                        } else {
                            ui.label("Group / Empty node");
                        }
                    });
                }
            });

            if is_sel {
                ui.indent(nid.0, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Rename").clicked() {
                            state.rename_node = Some((nid, name.clone()));
                        }
                        if ui.small_button("Dup").clicked() {
                            state.pending_events.push(UiAction::DuplicateNode(nid));
                        }
                        if ui.small_button(RichText::new("Del").color(Color32::from_rgb(248, 113, 113))).clicked() {
                            state.pending_events.push(UiAction::DeleteNode(nid));
                        }
                    });
                    // Parent / Child selector
                    let cur_parent_label = parent
                        .and_then(|pid| scene.nodes.get(&pid.0).map(|p| p.name.as_str()))
                        .unwrap_or("None (Root)");
                    egui::ComboBox::from_id_salt(("parent_cb", nid.0))
                        .selected_text(format!("Parent: {cur_parent_label}"))
                        .width(175.0)
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(parent.is_none(), "None (Root)").clicked() {
                                state.pending_events.push(UiAction::ReparentNode(nid, None));
                            }
                            for (cand_id, cand_name) in &all_ids {
                                if *cand_id == nid || scene.is_descendant(*cand_id, nid) {
                                    continue;
                                }
                                if ui.selectable_label(parent == Some(*cand_id), cand_name).clicked() {
                                    state.pending_events.push(UiAction::ReparentNode(nid, Some(*cand_id)));
                                }
                            }
                        });
                });
            }
        }
    });

    ui.separator();
    ui.label(
        RichText::new(format!(
            "{} parts | {} tris | {:.1} MB",
            scene.nodes.len(),
            scene.total_triangles(),
            scene.total_approx_memory_mb()
        ))
        .small()
        .color(Color32::from_rgb(155, 163, 178)),
    );
}
