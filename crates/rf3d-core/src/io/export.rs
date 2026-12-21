use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use base64::Engine as _;
use glam::{Mat4, Vec3};
use image::{ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::material::{PaintChannel, PbrMaterial, TextureData};
use crate::mesh::compute_tangents;
use crate::scene::Scene;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    Glb,
    GltfSeparate,
    ObjMtl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AxisPreset {
    /// Standard glTF Right-Handed Y-Up (+Z forward).
    GltfYUp,
    /// Unity-friendly Y-Up (-Z flipped / winding adjusted for clean import).
    UnityYUp,
    /// Blender Z-Up.
    BlenderZUp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub scale: f32,
    pub axis: AxisPreset,
    pub merge_parts: bool,
    pub embed_textures: bool,
    pub unity_ready: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::Glb,
            scale: 1.0,
            axis: AxisPreset::GltfYUp,
            merge_parts: false,
            embed_textures: true,
            unity_ready: false,
        }
    }
}

impl ExportOptions {
    pub fn unity_preset(format: ExportFormat) -> Self {
        Self {
            format,
            scale: 1.0,
            axis: AxisPreset::UnityYUp,
            merge_parts: false,
            embed_textures: matches!(format, ExportFormat::Glb),
            unity_ready: true,
        }
    }
}

struct ExportMesh {
    name: String,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    material_id: u32,
}

struct BakedMatMaps {
    name: String,
    albedo_factor: [f32; 4],
    roughness_factor: f32,
    metallic_factor: f32,
    normal_strength: f32,
    albedo_png: Option<Vec<u8>>,
    roughness_png: Option<Vec<u8>>,
    metallic_png: Option<Vec<u8>>,
    mr_packed_png: Option<Vec<u8>>,
    normal_png: Option<Vec<u8>>,
}

pub fn export_scene(scene: &Scene, path: &Path, options: &ExportOptions) -> Result<String, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("Cannot create export dir: {e}"))?;
        }
    }

    let axis_mat = match options.axis {
        AxisPreset::GltfYUp => Mat4::IDENTITY,
        AxisPreset::UnityYUp => Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0)),
        AxisPreset::BlenderZUp => Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2),
    };
    let scale_mat = Mat4::from_scale(Vec3::splat(options.scale.max(0.0001)));
    let flip_winding = matches!(options.axis, AxisPreset::UnityYUp);

    let mut meshes = Vec::new();
    for (nid, _) in scene.ordered_node_ids() {
        if !scene.is_effectively_visible(nid) {
            continue;
        }
        let Some(node) = scene.nodes.get(&nid.0) else { continue };
        let Some(ref mesh) = node.mesh else { continue };
        let wm = axis_mat * scale_mat * scene.world_matrix(nid);
        let normal_mat = wm.inverse().transpose();

        let mut verts = mesh.vertices.clone();
        let mut indices = mesh.indices.clone();
        for v in &mut verts {
            let p = wm.transform_point3(Vec3::from(v.pos));
            let n = normal_mat.transform_vector3(Vec3::from(v.normal)).normalize_or_zero();
            v.pos = p.to_array();
            v.normal = if n.length_squared() > 0.5 {
                n.to_array()
            } else {
                [0.0, 1.0, 0.0]
            };
        }
        if flip_winding {
            for tri in indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }
        compute_tangents(&mut verts, &indices);

        meshes.push(ExportMesh {
            name: node.name.clone(),
            positions: verts.iter().map(|v| v.pos).collect(),
            normals: verts.iter().map(|v| v.normal).collect(),
            tangents: verts.iter().map(|v| v.tangent).collect(),
            uvs: verts.iter().map(|v| v.uv).collect(),
            indices,
            material_id: node.material_id,
        });
    }

    if meshes.is_empty() {
        return Err("No visible meshes to export".to_string());
    }

    if options.merge_parts && meshes.len() > 1 {
        let mut merged = ExportMesh {
            name: "Rf3D_Merged".to_string(),
            positions: Vec::new(),
            normals: Vec::new(),
            tangents: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            material_id: meshes[0].material_id,
        };
        for m in meshes {
            let base = merged.positions.len() as u32;
            merged.positions.extend(m.positions);
            merged.normals.extend(m.normals);
            merged.tangents.extend(m.tangents);
            merged.uvs.extend(m.uvs);
            merged.indices.extend(m.indices.into_iter().map(|i| i + base));
        }
        meshes = vec![merged];
    }

    // Bake non-destructive paint layers into exportable PNG buffers for every referenced material.
    let mut mat_map: HashMap<u32, BakedMatMaps> = HashMap::new();
    let mut ordered_mat_ids = Vec::new();
    for m in &meshes {
        if !mat_map.contains_key(&m.material_id) {
            let mat = scene
                .materials
                .get(&m.material_id)
                .or_else(|| scene.materials.get(&0));
            let baked = if let Some(mat) = mat {
                bake_material_pngs(scene, mat)
            } else {
                BakedMatMaps {
                    name: "Default".to_string(),
                    albedo_factor: [0.8, 0.8, 0.8, 1.0],
                    roughness_factor: 0.5,
                    metallic_factor: 0.0,
                    normal_strength: 1.0,
                    albedo_png: None,
                    roughness_png: None,
                    metallic_png: None,
                    mr_packed_png: None,
                    normal_png: None,
                }
            };
            mat_map.insert(m.material_id, baked);
            ordered_mat_ids.push(m.material_id);
        }
    }

    match options.format {
        ExportFormat::Glb => write_gltf(&meshes, &ordered_mat_ids, &mat_map, path, true, options.embed_textures),
        ExportFormat::GltfSeparate => {
            write_gltf(&meshes, &ordered_mat_ids, &mat_map, path, false, options.embed_textures)
        }
        ExportFormat::ObjMtl => write_obj_mtl(&meshes, &ordered_mat_ids, &mat_map, path, options),
    }
}

