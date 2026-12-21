use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::mesh::MeshGeometry;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextureId(pub u32);

/// Raw RGBA8 texture buffer with optional dirty rect tracking for partial GPU uploads.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextureData {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA8 (`width * height * 4` bytes).
    pub pixels: Vec<u8>,
    pub srgb: bool,
    pub revision: u64,
    /// `[x, y, w, h]` modified region since last GPU upload. `None` => upload full image.
    #[serde(skip)]
    pub dirty_rect: Option<[u32; 4]>,
}

impl TextureData {
    pub fn solid(width: u32, height: u32, rgba: [u8; 4], srgb: bool) -> Self {
        let count = (width as usize) * (height as usize);
        let mut pixels = Vec::with_capacity(count * 4);
        for _ in 0..count {
            pixels.extend_from_slice(&rgba);
        }
        Self {
            width,
            height,
            pixels,
            srgb,
            revision: 1,
            dirty_rect: None,
        }
    }

    pub fn from_rgba(width: u32, height: u32, mut pixels: Vec<u8>, srgb: bool) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if width == 0 || height == 0 {
            return Self::solid(1, 1, [220, 220, 225, 255], srgb);
        }
        if pixels.len() != expected {
            pixels.resize(expected, 255);
        }
        Self {
            width: w,
            height: h,
            pixels,
            srgb,
            revision: 1,
            dirty_rect: None,
        }
    }

    pub fn approx_bytes(&self) -> usize {
        self.pixels.len()
    }

    pub fn mark_dirty_rect(&mut self, rect: [u32; 4]) {
        self.revision = self.revision.wrapping_add(1).max(1);
        let [rx, ry, rw, rh] = rect;
        if rw == 0 || rh == 0 {
            return;
        }
        let x0 = rx.min(self.width);
        let y0 = ry.min(self.height);
        let x1 = (rx + rw).min(self.width);
        let y1 = (ry + rh).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.dirty_rect = match self.dirty_rect {
            None => Some([x0, y0, x1 - x0, y1 - y0]),
            Some([ax, ay, aw, ah]) => {
                let nx0 = ax.min(x0);
                let ny0 = ay.min(y0);
                let nx1 = (ax + aw).max(x1);
                let ny1 = (ay + ah).max(y1);
                Some([nx0, ny0, nx1 - nx0, ny1 - ny0])
            }
        };
    }

    pub fn clear_dirty(&mut self) {
        self.dirty_rect = None;
    }

    #[inline]
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let cx = x.min(self.width.saturating_sub(1)) as usize;
        let cy = y.min(self.height.saturating_sub(1)) as usize;
        let i = (cy * self.width as usize + cx) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    #[inline]
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels[i..i + 4].copy_from_slice(&rgba);
    }

    /// Bilinear texture sampling with UV wrapping (`Repeat`).
    pub fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let uu = u.rem_euclid(1.0);
        let vv = v.rem_euclid(1.0);
        let fx = uu * self.width as f32 - 0.5;
        let fy = vv * self.height as f32 - 0.5;
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let w = self.width as i32;
        let h = self.height as i32;
        let px0 = x0.rem_euclid(w) as u32;
        let px1 = (x0 + 1).rem_euclid(w) as u32;
        let py0 = y0.rem_euclid(h) as u32;
        let py1 = (y0 + 1).rem_euclid(h) as u32;

        let c00 = self.get_pixel(px0, py0);
        let c10 = self.get_pixel(px1, py0);
        let c01 = self.get_pixel(px0, py1);
        let c11 = self.get_pixel(px1, py1);

        let mut out = [0.0_f32; 4];
        for c in 0..4 {
            let a = c00[c] as f32 * (1.0 - tx) + c10[c] as f32 * tx;
            let b = c01[c] as f32 * (1.0 - tx) + c11[c] as f32 * tx;
            out[c] = (a * (1.0 - ty) + b * ty) / 255.0;
        }
        out
    }

    pub fn extract_rect(&self, rect: [u32; 4]) -> Vec<u8> {
        let [rx, ry, rw, rh] = rect;
        let x1 = (rx + rw).min(self.width);
        let y1 = (ry + rh).min(self.height);
        let aw = x1.saturating_sub(rx) as usize;
        let ah = y1.saturating_sub(ry) as usize;
        let mut buf = Vec::with_capacity(aw * ah * 4);
        for y in ry..y1 {
            let start = (y as usize * self.width as usize + rx as usize) * 4;
            let end = start + aw * 4;
            buf.extend_from_slice(&self.pixels[start..end]);
        }
        buf
    }

    pub fn write_rect(&mut self, rect: [u32; 4], src: &[u8]) {
        let [rx, ry, rw, rh] = rect;
        let x1 = (rx + rw).min(self.width);
        let y1 = (ry + rh).min(self.height);
        let aw = x1.saturating_sub(rx) as usize;
        let mut offset = 0usize;
        for y in ry..y1 {
            let start = (y as usize * self.width as usize + rx as usize) * 4;
            let end = start + aw * 4;
            if offset + aw * 4 <= src.len() {
                self.pixels[start..end].copy_from_slice(&src[offset..offset + aw * 4]);
            }
            offset += aw * 4;
        }
        self.mark_dirty_rect(rect);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TextureStore {
    next_id: u32,
    pub textures: HashMap<u32, Arc<TextureData>>,
}

impl TextureStore {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            textures: HashMap::new(),
        }
    }

    pub fn insert(&mut self, data: TextureData) -> TextureId {
        let id = self.next_id;
        self.next_id += 1;
        self.textures.insert(id, Arc::new(data));
        TextureId(id)
    }

    pub fn get(&self, id: TextureId) -> Option<&TextureData> {
        self.textures.get(&id.0).map(|a| a.as_ref())
    }

    pub fn get_arc(&self, id: TextureId) -> Option<Arc<TextureData>> {
        self.textures.get(&id.0).cloned()
    }

    pub fn get_mut(&mut self, id: TextureId) -> Option<&mut TextureData> {
        self.textures.get_mut(&id.0).map(Arc::make_mut)
    }

    pub fn replace(&mut self, id: TextureId, data: TextureData) {
        self.textures.insert(id.0, Arc::new(data));
    }

    pub fn remove(&mut self, id: TextureId) -> Option<Arc<TextureData>> {
        self.textures.remove(&id.0)
    }

    pub fn total_bytes(&self) -> usize {
        self.textures.values().map(|t| t.approx_bytes()).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PaintChannel {
    Albedo,
    Roughness,
    Metallic,
}

impl PaintChannel {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Albedo => "Albedo",
            Self::Roughness => "Roughness",
            Self::Metallic => "Metallic",
        }
    }
}

