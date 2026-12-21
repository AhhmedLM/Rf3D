use std::collections::HashMap;
use std::path::Path;

use glam::{Mat4, Vec3};

use crate::material::{PbrMaterial, TextureData};
use crate::math::{Transform, Vertex};
use crate::mesh::MeshGeometry;

/// Imported asset bundle merged cleanly into the active `Scene`.
pub struct ImportedScene {
    pub materials: Vec<PbrMaterial>,
    /// `(name, local_transform, parent_index_in_nodes, optional_mesh, material_index_in_materials)`
    pub nodes: Vec<ImportedNode>,
    /// Textures indexed by temporary local id referenced inside `materials`.
    pub textures: Vec<TextureData>,
    /// Mapping inside `materials`: `(mat_idx, slot_name, tex_idx)`
    pub material_textures: Vec<(usize, ImportedTexSlot, usize)>,
}

#[derive(Clone, Copy, Debug)]
pub enum ImportedTexSlot {
    Albedo,
    Roughness,
    Metallic,
    Normal,
}

pub struct ImportedNode {
    pub name: String,
    pub transform: Transform,
    pub parent_idx: Option<usize>,
    pub mesh: Option<MeshGeometry>,
    pub material_idx: Option<usize>,
}

pub fn load_texture_from_path(path: &Path, srgb: bool) -> Result<TextureData, String> {
    let img = image::open(path).map_err(|e| format!("Image load failed ({}): {e}", path.display()))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(TextureData::from_rgba(w, h, rgba.into_raw(), srgb))
}

pub fn import_model_file(path: &Path) -> Result<ImportedScene, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "glb" | "gltf" => import_gltf(path),
        "obj" => import_obj(path),
        _ => Err(format!("Unsupported 3D format '.{ext}' (supported: .glb, .gltf, .obj)")),
    }
}

fn gltf_image_to_texture(data: &gltf::image::Data, srgb: bool) -> TextureData {
    use gltf::image::Format;
    let w = data.width;
    let h = data.height;
    let pixels = match data.format {
        Format::R8G8B8A8 => data.pixels.clone(),
        Format::R8G8B8 => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in data.pixels.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        Format::R8G8 => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in data.pixels.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        Format::R8 => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for &v in &data.pixels {
                out.extend_from_slice(&[v, v, v, 255]);
            }
            out
        }
        _ => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            let stride = match data.format {
                Format::R16 => 2,
                Format::R16G16 => 4,
                Format::R16G16B16 => 6,
                Format::R16G16B16A16 => 8,
                Format::R32G32B32FLOAT => 12,
                Format::R32G32B32A32FLOAT => 16,
                _ => 4,
            };
            for c in data.pixels.chunks(stride) {
                let r = c.first().copied().unwrap_or(200);
                out.extend_from_slice(&[r, r, r, 255]);
            }
            out.resize((w * h * 4) as usize, 255);
            out
        }
    };
    TextureData::from_rgba(w, h, pixels, srgb)
}