fn encode_png(tex: &TextureData) -> Option<Vec<u8>> {
    let img = RgbaImage::from_raw(tex.width, tex.height, tex.pixels.clone())?;
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).ok()?;
    Some(buf.into_inner())
}

fn composite_channel_readonly(scene: &Scene, mat: &PbrMaterial, ch: PaintChannel) -> Option<TextureData> {
    let mut cloned_mat = mat.clone();
    let mut temp_store = scene.textures.clone();
    let has_layers = mat.paint_layers.iter().any(|l| l.visible && l.channel == ch);
    if has_layers {
        cloned_mat.composite_channel(ch, &mut temp_store, None);
        cloned_mat
            .active_texture_id(ch)
            .and_then(|id| temp_store.get(id).cloned())
    } else {
        let base_id = match ch {
            PaintChannel::Albedo => mat.albedo_map,
            PaintChannel::Roughness => mat.roughness_map,
            PaintChannel::Metallic => mat.metallic_map,
        };
        base_id.and_then(|id| scene.textures.get(id).cloned())
    }
}

fn bake_material_pngs(scene: &Scene, mat: &PbrMaterial) -> BakedMatMaps {
    let alb = composite_channel_readonly(scene, mat, PaintChannel::Albedo);
    let rgh = composite_channel_readonly(scene, mat, PaintChannel::Roughness);
    let met = composite_channel_readonly(scene, mat, PaintChannel::Metallic);
    let nrm = mat.normal_map.and_then(|id| scene.textures.get(id).cloned());

    let has_alb_layers = mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Albedo);
    let has_rgh_layers = mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Roughness);
    let has_met_layers = mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Metallic);

    // Pack glTF metallicRoughness (G = Roughness, B = Metallic) if either texture exists.
    let mr_packed_png = if rgh.is_some() || met.is_some() {
        let w = rgh
            .as_ref()
            .map(|t| t.width)
            .or_else(|| met.as_ref().map(|t| t.width))
            .unwrap_or(512);
        let h = rgh
            .as_ref()
            .map(|t| t.height)
            .or_else(|| met.as_ref().map(|t| t.height))
            .unwrap_or(512);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        let rf = if has_rgh_layers { 1.0 } else { mat.roughness_factor };
        let mf = if has_met_layers { 1.0 } else { mat.metallic_factor };
        for y in 0..h {
            let v = (y as f32 + 0.5) / h as f32;
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let rv = rgh
                    .as_ref()
                    .map(|t| t.sample_bilinear(u, v)[0])
                    .unwrap_or(rf);
                let mv = met
                    .as_ref()
                    .map(|t| t.sample_bilinear(u, v)[0])
                    .unwrap_or(mf);
                px.extend_from_slice(&[
                    255,
                    (rv.clamp(0.0, 1.0) * 255.0) as u8,
                    (mv.clamp(0.0, 1.0) * 255.0) as u8,
                    255,
                ]);
            }
        }
        encode_png(&TextureData::from_rgba(w, h, px, false))
    } else {
        None
    };

    BakedMatMaps {
        name: mat.name.clone(),
        albedo_factor: if has_alb_layers {
            [1.0, 1.0, 1.0, mat.albedo_factor[3]]
        } else {
            mat.albedo_factor
        },
        roughness_factor: if has_rgh_layers || rgh.is_some() {
            1.0
        } else {
            mat.roughness_factor
        },
        metallic_factor: if has_met_layers || met.is_some() {
            1.0
        } else {
            mat.metallic_factor
        },
        normal_strength: mat.normal_strength,
        albedo_png: alb.as_ref().and_then(encode_png),
        roughness_png: rgh.as_ref().and_then(encode_png),
        metallic_png: met.as_ref().and_then(encode_png),
        mr_packed_png,
        normal_png: nrm.as_ref().and_then(encode_png),
    }
}

