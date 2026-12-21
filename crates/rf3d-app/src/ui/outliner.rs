use egui::{CornerRadius, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use rf3d_core::{NodeId, Scene};

use super::{
    card_frame, draw_eye_icon, ACCENT_BLUE_SOFT, ACCENT_RED, BORDER_SUBTLE, BG_CARD,
    FileDialogKind, TEXT_MUTED, TEXT_PRIMARY, UiAction, UiState,
};

pub fn draw_outliner(ui: &mut Ui, scene: &mut Scene, state: &mut UiState) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Scene").strong().size(16.0).color(TEXT_PRIMARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let btn = egui::Button::new(RichText::new("+ Import").size(12.5).strong())
                .min_size(vec2(72.0, 28.0));
            if ui.add(btn).clicked() {
                state.file_dialog = Some(FileDialogKind::ImportModels);
            }
        });
    });
    ui.add_space(4.0);
    ui.separator();

    let ordered = scene.ordered_node_ids();
    let all_ids: Vec<(NodeId, String)> = ordered
        .iter()
        .filter_map(|(id, _)| scene.nodes.get(&id.0).map(|n| (*id, n.name.clone())))
        .collect();

    ScrollArea::vertical().auto_shrink([false, true]).max_height((ui.available_height() - 40.0).max(120.0)).show(ui, |ui| {
        for (nid, depth) in ordered {
            let Some(node) = scene.nodes.get(&nid.0) else { continue };
            let is_sel = scene.selected_node == Some(nid);
            let visible = node.visible;
            let name = node.name.clone();
            let has_mesh = node.mesh.is_some();
            let tris = node.mesh.as_ref().map(|m| m.triangle_count()).unwrap_or(0);
            let parent = node.parent;

            let row_bg = if is_sel { ACCENT_BLUE_SOFT } else { BG_CARD.gamma_multiply(0.0) };
            let row_stroke = if is_sel {
                Stroke::new(1.0_f32, egui::Color32::from_rgb(59, 130, 246))
            } else {
                Stroke::NONE
            };

            egui::Frame::new()
                .fill(row_bg)
                .stroke(row_stroke)
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        // Vector eye toggle
                        let (eye_rect, eye_resp) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::click());
                        draw_eye_icon(ui.painter(), eye_rect, visible);
                        if eye_resp.clicked() {
                            state.pending_events.push(UiAction::ToggleVisibility(nid));
                        }

                        let is_renaming = state.rename_node.as_ref().map(|(id, _)| *id) == Some(nid);
                        if is_renaming {
                            if let Some((_, ref mut buf)) = state.rename_node {
                                let resp = ui.add(egui::TextEdit::singleline(buf).desired_width(120.0));
                                if resp.lost_focus() {
                                    let new_name = buf.trim().to_string();
                                    if !new_name.is_empty() {
                                        state.pending_events.push(UiAction::RenameNode(nid, new_name));
                                    }
                                    state.rename_node = None;
                                }
                            }
                        } else {
                            let label_color = if !visible {
                                TEXT_MUTED
                            } else if is_sel {
                                egui::Color32::WHITE
                            } else {
                                TEXT_PRIMARY
                            };
                            let resp = ui.add(
                                egui::Label::new(RichText::new(&name).color(label_color).size(13.5))
                                    .sense(Sense::click())
                                    .truncate(),
                            );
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
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let tag = if has_mesh { format!("{tris}") } else { "GRP".to_string() };
                                ui.label(RichText::new(tag).size(10.5).color(TEXT_MUTED));
                            });
                        }
                    });
                });

            if is_sel {
                ui.add_space(2.0);
                card_frame().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Rename").clicked() {
                            state.rename_node = Some((nid, name.clone()));
                        }
                        if ui.small_button("Dup").clicked() {
                            state.pending_events.push(UiAction::DuplicateNode(nid));
                        }
                        if ui.small_button(RichText::new("Delete").color(ACCENT_RED)).clicked() {
                            state.pending_events.push(UiAction::DeleteNode(nid));
                        }
                    });
                    let cur_parent_label = parent
                        .and_then(|pid| scene.nodes.get(&pid.0).map(|p| p.name.as_str()))
                        .unwrap_or("Root");
                    egui::ComboBox::from_id_salt(("parent_cb", nid.0))
                        .selected_text(format!("Parent: {cur_parent_label}"))
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(parent.is_none(), "Root (No Parent)").clicked() {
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
                ui.add_space(4.0);
            }
        }
    });

    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} objects  •  {} tris  •  {:.1} MB",
                        scene.nodes.len(),
                        scene.total_triangles(),
                        scene.total_approx_memory_mb()
                    ))
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
            });
    });
}
