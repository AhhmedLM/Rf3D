use egui::{Color32, ColorImage, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui, Vec2};
use rf3d_core::{detect_uv_islands, pick_uv_island, PaintChannel, PaintEngine, Scene};

use super::{ActiveTool, UiAction, UiState};

pub struct UvViewState {
    cached_tex: Option<(u32, u64, TextureHandle)>,
    dragging_island: bool,
    last_uv: Option<[f32; 2]>,
}

impl Default for UvViewState {
    fn default() -> Self {
        Self {
            cached_tex: None,
            dragging_island: false,
            last_uv: None,
        }
    }
}

impl UvViewState {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        scene: &mut Scene,
        state: &mut UiState,
        paint: &mut PaintEngine,
        history: &mut rf3d_core::HistoryManager,
    ) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("2D UV Editor / Paint").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    state.uv_split_open = false;
                }
            });
        });

        let avail = ui.available_size();
        let side = avail.x.min(avail.y).max(160.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_rgb(20, 22, 28));

        // Display active material texture behind UV wireframe.
        let mat_id = scene.selected_material_id;
        let active_tex_id = scene
            .materials
            .get(&mat_id)
            .and_then(|m| m.active_texture_id(state.brush.channel).or(m.albedo_map));
        if let Some(tid) = active_tex_id {
            if let Some(tex) = scene.textures.get(tid) {
                let need_upload = self
                    .cached_tex
                    .as_ref()
                    .map(|(id, rev, _)| *id != tid.0 || *rev != tex.revision)
                    .unwrap_or(true);
                if need_upload {
                    let img = ColorImage::from_rgba_unmultiplied(
                        [tex.width as usize, tex.height as usize],
                        &tex.pixels,
                    );
                    let handle = ui.ctx().load_texture("rf3d_uv_bg", img, TextureOptions::LINEAR);
                    self.cached_tex = Some((tid.0, tex.revision, handle));
                }
                if let Some((_, _, ref handle)) = self.cached_tex {
                    painter.image(
                        handle.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
        } else {
            // Subtle UV grid when no texture loaded.
            for i in 0..=8 {
                let t = i as f32 / 8.0;
                let x = rect.left() + t * rect.width();
                let y = rect.top() + t * rect.height();
                let col = Color32::from_rgb(44, 48, 58);
                painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0_f32, col));
                painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0_f32, col));
            }
        }

        // Draw UV triangles & highlight selected islands.
        let sel_node_id = scene.selected_node;
        let islands = sel_node_id
            .and_then(|id| scene.nodes.get(&id.0))
            .and_then(|n| n.mesh.as_ref())
            .map(|m| detect_uv_islands(m))
            .unwrap_or_default();

        if let Some(nid) = sel_node_id {
            if let Some(mesh) = scene.nodes.get(&nid.0).and_then(|n| n.mesh.as_ref()) {
                let to_pt = |uv: [f32; 2]| -> Pos2 {
                    Pos2::new(rect.left() + uv[0] * rect.width(), rect.top() + uv[1] * rect.height())
                };
                for (ii, isl) in islands.iter().enumerate() {
                    let is_sel = state.selected_uv_islands.contains(&ii);
                    let stroke_col = if is_sel {
                        Color32::from_rgb(251, 191, 36)
                    } else {
                        Color32::from_rgba_unmultiplied(160, 195, 255, 165)
                    };
                    let stroke = Stroke::new(if is_sel { 1.4_f32 } else { 0.8_f32 }, stroke_col);
                    for &t in &isl.triangles {
                        let b = t as usize * 3;
                        let p0 = to_pt(mesh.vertices[mesh.indices[b] as usize].uv);
                        let p1 = to_pt(mesh.vertices[mesh.indices[b + 1] as usize].uv);
                        let p2 = to_pt(mesh.vertices[mesh.indices[b + 2] as usize].uv);
                        painter.line_segment([p0, p1], stroke);
                        painter.line_segment([p1, p2], stroke);
                        painter.line_segment([p2, p0], stroke);
                    }
                }
            }
        }

        // Pointer interaction inside 2D UV Canvas
        if let Some(pos) = resp.interact_pointer_pos() {
            let u = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            let uv = glam::Vec2::new(u, v);

            if state.tool == ActiveTool::Paint {
                if resp.drag_started() || resp.clicked() {
                    paint.begin_stroke(
                        scene,
                        mat_id,
                        state.active_paint_layer_id,
                        &state.brush,
                        glam::Vec2::new(pos.x, pos.y),
                        false,
                    );
                    if state.brush.tool == rf3d_core::BrushTool::Eyedropper {
                        if let Some(col) = PaintEngine::pick_at_uv(scene, mat_id, state.brush.channel, uv) {
                            if state.brush.channel == PaintChannel::Albedo {
                                state.brush.color = col;
                            } else {
                                state.brush.scalar_value = col[0];
                            }
                        }
                    } else {
                        paint.stroke_2d_uv(scene, sel_node_id, uv, 1.0, &state.brush);
                    }
                } else if resp.dragged() && paint.is_stroking() {
                    paint.stroke_2d_uv(scene, sel_node_id, uv, 1.0, &state.brush);
                }
            } else {
                // Island selection & 2D Move drag
                if resp.clicked() || resp.drag_started() {
                    if let Some(nid) = sel_node_id {
                        if let Some(mesh) = scene.nodes.get(&nid.0).and_then(|n| n.mesh.as_ref()) {
                            if let Some(picked) = pick_uv_island(mesh, &islands, uv) {
                                state.selected_uv_islands.clear();
                                state.selected_uv_islands.insert(picked);
                                self.dragging_island = true;
                                self.last_uv = Some([u, v]);
                            } else {
                                state.selected_uv_islands.clear();
                                self.dragging_island = false;
                            }
                        }
                    }
                } else if resp.dragged() && self.dragging_island {
                    if let Some([lu, lv]) = self.last_uv {
                        let du = u - lu;
                        let dv = v - lv;
                        if du.abs() > 0.0005 || dv.abs() > 0.0005 {
                            state.pending_events.push(UiAction::TransformUvIslands {
                                translate: [du, dv],
                                rotate_deg: 0.0,
                                scale: 1.0,
                            });
                            self.last_uv = Some([u, v]);
                        }
                    }
                }
            }
        }

        if resp.drag_stopped() {
            self.dragging_island = false;
            self.last_uv = None;
            if paint.is_stroking() {
                if let Some(delta) = paint.end_stroke(scene, state.brush.seam_bleed_px) {
                    history.push(rf3d_core::UndoCommand::PaintDelta(delta));
                }
            }
        }
        painter.rect_stroke(rect, 4.0, Stroke::new(1.0_f32, Color32::from_rgb(70, 78, 95)), egui::StrokeKind::Inside);
    }
}