fn pad4(buf: &mut Vec<u8>, fill: u8) {
    while buf.len() % 4 != 0 {
        buf.push(fill);
    }
}

fn push_bytes(bin: &mut Vec<u8>, data: &[u8]) -> (usize, usize) {
    pad4(bin, 0);
    let offset = bin.len();
    bin.extend_from_slice(data);
    let len = data.len();
    pad4(bin, 0);
    (offset, len)
}

fn write_gltf(
    meshes: &[ExportMesh],
    ordered_mat_ids: &[u32],
    mat_map: &HashMap<u32, BakedMatMaps>,
    path: &Path,
    as_glb: bool,
    embed_textures: bool,
) -> Result<String, String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("rf3d_export");

    let mut bin = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();
    let mut images_json = Vec::new();
    let mut textures_json = Vec::new();
    let mut materials_json = Vec::new();
    let mut mat_id_to_idx: HashMap<u32, usize> = HashMap::new();

    for (mi, &mat_id) in ordered_mat_ids.iter().enumerate() {
        let bm = &mat_map[&mat_id];
        mat_id_to_idx.insert(mat_id, mi);

        let mut add_image = |png: &[u8], suffix: &str| -> usize {
            let img_idx = images_json.len();
            if as_glb || embed_textures {
                if as_glb {
                    let (offset, len) = push_bytes(&mut bin, png);
                    let bv_idx = buffer_views.len();
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": offset,
                        "byteLength": len
                    }));
                    images_json.push(json!({
                        "bufferView": bv_idx,
                        "mimeType": "image/png"
                    }));
                } else {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(png);
                    images_json.push(json!({
                        "uri": format!("data:image/png;base64,{b64}")
                    }));
                }
            } else {
                let fname = format!("{stem}_mat{mi}_{suffix}.png");
                let _ = fs::write(dir.join(&fname), png);
                images_json.push(json!({ "uri": fname }));
            }
            let tex_idx = textures_json.len();
            textures_json.push(json!({ "source": img_idx }));
            tex_idx
        };

        let mut pbr = json!({
            "baseColorFactor": bm.albedo_factor,
            "roughnessFactor": bm.roughness_factor,
            "metallicFactor": bm.metallic_factor,
        });
        if let Some(ref png) = bm.albedo_png {
            let ti = add_image(png, "albedo");
            pbr["baseColorTexture"] = json!({ "index": ti });
        }
        if let Some(ref png) = bm.mr_packed_png {
            let ti = add_image(png, "metallicRoughness");
            pbr["metallicRoughnessTexture"] = json!({ "index": ti });
        }
        let mut mat_json = json!({
            "name": bm.name,
            "pbrMetallicRoughness": pbr
        });
        if let Some(ref png) = bm.normal_png {
            let ti = add_image(png, "normal");
            mat_json["normalTexture"] = json!({
                "index": ti,
                "scale": bm.normal_strength
            });
        }
        materials_json.push(mat_json);
    }

    let mut meshes_json = Vec::new();
    let mut nodes_json = Vec::new();
    let mut root_indices = Vec::new();

    for (i, m) in meshes.iter().enumerate() {
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];
        for p in &m.positions {
            for k in 0..3 {
                min_p[k] = min_p[k].min(p[k]);
                max_p[k] = max_p[k].max(p[k]);
            }
        }

        let (p_off, p_len) = push_bytes(&mut bin, bytemuck::cast_slice(&m.positions));
        let p_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": p_off, "byteLength": p_len, "target": 34962 }));
        let p_acc = accessors.len();
        accessors.push(json!({
            "bufferView": p_bv, "componentType": 5126, "count": m.positions.len(),
            "type": "VEC3", "min": min_p, "max": max_p
        }));

        let (n_off, n_len) = push_bytes(&mut bin, bytemuck::cast_slice(&m.normals));
        let n_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": n_off, "byteLength": n_len, "target": 34962 }));
        let n_acc = accessors.len();
        accessors.push(json!({
            "bufferView": n_bv, "componentType": 5126, "count": m.normals.len(), "type": "VEC3"
        }));

        let (t_off, t_len) = push_bytes(&mut bin, bytemuck::cast_slice(&m.tangents));
        let t_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": t_off, "byteLength": t_len, "target": 34962 }));
        let t_acc = accessors.len();
        accessors.push(json!({
            "bufferView": t_bv, "componentType": 5126, "count": m.tangents.len(), "type": "VEC4"
        }));

        let (u_off, u_len) = push_bytes(&mut bin, bytemuck::cast_slice(&m.uvs));
        let u_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": u_off, "byteLength": u_len, "target": 34962 }));
        let u_acc = accessors.len();
        accessors.push(json!({
            "bufferView": u_bv, "componentType": 5126, "count": m.uvs.len(), "type": "VEC2"
        }));

        let (i_off, i_len) = push_bytes(&mut bin, bytemuck::cast_slice(&m.indices));
        let i_bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": i_off, "byteLength": i_len, "target": 34963 }));
        let i_acc = accessors.len();
        accessors.push(json!({
            "bufferView": i_bv, "componentType": 5125, "count": m.indices.len(), "type": "SCALAR"
        }));

        let mat_idx = mat_id_to_idx.get(&m.material_id).copied().unwrap_or(0);
        meshes_json.push(json!({
            "name": m.name,
            "primitives": [{
                "attributes": {
                    "POSITION": p_acc,
                    "NORMAL": n_acc,
                    "TANGENT": t_acc,
                    "TEXCOORD_0": u_acc
                },
                "indices": i_acc,
                "material": mat_idx
            }]
        }));
        nodes_json.push(json!({ "name": m.name, "mesh": i }));
        root_indices.push(i);
    }

    let bin_name = format!("{stem}.bin");
    let buffers_json = if as_glb {
        vec![json!({ "byteLength": bin.len() })]
    } else {
        fs::write(dir.join(&bin_name), &bin).map_err(|e| format!("Failed writing .bin: {e}"))?;
        vec![json!({ "uri": bin_name, "byteLength": bin.len() })]
    };

    let mut root = json!({
        "asset": { "version": "2.0", "generator": "Rf3D v0.1.0" },
        "scene": 0,
        "scenes": [{ "nodes": root_indices }],
        "nodes": nodes_json,
        "meshes": meshes_json,
        "materials": materials_json,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": buffers_json
    });
    if !images_json.is_empty() {
        root["images"] = json!(images_json);
        root["textures"] = json!(textures_json);
    }

    let mut json_bytes = serde_json::to_vec(&root).map_err(|e| e.to_string())?;
    if as_glb {
        pad4(&mut json_bytes, 0x20);
        pad4(&mut bin, 0x00);
        let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(&0x46546C67u32.to_le_bytes()); // "glTF"
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // "JSON"
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes()); // "BIN\0"
        glb.extend_from_slice(&bin);
        fs::write(path, &glb).map_err(|e| format!("Failed writing GLB: {e}"))?;
        Ok(format!(
            "Exported GLB ({} parts, {:.2} MB)",
            meshes.len(),
            glb.len() as f32 / (1024.0 * 1024.0)
        ))
    } else {
        fs::write(path, &json_bytes).map_err(|e| format!("Failed writing glTF: {e}"))?;
        Ok(format!("Exported glTF + .bin ({} parts)", meshes.len()))
    }
}

