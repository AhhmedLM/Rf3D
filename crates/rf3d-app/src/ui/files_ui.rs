use std::fs;
use std::path::PathBuf;

use egui::{CornerRadius, RichText, ScrollArea, Sense, Stroke, vec2};
use rf3d_core::{AxisPreset, ExportFormat, ExportOptions};

use super::{
    card_frame, draw_file_icon, draw_folder_icon, ACCENT_AMBER, ACCENT_BLUE, ACCENT_GREEN,
    BG_CARD, BORDER_SUBTLE, DirEntryItem, FileDialogKind, TEXT_MUTED, TEXT_PRIMARY, UiAction,
    UiState,
};

pub fn draw_file_dialog(ctx: &egui::Context, state: &mut UiState) {
    let Some(kind) = state.file_dialog.clone() else { return };

    let title = match kind {
        FileDialogKind::OpenProject => "Open Project (.rf3d)",
        FileDialogKind::SaveProject => "Save Project (.rf3d)",
        FileDialogKind::ImportModels => "Import 3D Assets",
        FileDialogKind::LoadTexture { .. } => "Select PBR Texture",
        FileDialogKind::ExportScene => "Export 3D Scene",
    };

    // Refresh directory cache ONLY when the folder changed.
    if state.cached_dir_path.as_deref() != Some(state.browser_dir.as_path()) {
        let mut items = Vec::new();
        if let Ok(rd) = fs::read_dir(&state.browser_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                let is_dir = p.is_dir();
                let name = entry.file_name().to_string_lossy().to_string();
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                items.push(DirEntryItem {
                    path: p,
                    name,
                    is_dir,
                    ext,
                });
            }
        }
        items.sort_by_key(|e| (!e.is_dir, e.name.to_ascii_lowercase()));
        state.cached_dir_entries = items;
        state.cached_dir_path = Some(state.browser_dir.clone());
    }

    let mut close = false;
    egui::Window::new(RichText::new(title).strong().size(16.0))
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(640.0)
        .show(ctx, |ui| {
            // Prominent SAF System Picker + All Files Access status bar
            card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let saf_btn = egui::Button::new(
                        RichText::new("Browse with Android Picker (SAF)")
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(ACCENT_BLUE)
                    .min_size(vec2(220.0, 38.0));
                    if ui.add(saf_btn).clicked() {
                        match &kind {
                            FileDialogKind::ImportModels => state.pending_events.push(UiAction::LaunchSafOpen {
                                tag: "import".into(),
                                multi: true,
                            }),
                            FileDialogKind::OpenProject => state.pending_events.push(UiAction::LaunchSafOpen {
                                tag: "open_project".into(),
                                multi: false,
                            }),
                            FileDialogKind::LoadTexture { material_id, slot_idx } => {
                                state.pending_events.push(UiAction::LaunchSafOpen {
                                    tag: format!("tex:{material_id}:{slot_idx}"),
                                    multi: false,
                                })
                            }
                            FileDialogKind::SaveProject => state.pending_events.push(UiAction::LaunchSafCreate {
                                tag: "save_project".into(),
                                name: state.browser_filename.clone(),
                                mime: "application/octet-stream".into(),
                            }),
                            FileDialogKind::ExportScene => state.pending_events.push(UiAction::LaunchSafCreate {
                                tag: "export".into(),
                                name: state.browser_filename.clone(),
                                mime: "model/gltf-binary".into(),
                            }),
                        }
                    }

                    if !state.has_all_files {
                        if ui
                            .add(egui::Button::new(RichText::new("Grant All Files Access").color(ACCENT_AMBER)).min_size(vec2(170.0, 38.0)))
                            .clicked()
                        {
                            state.pending_events.push(UiAction::RequestAllFilesAccess);
                        }
                    } else {
                        ui.label(RichText::new("External Storage Ready").color(ACCENT_GREEN).strong());
                    }
                });
            });
            ui.add_space(4.0);

            // Export Options Card
            if matches!(kind, FileDialogKind::ExportScene) {
                card_frame().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Format:").color(TEXT_MUTED));
                        for (f, lbl) in [
                            (ExportFormat::Glb, ".glb"),
                            (ExportFormat::GltfSeparate, ".gltf + .bin"),
                            (ExportFormat::ObjMtl, ".obj + .mtl"),
                        ] {
                            if ui.selectable_label(state.export_opts.format == f, lbl).clicked() {
                                state.export_opts.format = f;
                                let ext = match f {
                                    ExportFormat::Glb => "glb",
                                    ExportFormat::GltfSeparate => "gltf",
                                    ExportFormat::ObjMtl => "obj",
                                };
                                state.browser_filename = format!("rf3d_export.{ext}");
                            }
                        }
                        if ui.button(RichText::new("Unity-Ready Preset").color(ACCENT_AMBER)).clicked() {
                            state.export_opts = ExportOptions::unity_preset(state.export_opts.format);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Axis:").color(TEXT_MUTED));
                        for (a, lbl) in [
                            (AxisPreset::GltfYUp, "glTF Y-Up"),
                            (AxisPreset::UnityYUp, "Unity Y-Up"),
                            (AxisPreset::BlenderZUp, "Blender Z-Up"),
                        ] {
                            if ui.selectable_label(state.export_opts.axis == a, lbl).clicked() {
                                state.export_opts.axis = a;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::Slider::new(&mut state.export_opts.scale, 0.01..=10.0).text("Scale"));
                        ui.checkbox(&mut state.export_opts.merge_parts, "Merge Parts");
                        ui.checkbox(&mut state.export_opts.embed_textures, "Embed Textures");
                    });
                });
                ui.add_space(4.0);
            }

            // Quick storage shortcuts + path bar
            ui.horizontal_wrapped(|ui| {
                if ui.button("Up").clicked() {
                    if let Some(p) = state.browser_dir.parent() {
                        state.browser_dir = p.to_path_buf();
                        state.invalidate_dir_cache();
                    }
                }
                if ui.button("Refresh").clicked() {
                    state.invalidate_dir_cache();
                }
                #[cfg(target_os = "android")]
                for (label, path) in [
                    ("Internal", "/storage/emulated/0"),
                    ("Download", "/storage/emulated/0/Download"),
                    ("Documents", "/storage/emulated/0/Documents"),
                ] {
                    let pb = PathBuf::from(path);
                    if pb.exists() && ui.small_button(label).clicked() {
                        state.browser_dir = pb;
                        state.invalidate_dir_cache();
                    }
                }
                let _ = PathBuf::new();
            });
            ui.label(RichText::new(state.browser_dir.display().to_string()).monospace().size(11.5).color(TEXT_MUTED));

            // Directory entries inside styled list container
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    let entries = state.cached_dir_entries.clone();
                    let mut shown = 0usize;
                    ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for item in entries {
                            let allowed = item.is_dir
                                || match kind {
                                    FileDialogKind::OpenProject | FileDialogKind::SaveProject => item.ext == "rf3d",
                                    FileDialogKind::ImportModels => {
                                        matches!(item.ext.as_str(), "glb" | "gltf" | "obj")
                                    }
                                    FileDialogKind::LoadTexture { .. } => {
                                        matches!(item.ext.as_str(), "png" | "jpg" | "jpeg" | "tga" | "webp" | "bmp")
                                    }
                                    FileDialogKind::ExportScene => {
                                        matches!(item.ext.as_str(), "glb" | "gltf" | "obj")
                                    }
                                };
                            if !allowed {
                                continue;
                            }
                            shown += 1;
                            let is_sel = !item.is_dir && state.browser_filename == item.name;
                            let resp = ui
                                .horizontal(|ui| {
                                    let (irec, _) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::hover());
                                    if item.is_dir {
                                        draw_folder_icon(ui.painter(), irec, ACCENT_AMBER);
                                    } else {
                                        draw_file_icon(ui.painter(), irec, egui::Color32::from_rgb(96, 165, 250));
                                    }
                                    let lbl = ui.selectable_label(
                                        is_sel,
                                        RichText::new(&item.name).color(TEXT_PRIMARY).size(13.5),
                                    );
                                    lbl
                                })
                                .inner;
                            if resp.clicked() {
                                if item.is_dir {
                                    state.browser_dir = item.path;
                                    state.invalidate_dir_cache();
                                    break;
                                } else {
                                    state.browser_filename = item.name;
                                    match &kind {
                                        FileDialogKind::ImportModels => {
                                            state.pending_events.push(UiAction::ImportModels(vec![item.path]));
                                            close = true;
                                        }
                                        FileDialogKind::OpenProject => {
                                            state.pending_events.push(UiAction::OpenProject(item.path));
                                            close = true;
                                        }
                                        FileDialogKind::LoadTexture { material_id, slot_idx } => {
                                            state.pending_events.push(UiAction::LoadTexture {
                                                material_id: *material_id,
                                                slot_idx: *slot_idx,
                                                path: item.path,
                                            });
                                            close = true;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        if shown == 0 {
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("No matching files in this folder. Tap 'Browse with Android Picker (SAF)' above or grant All Files Access.")
                                    .color(TEXT_MUTED)
                                    .size(12.5),
                            );
                            ui.add_space(12.0);
                        }
                    });
                });

            if matches!(kind, FileDialogKind::SaveProject | FileDialogKind::ExportScene) {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Filename:");
                    ui.add(egui::TextEdit::singleline(&mut state.browser_filename).desired_width(260.0));
                    let action_lbl = if matches!(kind, FileDialogKind::SaveProject) { "Save" } else { "Export" };
                    if ui
                        .add(egui::Button::new(RichText::new(action_lbl).strong()).fill(ACCENT_BLUE).min_size(vec2(96.0, 36.0)))
                        .clicked()
                    {
                        let out_path = state.browser_dir.join(state.browser_filename.trim());
                        match kind {
                            FileDialogKind::SaveProject => state.pending_events.push(UiAction::SaveProject(out_path)),
                            FileDialogKind::ExportScene => {
                                state.pending_events.push(UiAction::ExportScene(out_path, state.export_opts.clone()))
                            }
                            _ => {}
                        }
                        close = true;
                    }
                });
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        });

    if close {
        state.file_dialog = None;
    }
}