/// Non-destructive paint or mask layer stacked on top of base PBR maps.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaintLayer {
    pub id: u32,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub channel: PaintChannel,
    /// When true, layer alpha acts as a reveal mask over the base value/texture.
    pub is_mask: bool,
    pub texture: TextureData,
}

impl PaintLayer {
    pub fn new(id: u32, name: String, channel: PaintChannel, is_mask: bool, width: u32, height: u32) -> Self {
        let srgb = channel == PaintChannel::Albedo && !is_mask;
        let fill = if is_mask { [255, 255, 255, 255] } else { [0, 0, 0, 0] };
        Self {
            id,
            name,
            visible: true,
            opacity: 1.0,
            channel,
            is_mask,
            texture: TextureData::solid(width, height, fill, srgb),
        }
    }

    pub fn approx_bytes(&self) -> usize {
        self.texture.approx_bytes()
    }
}

/// Full PBR Metallic-Roughness material with non-destructive S Pen paint layers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PbrMaterial {
    pub id: u32,
    pub name: String,
    pub albedo_factor: [f32; 4],
    pub roughness_factor: f32,
    pub metallic_factor: f32,
    pub normal_strength: f32,
    pub uv_scale: [f32; 2],
    pub uv_offset: [f32; 2],
    pub albedo_map: Option<TextureId>,
    pub roughness_map: Option<TextureId>,
    pub metallic_map: Option<TextureId>,
    pub normal_map: Option<TextureId>,
    pub paint_layers: Vec<PaintLayer>,
    /// Paint canvas resolution created for this material (default 1024 for Mali-G68 balance).
    pub paint_resolution: u32,
    #[serde(skip)]
    pub composited_albedo: Option<TextureId>,
    #[serde(skip)]
    pub composited_roughness: Option<TextureId>,
    #[serde(skip)]
    pub composited_metallic: Option<TextureId>,
    #[serde(skip)]
    pub needs_composite: bool,
    pub revision: u64,
}

impl Default for PbrMaterial {
    fn default() -> Self {
        Self::new(0, "Default Material".to_string())
    }
}