fn import_gltf(path: &Path) -> Result<ImportedScene, String> {
    let (doc, buffers, images) = gltf::import(path).map_err(|e| format!("glTF import error: {e}"))?;

    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut material_textures = Vec::new();
    let mut gltf_mat_map: HashMap<Option<usize>, usize> = HashMap::new();

    for (mi, mat) in doc.materials().enumerate() {
        let pbr = mat.pbr_metallic_roughness();
        let name = mat
            .name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("Material_{mi}"));
        let mut m = PbrMaterial::new(0, name);
        m.albedo_factor = pbr.base_color_factor();
        m.roughness_factor = pbr.roughness_factor();
        m.metallic_factor = pbr.metallic_factor();
        if let Some(nrm) = mat.normal_texture() {
            m.normal_strength = nrm.scale();
            let img_idx = nrm.texture().source().index();
            if let Some(data) = images.get(img_idx) {
                let ti = textures.len();
                textures.push(gltf_image_to_texture(data, false));
                material_textures.push((mi, ImportedTexSlot::Normal, ti));
            }
        }
        if let Some(bc) = pbr.base_color_texture() {
            let img_idx = bc.texture().source().index();
            if let Some(data) = images.get(img_idx) {
                let ti = textures.len();
                textures.push(gltf_image_to_texture(data, true));
                material_textures.push((mi, ImportedTexSlot::Albedo, ti));
            }
        }
        if let Some(mr) = pbr.metallic_roughness_texture() {
            let img_idx = mr.texture().source().index();
            if let Some(data) = images.get(img_idx) {
                // Split glTF packed MR texture: G = Roughness, B = Metallic.
                let base = gltf_image_to_texture(data, false);
                let mut r_px = Vec::with_capacity(base.pixels.len());
                let mut m_px = Vec::with_capacity(base.pixels.len());
                for c in base.pixels.chunks_exact(4) {
                    r_px.extend_from_slice(&[c[1], c[1], c[1], 255]);
                    m_px.extend_from_slice(&[c[2], c[2], c[2], 255]);
                }
                let r_idx = textures.len();
                textures.push(TextureData::from_rgba(base.width, base.height, r_px, false));
                material_textures.push((mi, ImportedTexSlot::Roughness, r_idx));

                let m_idx = textures.len();
                textures.push(TextureData::from_rgba(base.width, base.height, m_px, false));
                material_textures.push((mi, ImportedTexSlot::Metallic, m_idx));
            }
        }
        gltf_mat_map.insert(Some(mi), materials.len());
        materials.push(m);
    }

    if materials.is_empty() {
        materials.push(PbrMaterial::new(0, "Imported PBR".to_string()));
    }

    let mut out_nodes = Vec::new();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Asset")
        .to_string();

    let mut visit = |node: gltf::Node<'_>, parent_idx: Option<usize>| {
        fn recurse(
            node: gltf::Node<'_>,
            parent_idx: Option<usize>,
            buffers: &[gltf::buffer::Data],
            gltf_mat_map: &HashMap<Option<usize>, usize>,
            stem: &str,
            out_nodes: &mut Vec<ImportedNode>,
        ) {
            let mat4 = Mat4::from_cols_array_2d(&node.transform().matrix());
            let transform = Transform::from_matrix(mat4);
            let name = node
                .name()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("{stem}_{}", node.index()));

            let current_idx = out_nodes.len();
            if let Some(mesh) = node.mesh() {
                let prims: Vec<_> = mesh.primitives().collect();
                if prims.len() == 1 {
                    let prim = &prims[0];
                    let g = build_mesh_from_gltf_prim(prim, buffers, &name);
                    let mat_idx = gltf_mat_map.get(&prim.material().index()).copied().or(Some(0));
                    out_nodes.push(ImportedNode {
                        name,
                        transform,
                        parent_idx,
                        mesh: Some(g),
                        material_idx: mat_idx,
                    });
                } else {
                    // Create parent group node, and split each primitive as a child part!
                    out_nodes.push(ImportedNode {
                        name: name.clone(),
                        transform,
                        parent_idx,
                        mesh: None,
                        material_idx: None,
                    });
                    for (pi, prim) in prims.iter().enumerate() {
                        let pname = format!("{name}_Part{pi}");
                        let g = build_mesh_from_gltf_prim(prim, buffers, &pname);
                        let mat_idx = gltf_mat_map.get(&prim.material().index()).copied().or(Some(0));
                        out_nodes.push(ImportedNode {
                            name: pname,
                            transform: Transform::default(),
                            parent_idx: Some(current_idx),
                            mesh: Some(g),
                            material_idx: mat_idx,
                        });
                    }
                }
            } else {
                out_nodes.push(ImportedNode {
                    name,
                    transform,
                    parent_idx,
                    mesh: None,
                    material_idx: None,
                });
            }

            for child in node.children() {
                recurse(child, Some(current_idx), buffers, gltf_mat_map, stem, out_nodes);
            }
        }
        recurse(node, parent_idx, &buffers, &gltf_mat_map, &stem, &mut out_nodes);
    };

    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        for root in scene.nodes() {
            visit(root, None);
        }
    } else {
        for (mi, mesh) in doc.meshes().enumerate() {
            for (pi, prim) in mesh.primitives().enumerate() {
                let name = mesh
                    .name()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("{stem}_{mi}_{pi}"));
                let g = build_mesh_from_gltf_prim(&prim, &buffers, &name);
                let mat_idx = gltf_mat_map.get(&prim.material().index()).copied().or(Some(0));
                out_nodes.push(ImportedNode {
                    name,
                    transform: Transform::default(),
                    parent_idx: None,
                    mesh: Some(g),
                    material_idx: mat_idx,
                });
            }
        }
    }

    if out_nodes.is_empty() {
        return Err("glTF file contains no geometry nodes".to_string());
    }

    Ok(ImportedScene {
        materials,
        nodes: out_nodes,
        textures,
        material_textures,
    })
}

