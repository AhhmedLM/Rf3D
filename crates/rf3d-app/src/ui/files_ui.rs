use std::fs;

use egui::{Color32, RichText, ScrollArea};
use rf3d_core::{AxisPreset, ExportFormat, ExportOptions};

use crate::platform;

use super::{FileDialogKind, UiAction, UiState};

pub fn draw_file_dialog(ctx: &egui::Context, state: &mut UiState) {
    let Some(kind) = state.file_dialog.clone() else { return };

    let title = match kind {
        FileDialogKind::OpenProject => "Open .rf3d Project",
        FileDialogKind::SaveProject => "Save .rf3d Project",
        FileDialogKind::ImportModels => "Import 3D Assets (.glb / .gltf / .obj)",
        FileDialogKind::LoadTexture { .. } => "Select PBR Texture (.png / .jpg / .tga / .webp)",
        FileDialogKind::ExportScene => "Export 3D Scene",
    };

    let mut close = false;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(true)
        .default_width(600.0)
        .show(ctx, |ui| {
            // Storage permission & SAF bar
            let all_files = platform::has_all_files_access();
            ui.horizontal_wrapped(|ui| {
                if !all_files {
                    if ui.button(RichText::new("Grant All Files Access").color(Color32::from_rgb(251, 191, 36))).clicked() {
                        state.pending_events.push(UiAction::RequestAllFilesAccess);
                    }
                } else {
                    ui.label(RichText::new("External Storage Ready").small().color(Color32::from_rgb(74, 222, 128)));
                }
                if ui.button("System Picker (SAF)").clicked() {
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
            });
            ui.separator();

            // Export Options panel when exporting
            if matches!(kind, FileDialogKind::ExportScene) {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Format:");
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
                    if ui.button("Unity-Ready Preset").clicked() {
                        state.export_opts = ExportOptions::unity_preset(state.export_opts.format);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Axis:");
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
                ui.separator();
            }

            // Directory path bar
            ui.horizontal(|ui| {
                if ui.button("Up").clicked() {
                    if let Some(p) = state.browser_dir.parent() {
                        state.browser_dir = p.to_path_buf();
                    }
                }
                ui.label(RichText::new(state.browser_dir.display().to_string()).monospace().small());
            });

            // Directory listing
            let entries = fs::read_dir(&state.browser_dir)
                .map(|rd| {
                    let mut v: Vec<_> = rd.flatten().collect();
                    v.sort_by_key(|e| (!e.path().is_dir(), e.file_name()));
                    v
                })
                .unwrap_or_default();

            ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                for entry in entries {
                    let p = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if p.is_dir() {
                        if ui.button(format!("[DIR] {name}")).clicked() {
                            state.browser_dir = p;
                        }
                    } else {
                        let ext = p
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .unwrap_or_default();
                        let allowed = match kind {
                            FileDialogKind::OpenProject | FileDialogKind::SaveProject => ext == "rf3d",
                            FileDialogKind::ImportModels => matches!(ext.as_str(), "glb" | "gltf" | "obj"),
                            FileDialogKind::LoadTexture { .. } => {
                                matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "tga" | "webp" | "bmp")
                            }
                            FileDialogKind::ExportScene => matches!(ext.as_str(), "glb" | "gltf" | "obj"),
                        };
                        if allowed && ui.selectable_label(state.browser_filename == name, &name).clicked() {
                            state.browser_filename = name;
                            match &kind {
                                FileDialogKind::ImportModels => {
                                    state.pending_events.push(UiAction::ImportModels(vec![p]));
                                    close = true;
                                }
                                FileDialogKind::OpenProject => {
                                    state.pending_events.push(UiAction::OpenProject(p));
                                    close = true;
                                }
                                FileDialogKind::LoadTexture { material_id, slot_idx } => {
                                    state.pending_events.push(UiAction::LoadTexture {
                                        material_id: *material_id,
                                        slot_idx: *slot_idx,
                                        path: p,
                                    });
                                    close = true;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            });

            if matches!(kind, FileDialogKind::SaveProject | FileDialogKind::ExportScene) {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Filename:");
                    ui.text_edit_singleline(&mut state.browser_filename);
                    let action_lbl = if matches!(kind, FileDialogKind::SaveProject) { "Save" } else { "Export" };
                    if ui.button(RichText::new(action_lbl).strong()).clicked() {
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