impl PbrMaterial {
    pub fn new(id: u32, name: String) -> Self {
        Self {
            id,
            name,
            albedo_factor: [0.76, 0.78, 0.82, 1.0],
            roughness_factor: 0.52,
            metallic_factor: 0.05,
            normal_strength: 1.0,
            uv_scale: [1.0, 1.0],
            uv_offset: [0.0, 0.0],
            albedo_map: None,
            roughness_map: None,
            metallic_map: None,
            normal_map: None,
            paint_layers: Vec::new(),
            paint_resolution: 1024,
            composited_albedo: None,
            composited_roughness: None,
            composited_metallic: None,
            needs_composite: false,
            revision: 1,
        }
    }

    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1).max(1);
    }

    pub fn next_layer_id(&self) -> u32 {
        self.paint_layers.iter().map(|l| l.id).max().map(|m| m + 1).unwrap_or(1)
    }

    pub fn add_paint_layer(&mut self, name: String, channel: PaintChannel, is_mask: bool) -> u32 {
        let id = self.next_layer_id();
        let res = self.paint_resolution.max(64);
        self.paint_layers.push(PaintLayer::new(id, name, channel, is_mask, res, res));
        self.needs_composite = true;
        self.bump_revision();
        id
    }

    pub fn ensure_paint_layer(&mut self, channel: PaintChannel) -> usize {
        if let Some(idx) = self.paint_layers.iter().rposition(|l| l.channel == channel && l.visible) {
            return idx;
        }
        let name = format!("{} Paint", channel.label());
        self.add_paint_layer(name, channel, false);
        self.paint_layers.len() - 1
    }

    pub fn active_texture_id(&self, channel: PaintChannel) -> Option<TextureId> {
        let has_layers = self.paint_layers.iter().any(|l| l.visible && l.channel == channel);
        match channel {
            PaintChannel::Albedo => {
                if has_layers {
                    self.composited_albedo.or(self.albedo_map)
                } else {
                    self.albedo_map
                }
            }
            PaintChannel::Roughness => {
                if has_layers {
                    self.composited_roughness.or(self.roughness_map)
                } else {
                    self.roughness_map
                }
            }
            PaintChannel::Metallic => {
                if has_layers {
                    self.composited_metallic.or(self.metallic_map)
                } else {
                    self.metallic_map
                }
            }
        }
    }

    /// Composites base map + all visible paint/mask layers for `channel` inside `rect`
    /// (or the full texture if `rect` is `None`). Never mutates the original base map!
    pub fn composite_channel(
        &mut self,
        channel: PaintChannel,
        textures: &mut TextureStore,
        rect: Option<[u32; 4]>,
    ) {
        let visible_layers: Vec<&PaintLayer> = self
            .paint_layers
            .iter()
            .filter(|l| l.visible && l.channel == channel)
            .collect();

        let slot = match channel {
            PaintChannel::Albedo => &mut self.composited_albedo,
            PaintChannel::Roughness => &mut self.composited_roughness,
            PaintChannel::Metallic => &mut self.composited_metallic,
        };

        if visible_layers.is_empty() {
            // Clear composited override so base texture/factor displays untouched.
            if let Some(old_id) = slot.take() {
                textures.remove(old_id);
            }
            return;
        }

        let base_map_id = match channel {
            PaintChannel::Albedo => self.albedo_map,
            PaintChannel::Roughness => self.roughness_map,
            PaintChannel::Metallic => self.metallic_map,
        };
        let (w, h) = visible_layers
            .first()
            .map(|l| (l.texture.width, l.texture.height))
            .unwrap_or((self.paint_resolution, self.paint_resolution));
        let srgb = channel == PaintChannel::Albedo;

        let base_default_rgba: [u8; 4] = match channel {
            PaintChannel::Albedo => [
                (self.albedo_factor[0].clamp(0.0, 1.0) * 255.0) as u8,
                (self.albedo_factor[1].clamp(0.0, 1.0) * 255.0) as u8,
                (self.albedo_factor[2].clamp(0.0, 1.0) * 255.0) as u8,
                255,
            ],
            PaintChannel::Roughness => {
                let r = (self.roughness_factor.clamp(0.0, 1.0) * 255.0) as u8;
                [r, r, r, 255]
            }
            PaintChannel::Metallic => {
                let m = (self.metallic_factor.clamp(0.0, 1.0) * 255.0) as u8;
                [m, m, m, 255]
            }
        };

        // Ensure target composited TextureData exists with matching size.
        let needs_new = slot
            .and_then(|id| textures.get(id))
            .map(|t| t.width != w || t.height != h)
            .unwrap_or(true);

        let target_id = if needs_new {
            if let Some(old) = slot.take() {
                textures.remove(old);
            }
            let new_tex = TextureData::solid(w, h, base_default_rgba, srgb);
            let id = textures.insert(new_tex);
            *slot = Some(id);
            id
        } else {
            slot.unwrap()
        };

        // Clone base arc reference so we can mutably borrow target_id cleanly.
        let base_arc = base_map_id.and_then(|id| textures.get_arc(id));
        let [x0, y0, rw, rh] = if needs_new {
            [0, 0, w, h]
        } else {
            match rect {
                Some([rx, ry, rw, rh]) => [
                    rx.min(w),
                    ry.min(h),
                    rw.min(w.saturating_sub(rx.min(w))),
                    rh.min(h.saturating_sub(ry.min(h))),
                ],
                None => [0, 0, w, h],
            }
        };
        let x1 = (x0 + rw).min(w);
        let y1 = (y0 + rh).min(h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }

        let target = textures.get_mut(target_id).unwrap();
        let inv_w = 1.0 / w.max(1) as f32;
        let inv_h = 1.0 / h.max(1) as f32;

        for y in y0..y1 {
            let v = (y as f32 + 0.5) * inv_h;
            for x in x0..x1 {
                let mut acc: [f32; 3] = if let Some(ref base) = base_arc {
                    let s = if base.width == w && base.height == h {
                        let p = base.get_pixel(x, y);
                        [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]
                    } else {
                        let u = (x as f32 + 0.5) * inv_w;
                        let s = base.sample_bilinear(u, v);
                        [s[0], s[1], s[2]]
                    };
                    s
                } else {
                    [
                        base_default_rgba[0] as f32 / 255.0,
                        base_default_rgba[1] as f32 / 255.0,
                        base_default_rgba[2] as f32 / 255.0,
                    ]
                };
                let mut alpha_out = 1.0_f32;

                for layer in &visible_layers {
                    let lp = if layer.texture.width == w && layer.texture.height == h {
                        layer.texture.get_pixel(x, y)
                    } else {
                        let u = (x as f32 + 0.5) * inv_w;
                        let s = layer.texture.sample_bilinear(u, v);
                        [
                            (s[0] * 255.0) as u8,
                            (s[1] * 255.0) as u8,
                            (s[2] * 255.0) as u8,
                            (s[3] * 255.0) as u8,
                        ]
                    };
                    let la = (lp[3] as f32 / 255.0) * layer.opacity.clamp(0.0, 1.0);
                    if layer.is_mask {
                        // Mask modulates visibility / grayscale reveal.
                        let mask_val = (lp[0] as f32 / 255.0) * la + (1.0 - la);
                        alpha_out *= mask_val;
                    } else if la > 0.0001 {
                        acc[0] = acc[0] * (1.0 - la) + (lp[0] as f32 / 255.0) * la;
                        acc[1] = acc[1] * (1.0 - la) + (lp[1] as f32 / 255.0) * la;
                        acc[2] = acc[2] * (1.0 - la) + (lp[2] as f32 / 255.0) * la;
                    }
                }

                target.set_pixel(
                    x,
                    y,
                    [
                        (acc[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (acc[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (acc[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (alpha_out.clamp(0.0, 1.0) * 255.0).round() as u8,
                    ],
                );
            }
        }
        if needs_new {
            target.revision = target.revision.wrapping_add(1).max(1);
            target.dirty_rect = None;
        } else {
            target.mark_dirty_rect([x0, y0, x1 - x0, y1 - y0]);
        }
    }

    pub fn composite_all_dirty(&mut self, textures: &mut TextureStore) {
        if self.needs_composite {
            for ch in [PaintChannel::Albedo, PaintChannel::Roughness, PaintChannel::Metallic] {
                self.composite_channel(ch, textures, None);
            }
            self.needs_composite = false;
        }
    }
}

/// 1-byte-per-texel mask marking which texels lie inside UV triangles.
/// Used for fast UV seam dilation / edge bleeding so seams never show cracks.
#[derive(Clone, Debug)]
pub struct UvCoverageMask {
    pub width: u32,
    pub height: u32,
    /// `1` if covered by a UV triangle, `0` if gutter/empty.
    pub covered: Vec<u8>,
}

impl UvCoverageMask {
    pub fn build(mesh: &MeshGeometry, width: u32, height: u32) -> Self {
        let mut covered = vec![0u8; (width as usize) * (height as usize)];
        for tri in mesh.indices.chunks_exact(3) {
            let uv0 = mesh.vertices[tri[0] as usize].uv;
            let uv1 = mesh.vertices[tri[1] as usize].uv;
            let uv2 = mesh.vertices[tri[2] as usize].uv;
            rasterize_triangle_mask(&mut covered, width, height, uv0, uv1, uv2);
        }
        Self { width, height, covered }
    }

    pub fn is_covered(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        self.covered[y as usize * self.width as usize + x as usize] != 0
    }
}

fn rasterize_triangle_mask(buf: &mut [u8], w: u32, h: u32, uv0: [f32; 2], uv1: [f32; 2], uv2: [f32; 2]) {
    let wf = w as f32;
    let hf = h as f32;
    let x0 = uv0[0] * wf;
    let y0 = uv0[1] * hf;
    let x1 = uv1[0] * wf;
    let y1 = uv1[1] * hf;
    let x2 = uv2[0] * wf;
    let y2 = uv2[1] * hf;
    let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
    let max_x = x0.max(x1).max(x2).ceil().min((w - 1) as f32) as i32;
    let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
    let max_y = y0.max(y1).max(y2).ceil().min((h - 1) as f32) as i32;

    let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if area.abs() < 1e-6 {
        return;
    }
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let e0 = ((x1 - x0) * (py - y0) - (y1 - y0) * (px - x0)) * sign;
            let e1 = ((x2 - x1) * (py - y1) - (y2 - y1) * (px - x1)) * sign;
            let e2 = ((x0 - x2) * (py - y2) - (y0 - y2) * (px - x2)) * sign;
            if e0 >= -0.5 && e1 >= -0.5 && e2 >= -0.5 {
                buf[y as usize * w as usize + x as usize] = 1;
            }
        }
    }
}

/// Dilates painted texels outward into empty gutter pixels inside `rect` by `padding` pixels.
/// Keeps UV seams invisible under bilinear filtering and mipmapping.
pub fn dilate_uv_seams(tex: &mut TextureData, mask: &UvCoverageMask, rect: [u32; 4], padding: u32) {
    if padding == 0 || mask.width != tex.width || mask.height != tex.height {
        return;
    }
    let w = tex.width as i32;
    let h = tex.height as i32;
    let x0 = rect[0].saturating_sub(padding) as i32;
    let y0 = rect[1].saturating_sub(padding) as i32;
    let x1 = (rect[0] + rect[2] + padding).min(tex.width) as i32;
    let y1 = (rect[1] + rect[3] + padding).min(tex.height) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let mut cur_filled = vec![0u8; ((x1 - x0) * (y1 - y0)) as usize];
    let rw = (x1 - x0) as usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = (y - y0) as usize * rw + (x - x0) as usize;
            let p = tex.get_pixel(x as u32, y as u32);
            if mask.is_covered(x as u32, y as u32) && p[3] > 0 {
                cur_filled[idx] = 1;
            }
        }
    }

    let neighbors = [
        (-1, 0), (1, 0), (0, -1), (0, 1),
        (-1, -1), (1, -1), (-1, 1), (1, 1),
    ];

    for _pass in 0..padding {
        let mut writes: Vec<(u32, u32, [u8; 4], usize)> = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = (y - y0) as usize * rw + (x - x0) as usize;
                if cur_filled[idx] != 0 || mask.is_covered(x as u32, y as u32) {
                    continue;
                }
                let mut r_sum = 0u32;
                let mut g_sum = 0u32;
                let mut b_sum = 0u32;
                let mut a_sum = 0u32;
                let mut count = 0u32;
                for (dx, dy) in neighbors {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx < x0 || nx >= x1 || ny < y0 || ny >= y1 || nx < 0 || ny < 0 || nx >= w || ny >= h {
                        continue;
                    }
                    let nidx = (ny - y0) as usize * rw + (nx - x0) as usize;
                    if cur_filled[nidx] != 0 {
                        let p = tex.get_pixel(nx as u32, ny as u32);
                        r_sum += p[0] as u32;
                        g_sum += p[1] as u32;
                        b_sum += p[2] as u32;
                        a_sum += p[3] as u32;
                        count += 1;
                    }
                }
                if count > 0 {
                    writes.push((
                        x as u32,
                        y as u32,
                        [
                            (r_sum / count) as u8,
                            (g_sum / count) as u8,
                            (b_sum / count) as u8,
                            (a_sum / count) as u8,
                        ],
                        idx,
                    ));
                }
            }
        }
        if writes.is_empty() {
            break;
        }
        for (x, y, rgba, idx) in writes {
            tex.set_pixel(x, y, rgba);
            cur_filled[idx] = 1;
        }
    }
    tex.mark_dirty_rect([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]);
}
