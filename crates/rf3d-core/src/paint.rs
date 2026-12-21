use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::material::{dilate_uv_seams, PaintChannel, TextureData, UvCoverageMask};
use crate::scene::{NodeId, Scene};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrushTool {
    Brush,
    Eraser,
    Eyedropper,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BrushSettings {
    pub tool: BrushTool,
    pub channel: PaintChannel,
    /// Linear-ish sRGB color `[r, g, b]` in `0..=1` for Albedo painting.
    pub color: [f32; 3],
    /// Scalar brush value `0..=1` for Roughness / Metallic painting.
    pub scalar_value: f32,
    pub radius_px: f32,
    pub opacity: f32,
    pub hardness: f32,
    pub spacing: f32,
    pub pressure_size: bool,
    pub pressure_opacity: bool,
    pub seam_bleed_px: u32,
}

impl Default for BrushSettings {
    fn default() -> Self {
        Self {
            tool: BrushTool::Brush,
            channel: PaintChannel::Albedo,
            color: [0.92, 0.36, 0.18],
            scalar_value: 0.35,
            radius_px: 18.0,
            opacity: 0.9,
            hardness: 0.65,
            spacing: 0.25,
            pressure_size: true,
            pressure_opacity: true,
            seam_bleed_px: 5,
        }
    }
}

/// Completed stroke delta pushed to `HistoryManager` (stores only the modified rectangle!).
#[derive(Clone, Debug)]
pub struct PaintStrokeDelta {
    pub material_id: u32,
    pub layer_id: u32,
    pub channel: PaintChannel,
    pub rect: [u32; 4],
    pub before_rgba: Vec<u8>,
    pub after_rgba: Vec<u8>,
}

/// Stateful stroke recorder that paints directly on 3D meshes or 2D UV canvases
/// with S Pen pressure, seam bleeding, incremental compositing, and delta Undo/Redo.
pub struct PaintEngine {
    active_stroke: Option<ActiveStroke>,
    cached_mask: Option<(u32, u64, u32, UvCoverageMask)>,
}

struct ActiveStroke {
    material_id: u32,
    layer_id: u32,
    layer_idx: usize,
    channel: PaintChannel,
    last_screen: Vec2,
    last_uv: Option<Vec2>,
    initial_snapshot: Vec<u8>,
    tex_w: u32,
    tex_h: u32,
    dirty_min: [u32; 2],
    dirty_max: [u32; 2],
    modified: bool,
    is_eraser_override: bool,
}

impl Default for PaintEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PaintEngine {
    pub fn new() -> Self {
        Self {
            active_stroke: None,
            cached_mask: None,
        }
    }

    pub fn is_stroking(&self) -> bool {
        self.active_stroke.is_some()
    }

    fn ensure_mask(&mut self, scene: &Scene, node_id: NodeId, w: u32, h: u32) -> Option<UvCoverageMask> {
        let mesh = scene.nodes.get(&node_id.0)?.mesh.as_ref()?;
        if let Some((mid, rev, mw, ref m)) = self.cached_mask {
            if mid == mesh.id && rev == mesh.revision && mw == w && m.height == h {
                return Some(m.clone());
            }
        }
        let mask = UvCoverageMask::build(mesh, w, h);
        self.cached_mask = Some((mesh.id, mesh.revision, w, mask.clone()));
        Some(mask)
    }

    pub fn begin_stroke(
        &mut self,
        scene: &mut Scene,
        material_id: u32,
        active_layer_id: Option<u32>,
        brush: &BrushSettings,
        screen_pos: Vec2,
        eraser_override: bool,
    ) -> bool {
        let Some(mat) = scene.materials.get_mut(&material_id) else {
            return false;
        };
        let layer_idx = active_layer_id
            .and_then(|id| mat.paint_layers.iter().position(|l| l.id == id && l.visible))
            .unwrap_or_else(|| mat.ensure_paint_layer(brush.channel));
        let layer = &mat.paint_layers[layer_idx];
        let initial_snapshot = layer.texture.pixels.clone();
        let tex_w = layer.texture.width;
        let tex_h = layer.texture.height;
        let layer_id = layer.id;
        let channel = layer.channel;

        self.active_stroke = Some(ActiveStroke {
            material_id,
            layer_id,
            layer_idx,
            channel,
            last_screen: screen_pos,
            last_uv: None,
            initial_snapshot,
            tex_w,
            tex_h,
            dirty_min: [tex_w, tex_h],
            dirty_max: [0, 0],
            modified: false,
            is_eraser_override: eraser_override,
        });
        true
    }

    /// Stamps a 3D S Pen sample by raycasting the active node along interpolated screen steps
    /// so fast strokes and UV seam crossings stay continuous.
    pub fn stroke_3d(
        &mut self,
        scene: &mut Scene,
        node_id: NodeId,
        screen_pos: Vec2,
        vw: f32,
        vh: f32,
        pressure: f32,
        brush: &BrushSettings,
    ) {
        let Some(last_screen) = self.active_stroke.as_ref().map(|s| s.last_screen) else {
            return;
        };
        let dist = screen_pos.distance(last_screen);
        let step_px = (brush.radius_px * 0.35).clamp(2.0, 12.0);
        let steps = ((dist / step_px).ceil() as usize).clamp(1, 32);

        let Some(node) = scene.nodes.get(&node_id.0) else { return };
        let Some(mesh_arc) = node.mesh.clone() else { return };

        let mut uv_hits = Vec::new();
        for i in 0..=steps {
            let t = if steps == 0 { 1.0 } else { i as f32 / steps as f32 };
            let sp = last_screen.lerp(screen_pos, t);
            let ray = scene.camera.screen_ray(sp.x, sp.y, vw, vh);
            if let Some((tri, bary, _wp)) = scene.raycast_node(node_id, &ray) {
                let uv = mesh_arc.triangle_uv(tri as usize, bary);
                uv_hits.push(uv);
            }
        }

        if let Some(ref mut st) = self.active_stroke {
            st.last_screen = screen_pos;
        }
        if uv_hits.is_empty() {
            return;
        }

        let (tw, th) = {
            let st = self.active_stroke.as_ref().unwrap();
            (st.tex_w, st.tex_h)
        };
        let mask = self.ensure_mask(scene, node_id, tw, th);

        for uv in uv_hits {
            let mat = scene.materials.get_mut(&self.active_stroke.as_ref().unwrap().material_id);
            let Some(mat) = mat else { return };
            let st = self.active_stroke.as_mut().unwrap();
            if st.layer_idx >= mat.paint_layers.len() {
                return;
            }
            let effective_tool = if st.is_eraser_override {
                BrushTool::Eraser
            } else {
                brush.tool
            };
            let cx = (uv.x.rem_euclid(1.0)) * tw as f32;
            let cy = (uv.y.rem_euclid(1.0)) * th as f32;
            let layer = &mut mat.paint_layers[st.layer_idx];
            if let Some(rect) = stamp_dab(&mut layer.texture, cx, cy, pressure, brush, effective_tool, layer.is_mask) {
                st.dirty_min[0] = st.dirty_min[0].min(rect[0]);
                st.dirty_min[1] = st.dirty_min[1].min(rect[1]);
                st.dirty_max[0] = st.dirty_max[0].max(rect[0] + rect[2]);
                st.dirty_max[1] = st.dirty_max[1].max(rect[1] + rect[3]);
                st.modified = true;
                if let Some(ref m) = mask {
                    dilate_uv_seams(&mut layer.texture, m, rect, brush.seam_bleed_px);
                }
                let exp = [
                    rect[0].saturating_sub(brush.seam_bleed_px),
                    rect[1].saturating_sub(brush.seam_bleed_px),
                    (rect[2] + brush.seam_bleed_px * 2).min(tw),
                    (rect[3] + brush.seam_bleed_px * 2).min(th),
                ];
                mat.composite_channel(st.channel, &mut scene.textures, Some(exp));
            }
        }
    }

    /// Stamps directly in 2D UV coordinates `[0, 1]^2` for the 2D UV Split View canvas.
    pub fn stroke_2d_uv(
        &mut self,
        scene: &mut Scene,
        node_id: Option<NodeId>,
        uv_pos: Vec2,
        pressure: f32,
        brush: &BrushSettings,
    ) {
        let Some((tw, th, last_uv)) = self.active_stroke.as_ref().map(|s| (s.tex_w, s.tex_h, s.last_uv)) else {
            return;
        };
        let mask = node_id.and_then(|nid| self.ensure_mask(scene, nid, tw, th));

        let start = last_uv.unwrap_or(uv_pos);
        let dist_px = (uv_pos - start).length() * tw.max(th) as f32;
        let step_px = (brush.radius_px * brush.spacing.max(0.1)).max(1.5);
        let steps = ((dist_px / step_px).ceil() as usize).clamp(1, 64);

        let mat_id = self.active_stroke.as_ref().unwrap().material_id;
        let Some(mat) = scene.materials.get_mut(&mat_id) else { return };
        let st = self.active_stroke.as_mut().unwrap();
        if st.layer_idx >= mat.paint_layers.len() {
            return;
        }
        let effective_tool = if st.is_eraser_override {
            BrushTool::Eraser
        } else {
            brush.tool
        };
        let mut union_rect: Option<[u32; 4]> = None;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let p = start.lerp(uv_pos, t);
            let cx = p.x.clamp(0.0, 1.0) * tw as f32;
            let cy = p.y.clamp(0.0, 1.0) * th as f32;
            let layer = &mut mat.paint_layers[st.layer_idx];
            if let Some(rect) = stamp_dab(&mut layer.texture, cx, cy, pressure, brush, effective_tool, layer.is_mask) {
                st.dirty_min[0] = st.dirty_min[0].min(rect[0]);
                st.dirty_min[1] = st.dirty_min[1].min(rect[1]);
                st.dirty_max[0] = st.dirty_max[0].max(rect[0] + rect[2]);
                st.dirty_max[1] = st.dirty_max[1].max(rect[1] + rect[3]);
                st.modified = true;
                union_rect = match union_rect {
                    None => Some(rect),
                    Some([ax, ay, aw, ah]) => {
                        let nx0 = ax.min(rect[0]);
                        let ny0 = ay.min(rect[1]);
                        let nx1 = (ax + aw).max(rect[0] + rect[2]);
                        let ny1 = (ay + ah).max(rect[1] + rect[3]);
                        Some([nx0, ny0, nx1 - nx0, ny1 - ny0])
                    }
                };
            }
        }
        st.last_uv = Some(uv_pos);
        if let Some(rect) = union_rect {
            if let Some(ref m) = mask {
                dilate_uv_seams(&mut mat.paint_layers[st.layer_idx].texture, m, rect, brush.seam_bleed_px);
            }
            let exp = [
                rect[0].saturating_sub(brush.seam_bleed_px),
                rect[1].saturating_sub(brush.seam_bleed_px),
                (rect[2] + brush.seam_bleed_px * 2).min(tw),
                (rect[3] + brush.seam_bleed_px * 2).min(th),
            ];
            mat.composite_channel(st.channel, &mut scene.textures, Some(exp));
        }
    }

    /// Finishes the current stroke and returns a compact rectangle delta for Undo/Redo.
    pub fn end_stroke(&mut self, scene: &Scene, seam_bleed_px: u32) -> Option<PaintStrokeDelta> {
        let st = self.active_stroke.take()?;
        if !st.modified || st.dirty_max[0] <= st.dirty_min[0] || st.dirty_max[1] <= st.dirty_min[1] {
            return None;
        }
        let mat = scene.materials.get(&st.material_id)?;
        let layer = mat.paint_layers.get(st.layer_idx)?;
        let x0 = st.dirty_min[0].saturating_sub(seam_bleed_px);
        let y0 = st.dirty_min[1].saturating_sub(seam_bleed_px);
        let x1 = (st.dirty_max[0] + seam_bleed_px).min(st.tex_w);
        let y1 = (st.dirty_max[1] + seam_bleed_px).min(st.tex_h);
        let rw = x1.saturating_sub(x0);
        let rh = y1.saturating_sub(y0);
        if rw == 0 || rh == 0 {
            return None;
        }
        let rect = [x0, y0, rw, rh];
        let mut before_rgba = Vec::with_capacity((rw * rh * 4) as usize);
        for y in y0..y1 {
            let s = (y as usize * st.tex_w as usize + x0 as usize) * 4;
            let e = s + rw as usize * 4;
            before_rgba.extend_from_slice(&st.initial_snapshot[s..e]);
        }
        let after_rgba = layer.texture.extract_rect(rect);
        Some(PaintStrokeDelta {
            material_id: st.material_id,
            layer_id: st.layer_id,
            channel: st.channel,
            rect,
            before_rgba,
            after_rgba,
        })
    }

    /// Eyedropper color/scalar pick from the composited material texture at `uv`.
    pub fn pick_at_uv(scene: &Scene, material_id: u32, channel: PaintChannel, uv: Vec2) -> Option<[f32; 3]> {
        let mat = scene.materials.get(&material_id)?;
        if let Some(tid) = mat.active_texture_id(channel) {
            if let Some(tex) = scene.textures.get(tid) {
                let s = tex.sample_bilinear(uv.x, uv.y);
                return Some([s[0], s[1], s[2]]);
            }
        }
        match channel {
            PaintChannel::Albedo => Some([mat.albedo_factor[0], mat.albedo_factor[1], mat.albedo_factor[2]]),
            PaintChannel::Roughness => Some([mat.roughness_factor; 3]),
            PaintChannel::Metallic => Some([mat.metallic_factor; 3]),
        }
    }
}