fn write_obj_mtl(
    meshes: &[ExportMesh],
    ordered_mat_ids: &[u32],
    mat_map: &HashMap<u32, BakedMatMaps>,
    path: &Path,
    options: &ExportOptions,
) -> Result<String, String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("rf3d_export");
    let mtl_name = format!("{stem}.mtl");

    let mut mtl = String::from("# Exported by Rf3D\n\n");
    for (mi, &mat_id) in ordered_mat_ids.iter().enumerate() {
        let bm = &mat_map[&mat_id];
        let safe_name = bm.name.replace(' ', "_");
        mtl.push_str(&format!("newmtl {safe_name}\n"));
        mtl.push_str(&format!(
            "Kd {:.4} {:.4} {:.4}\n",
            bm.albedo_factor[0], bm.albedo_factor[1], bm.albedo_factor[2]
        ));
        mtl.push_str(&format!("Pr {:.4}\n", bm.roughness_factor));
        mtl.push_str(&format!("Pm {:.4}\n", bm.metallic_factor));
        if let Some(ref png) = bm.albedo_png {
            let fn_ = format!("{stem}_mat{mi}_albedo.png");
            let _ = fs::write(dir.join(&fn_), png);
            mtl.push_str(&format!("map_Kd {fn_}\n"));
        }
        if let Some(ref png) = bm.roughness_png {
            let fn_ = format!("{stem}_mat{mi}_roughness.png");
            let _ = fs::write(dir.join(&fn_), png);
            mtl.push_str(&format!("map_Pr {fn_}\n"));
        }
        if let Some(ref png) = bm.metallic_png {
            let fn_ = format!("{stem}_mat{mi}_metallic.png");
            let _ = fs::write(dir.join(&fn_), png);
            mtl.push_str(&format!("map_Pm {fn_}\n"));
        }
        if let Some(ref png) = bm.normal_png {
            let fn_ = format!("{stem}_mat{mi}_normal.png");
            let _ = fs::write(dir.join(&fn_), png);
            mtl.push_str(&format!("bump {fn_}\n"));
        }
        mtl.push('\n');
    }
    fs::write(dir.join(&mtl_name), mtl).map_err(|e| format!("Failed writing MTL: {e}"))?;

    let mut obj = format!("# Exported by Rf3D (Unity ready: {})\nmtllib {mtl_name}\n\n", options.unity_ready);
    let mut v_off = 1usize;
    for m in meshes {
        let safe_obj = m.name.replace(' ', "_");
        obj.push_str(&format!("o {safe_obj}\n"));
        if let Some(bm) = mat_map.get(&m.material_id) {
            obj.push_str(&format!("usemtl {}\n", bm.name.replace(' ', "_")));
        }
        for p in &m.positions {
            obj.push_str(&format!("v {:.5} {:.5} {:.5}\n", p[0], p[1], p[2]));
        }
        for uv in &m.uvs {
            // Standard OBJ stores V upward.
            obj.push_str(&format!("vt {:.5} {:.5}\n", uv[0], 1.0 - uv[1]));
        }
        for n in &m.normals {
            obj.push_str(&format!("vn {:.5} {:.5} {:.5}\n", n[0], n[1], n[2]));
        }
        for tri in m.indices.chunks_exact(3) {
            let a = tri[0] as usize + v_off;
            let b = tri[1] as usize + v_off;
            let c = tri[2] as usize + v_off;
            obj.push_str(&format!("f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}\n"));
        }
        v_off += m.positions.len();
        obj.push('\n');
    }
    fs::write(path, obj).map_err(|e| format!("Failed writing OBJ: {e}"))?;
    Ok(format!("Exported OBJ + MTL ({} parts)", meshes.len()))
}