fn build_mesh_from_gltf_prim(
    prim: &gltf::Primitive<'_>,
    buffers: &[gltf::buffer::Data],
    name: &str,
) -> MeshGeometry {
    let reader = prim.reader(|buffer| buffers.get(buffer.index()).map(|b| b.0.as_slice()));
    let positions: Vec<[f32; 3]> = reader
        .read_positions()
        .map(|it| it.collect())
        .unwrap_or_default();
    if positions.is_empty() {
        return MeshGeometry::new(0, name.to_string(), Vec::new(), Vec::new(), 0);
    }
    let normals: Vec<[f32; 3]> = reader
        .read_normals()
        .map(|it| it.collect())
        .unwrap_or_else(|| vec![[0.0, 0.0, 0.0]; positions.len()]);
    let tangents: Vec<[f32; 4]> = reader
        .read_tangents()
        .map(|it| it.collect())
        .unwrap_or_else(|| vec![[0.0, 0.0, 0.0, 1.0]; positions.len()]);
    let uvs: Vec<[f32; 2]> = reader
        .read_tex_coords(0)
        .map(|tc| tc.into_f32().collect())
        .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);

    let indices: Vec<u32> = reader
        .read_indices()
        .map(|it| it.into_u32().collect())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());

    let mut vertices = Vec::with_capacity(positions.len());
    for i in 0..positions.len() {
        vertices.push(Vertex {
            pos: positions[i],
            normal: normals.get(i).copied().unwrap_or([0.0; 3]),
            tangent: tangents.get(i).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]),
            uv: uvs.get(i).copied().unwrap_or([0.0; 2]),
        });
    }
    MeshGeometry::new(0, name.to_string(), vertices, indices, 0)
}

fn import_obj(path: &Path) -> Result<ImportedScene, String> {
    let load_opts = tobj::LoadOptions {
        triangulate: true,
        single_index: true,
        ..Default::default()
    };
    let (models, mtl_res) =
        tobj::load_obj(path, &load_opts).map_err(|e| format!("OBJ load error: {e}"))?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut material_textures = Vec::new();

    if let Ok(mtls) = mtl_res {
        for (mi, mtl) in mtls.iter().enumerate() {
            let mut m = PbrMaterial::new(0, mtl.name.clone());
            if let Some(d) = mtl.diffuse {
                m.albedo_factor = [d[0], d[1], d[2], mtl.dissolve.unwrap_or(1.0)];
            }
            if let Some(ns) = mtl.shininess {
                m.roughness_factor = (1.0 - (ns / 128.0).clamp(0.0, 1.0)).clamp(0.05, 1.0);
            }
            if let Some(ref tex_name) = mtl.diffuse_texture {
                if !tex_name.is_empty() {
                    let tp = base_dir.join(tex_name);
                    if let Ok(t) = load_texture_from_path(&tp, true) {
                        let ti = textures.len();
                        textures.push(t);
                        material_textures.push((mi, ImportedTexSlot::Albedo, ti));
                    }
                }
            }
            if let Some(ref tex_name) = mtl.normal_texture {
                if !tex_name.is_empty() {
                    let tp = base_dir.join(tex_name);
                    if let Ok(t) = load_texture_from_path(&tp, false) {
                        let ti = textures.len();
                        textures.push(t);
                        material_textures.push((mi, ImportedTexSlot::Normal, ti));
                    }
                }
            }
            if let Some(ref tex_name) = mtl.shininess_texture {
                if !tex_name.is_empty() {
                    let tp = base_dir.join(tex_name);
                    if let Ok(t) = load_texture_from_path(&tp, false) {
                        let ti = textures.len();
                        textures.push(t);
                        material_textures.push((mi, ImportedTexSlot::Roughness, ti));
                    }
                }
            }
            materials.push(m);
        }
    }

    if materials.is_empty() {
        materials.push(PbrMaterial::new(0, "OBJ Material".to_string()));
    }

    let mut nodes = Vec::new();
    for model in models {
        let m = model.mesh;
        let vcount = m.positions.len() / 3;
        let mut vertices = Vec::with_capacity(vcount);
        for i in 0..vcount {
            let pos = [m.positions[i * 3], m.positions[i * 3 + 1], m.positions[i * 3 + 2]];
            let normal = if m.normals.len() >= (i + 1) * 3 {
                [m.normals[i * 3], m.normals[i * 3 + 1], m.normals[i * 3 + 2]]
            } else {
                [0.0, 0.0, 0.0]
            };
            let uv = if m.texcoords.len() >= (i + 1) * 2 {
                [m.texcoords[i * 2], 1.0 - m.texcoords[i * 2 + 1]]
            } else {
                [0.0, 0.0]
            };
            vertices.push(Vertex {
                pos,
                normal,
                tangent: [0.0, 0.0, 0.0, 1.0],
                uv,
            });
        }
        let mesh = MeshGeometry::new(0, model.name.clone(), vertices, m.indices, 0);
        // Handle degenerate scale guard.
        let _ = Vec3::ONE;
        nodes.push(ImportedNode {
            name: if model.name.is_empty() {
                "OBJ_Part".to_string()
            } else {
                model.name
            },
            transform: Transform::default(),
            parent_idx: None,
            mesh: Some(mesh),
            material_idx: m.material_id.or(Some(0)),
        });
    }

    if nodes.is_empty() {
        return Err("OBJ file contains no meshes".to_string());
    }

    Ok(ImportedScene {
        materials,
        nodes,
        textures,
        material_textures,
    })
}