/// Stamps one soft-edged circular brush dab onto `tex`, returning the modified `[x, y, w, h]`.
pub fn stamp_dab(
    tex: &mut TextureData,
    cx: f32,
    cy: f32,
    pressure: f32,
    brush: &BrushSettings,
    tool: BrushTool,
    is_mask: bool,
) -> Option<[u32; 4]> {
    let p = pressure.clamp(0.05, 1.0);
    let r = (brush.radius_px * if brush.pressure_size { 0.35 + 0.65 * p } else { 1.0 }).max(1.0);
    let alpha_mul = (brush.opacity * if brush.pressure_opacity { p } else { 1.0 }).clamp(0.0, 1.0);
    if alpha_mul <= 0.001 {
        return None;
    }

    let x0 = (cx - r).floor().max(0.0) as u32;
    let y0 = (cy - r).floor().max(0.0) as u32;
    let x1 = (cx + r).ceil().min(tex.width as f32) as u32;
    let y1 = (cy + r).ceil().min(tex.height as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    let hard = brush.hardness.clamp(0.0, 0.99);
    let brush_rgb: [f32; 3] = if is_mask {
        if tool == BrushTool::Eraser {
            [0.0, 0.0, 0.0]
        } else {
            [1.0, 1.0, 1.0]
        }
    } else {
        match brush.channel {
            PaintChannel::Albedo => brush.color,
            PaintChannel::Roughness | PaintChannel::Metallic => [brush.scalar_value; 3],
        }
    };

    for y in y0..y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..x1 {
            let dx = (x as f32 + 0.5) - cx;
            let dist = (dx * dx + dy * dy).sqrt() / r;
            if dist > 1.0 {
                continue;
            }
            let falloff = if dist <= hard {
                1.0
            } else {
                let t = (dist - hard) / (1.0 - hard);
                (1.0 - t * t).clamp(0.0, 1.0)
            };
            let a = (falloff * alpha_mul).clamp(0.0, 1.0);
            let dst = tex.get_pixel(x, y);
            let dr = dst[0] as f32 / 255.0;
            let dg = dst[1] as f32 / 255.0;
            let db = dst[2] as f32 / 255.0;
            let da = dst[3] as f32 / 255.0;

            let (nr, ng, nb, na) = if is_mask {
                let target = if tool == BrushTool::Eraser { 0.0 } else { 1.0 };
                let v = dr * (1.0 - a) + target * a;
                (v, v, v, 1.0)
            } else if tool == BrushTool::Eraser {
                (dr, dg, db, (da * (1.0 - a)).clamp(0.0, 1.0))
            } else {
                let out_a = a + da * (1.0 - a);
                if out_a < 1e-5 {
                    (0.0, 0.0, 0.0, 0.0)
                } else {
                    let r_out = (brush_rgb[0] * a + dr * da * (1.0 - a)) / out_a;
                    let g_out = (brush_rgb[1] * a + dg * da * (1.0 - a)) / out_a;
                    let b_out = (brush_rgb[2] * a + db * da * (1.0 - a)) / out_a;
                    (r_out, g_out, b_out, out_a)
                }
            };

            tex.set_pixel(
                x,
                y,
                [
                    (nr.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (ng.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (nb.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (na.clamp(0.0, 1.0) * 255.0).round() as u8,
                ],
            );
        }
    }
    let rect = [x0, y0, x1 - x0, y1 - y0];
    tex.mark_dirty_rect(rect);
    Some(rect)
}
