use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec2;
use xatlas_rs::{ChartOptions, MeshDecl, PackOptions, Xatlas};

use crate::material::{dilate_uv_seams, PaintChannel, PbrMaterial, TextureData, TextureId, UvCoverageMask};
use crate::math::Vertex;
use crate::mesh::{compute_tangents, sanitize_mesh, FaceGroup, MeshGeometry};
use crate::scene::{NodeId, Scene};

pub struct AtlasBakeResult {
    pub material_id: u32,
    pub updated_meshes: Vec<(NodeId, MeshGeometry)>,
    pub atlas_size: u32,
    pub albedo: TextureData,
    pub roughness: TextureData,
    pub metallic: TextureData,
    pub normal: TextureData,
}

/// Bakes multiple materials / FaceGroups across one or more scene nodes into a SINGLE
/// non-overlapping PBR Texture Atlas (`Albedo`, `Roughness`, `Metallic`, `Normal`)
/// with UV seam dilation padding.
pub fn bake_material_atlas(
    scene: &mut Scene,
    target_nodes: &[NodeId],
    atlas_size: u32,
    padding: u32,
) -> Result<AtlasBakeResult, String> {
    if target_nodes.is_empty() {
        return Err("Select at least one object to bake into an atlas".to_string());
    }
    let size = atlas_size.clamp(256, 4096);

    // Ensure any pending paint layers are composited first.
    let mat_ids: Vec<u32> = scene.materials.keys().copied().collect();
    for mid in mat_ids {
        if let Some(m) = scene.materials.get_mut(&mid) {
            m.composite_all_dirty(&mut scene.textures);
        }
    }

    let mut atlas = Xatlas::new();
    let mut node_meshes: Vec<(NodeId, MeshGeometry)> = Vec::new();
    for &nid in target_nodes {
        let Some(node) = scene.nodes.get(&nid.0) else { continue };
        let Some(ref mesh_arc) = node.mesh else { continue };
        let mesh = mesh_arc.as_ref().clone();
        let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.pos).collect();
        let normals: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.normal).collect();
        let uvs: Vec<[f32; 2]> = mesh.vertices.iter().map(|v| v.uv).collect();
        let face_mats: Vec<u32> = mesh
            .face_group_ids
            .iter()
            .map(|&gid| {
                mesh.group_by_id(gid)
                    .map(|g| g.material_id)
                    .unwrap_or(node.material_id)
            })
            .collect();
        atlas
            .add_mesh(
                &MeshDecl {
                    positions: &positions,
                    normals: Some(&normals),
                    uvs: if mesh.has_valid_uvs { Some(&uvs) } else { None },
                    indices: &mesh.indices,
                    face_materials: Some(&face_mats),
                    face_ignore: None,
                },
                target_nodes.len() as u32,
            )
            .map_err(|e| e.to_string())?;
        node_meshes.push((nid, mesh));
    }

    if node_meshes.is_empty() {
        return Err("No valid meshes found to bake".to_string());
    }

    atlas.generate(
        &ChartOptions::default(),
        &PackOptions {
            padding,
            resolution: size,
            bilinear: true,
            rotate_charts: true,
            rotate_charts_to_axis: true,
            ..Default::default()
        },
    );

    if atlas.width() == 0 || atlas.height() == 0 {
        return Err("Atlas packing failed".to_string());
    }

    let mut albedo = TextureData::solid(size, size, [190, 190, 195, 255], true);
    let mut roughness = TextureData::solid(size, size, [128, 128, 128, 255], false);
    let mut metallic = TextureData::solid(size, size, [0, 0, 0, 255], false);
    let mut normal = TextureData::solid(size, size, [128, 128, 255, 255], false);
    let mut mask = UvCoverageMask {
        width: size,
        height: size,
        covered: vec![0u8; (size as usize) * (size as usize)],
    };

    // Snapshot texture arcs for fast lock-free bilinear sampling during rasterization.
    let tex_snapshot: HashMap<u32, Arc<TextureData>> = scene
        .textures
        .textures
        .iter()
        .map(|(&k, v)| (k, Arc::clone(v)))
        .collect();

    let packed_meshes = atlas.meshes();
    let mut updated_meshes = Vec::with_capacity(node_meshes.len());

    // Create unified material slot.
    let unified_mat_id = {
        let mut m = PbrMaterial::new(0, "Unified Atlas".to_string());
        m.albedo_factor = [1.0, 1.0, 1.0, 1.0];
        m.roughness_factor = 1.0;
        m.metallic_factor = 1.0;
        m.paint_resolution = size;
        scene.insert_material(m)
    };

    for (mi, (nid, mut src_mesh)) in node_meshes.into_iter().enumerate() {
        let am = &packed_meshes[mi];
        let node_mat_id = scene.nodes.get(&nid.0).map(|n| n.material_id).unwrap_or(0);

        let mut new_verts = Vec::with_capacity(am.vertices.len());
        for av in &am.vertices {
            let sv = src_mesh.vertices.get(av.xref as usize).copied().unwrap_or_default();
            let dst_uv = atlas.normalize_uv(av.uv);
            new_verts.push(Vertex {
                pos: sv.pos,
                normal: sv.normal,
                tangent: [0.0, 0.0, 0.0, 1.0],
                uv: dst_uv,
            });
        }

        // Rasterize every triangle from its source material/UV into the unified atlas maps.
        for (ti, tri) in am.indices.chunks_exact(3).enumerate() {
            let i0 = tri[0] as usize;
            let i1 = tri[1] as usize;
            let i2 = tri[2] as usize;

            let xref0 = am.vertices[i0].xref as usize;
            let xref1 = am.vertices[i1].xref as usize;
            let xref2 = am.vertices[i2].xref as usize;

            let suv0 = Vec2::from(src_mesh.vertices.get(xref0).map(|v| v.uv).unwrap_or([0.0; 2]));
            let suv1 = Vec2::from(src_mesh.vertices.get(xref1).map(|v| v.uv).unwrap_or([0.0; 2]));
            let suv2 = Vec2::from(src_mesh.vertices.get(xref2).map(|v| v.uv).unwrap_or([0.0; 2]));

            let duv0 = Vec2::from(new_verts[i0].uv);
            let duv1 = Vec2::from(new_verts[i1].uv);
            let duv2 = Vec2::from(new_verts[i2].uv);

            let mat_id = src_mesh
                .face_group_ids
                .get(ti)
                .and_then(|&gid| src_mesh.group_by_id(gid).map(|g| g.material_id))
                .unwrap_or(node_mat_id);
            let mat = scene
                .materials
                .get(&mat_id)
                .or_else(|| scene.materials.get(&0));

            let Some(mat) = mat else { continue };
            let alb_tex = mat.active_texture_id(PaintChannel::Albedo).and_then(|id| tex_snapshot.get(&id.0));
            let rgh_tex = mat.active_texture_id(PaintChannel::Roughness).and_then(|id| tex_snapshot.get(&id.0));
            let met_tex = mat.active_texture_id(PaintChannel::Metallic).and_then(|id| tex_snapshot.get(&id.0));
            let nrm_tex = mat.normal_map.and_then(|id| tex_snapshot.get(&id.0));

            rasterize_triangle_pbr(
                size,
                duv0,
                duv1,
                duv2,
                suv0,
                suv1,
                suv2,
                mat,
                alb_tex.map(|a| a.as_ref()),
                rgh_tex.map(|a| a.as_ref()),
                met_tex.map(|a| a.as_ref()),
                nrm_tex.map(|a| a.as_ref()),
                &mut albedo,
                &mut roughness,
                &mut metallic,
                &mut normal,
                &mut mask,
            );
        }

        src_mesh.backup_uvs_if_needed();
        src_mesh.vertices = new_verts;
        src_mesh.indices = am.indices.clone();
        src_mesh.face_group_ids = vec![0; src_mesh.indices.len() / 3];
        src_mesh.groups = vec![FaceGroup {
            id: 0,
            name: "Atlas".to_string(),
            color: [0.45, 0.78, 0.96],
            material_id: unified_mat_id,
        }];
        sanitize_mesh(&mut src_mesh);
        compute_tangents(&mut src_mesh.vertices, &src_mesh.indices);
        src_mesh.has_valid_uvs = true;
        src_mesh.has_overlapping_uvs = false;
        src_mesh.bump_revision();
        updated_meshes.push((nid, src_mesh));
    }

    // Dilate UV chart borders across all 4 baked maps to prevent seam cracks.
    let full = [0, 0, size, size];
    let pad = padding.clamp(2, 12);
    dilate_uv_seams(&mut albedo, &mask, full, pad);
    dilate_uv_seams(&mut roughness, &mask, full, pad);
    dilate_uv_seams(&mut metallic, &mask, full, pad);
    dilate_uv_seams(&mut normal, &mask, full, pad);

    let alb_id: TextureId = scene.textures.insert(albedo.clone());
    let rgh_id: TextureId = scene.textures.insert(roughness.clone());
    let met_id: TextureId = scene.textures.insert(metallic.clone());
    let nrm_id: TextureId = scene.textures.insert(normal.clone());

    if let Some(m) = scene.materials.get_mut(&unified_mat_id) {
        m.albedo_map = Some(alb_id);
        m.roughness_map = Some(rgh_id);
        m.metallic_map = Some(met_id);
        m.normal_map = Some(nrm_id);
        m.bump_revision();
    }

    Ok(AtlasBakeResult {
        material_id: unified_mat_id,
        updated_meshes,
        atlas_size: size,
        albedo,
        roughness,
        metallic,
        normal,
    })
}

#[allow(clippy::too_many_arguments)]
fn rasterize_triangle_pbr(
    size: u32,
    d0: Vec2,
    d1: Vec2,
    d2: Vec2,
    s0: Vec2,
    s1: Vec2,
    s2: Vec2,
    mat: &PbrMaterial,
    alb_tex: Option<&TextureData>,
    rgh_tex: Option<&TextureData>,
    met_tex: Option<&TextureData>,
    nrm_tex: Option<&TextureData>,
    out_alb: &mut TextureData,
    out_rgh: &mut TextureData,
    out_met: &mut TextureData,
    out_nrm: &mut TextureData,
    mask: &mut UvCoverageMask,
) {
    let sf = size as f32;
    let p0 = d0 * sf;
    let p1 = d1 * sf;
    let p2 = d2 * sf;

    let min_x = p0.x.min(p1.x).min(p2.x).floor().max(0.0) as i32;
    let max_x = p0.x.max(p1.x).max(p2.x).ceil().min((size - 1) as f32) as i32;
    let min_y = p0.y.min(p1.y).min(p2.y).floor().max(0.0) as i32;
    let max_y = p0.y.max(p1.y).max(p2.y).ceil().min((size - 1) as f32) as i32;

    let denom = (p1.y - p2.y) * (p0.x - p2.x) + (p2.x - p1.x) * (p0.y - p2.y);
    if denom.abs() < 1e-6 {
        return;
    }
    let inv_d = 1.0 / denom;

    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let b0 = ((p1.y - p2.y) * (px - p2.x) + (p2.x - p1.x) * (py - p2.y)) * inv_d;
            let b1 = ((p2.y - p0.y) * (px - p2.x) + (p0.x - p2.x) * (py - p2.y)) * inv_d;
            let b2 = 1.0 - b0 - b1;
            if b0 < -0.005 || b1 < -0.005 || b2 < -0.005 {
                continue;
            }
            let suv = s0 * b0 + s1 * b1 + s2 * b2;
            let tu = suv.x * mat.uv_scale[0] + mat.uv_offset[0];
            let tv = suv.y * mat.uv_scale[1] + mat.uv_offset[1];

            let alb = if let Some(t) = alb_tex {
                let s = t.sample_bilinear(tu, tv);
                // If composited layer already baked factor, don't double-multiply when present.
                let mul = if mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Albedo) {
                    [1.0, 1.0, 1.0]
                } else {
                    [mat.albedo_factor[0], mat.albedo_factor[1], mat.albedo_factor[2]]
                };
                [
                    (s[0] * mul[0]).clamp(0.0, 1.0),
                    (s[1] * mul[1]).clamp(0.0, 1.0),
                    (s[2] * mul[2]).clamp(0.0, 1.0),
                ]
            } else {
                [mat.albedo_factor[0], mat.albedo_factor[1], mat.albedo_factor[2]]
            };

            let rgh = if let Some(t) = rgh_tex {
                let s = t.sample_bilinear(tu, tv);
                if mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Roughness) {
                    s[0]
                } else {
                    s[1] * mat.roughness_factor
                }
            } else {
                mat.roughness_factor
            }
            .clamp(0.0, 1.0);

            let met = if let Some(t) = met_tex {
                let s = t.sample_bilinear(tu, tv);
                if mat.paint_layers.iter().any(|l| l.visible && l.channel == PaintChannel::Metallic) {
                    s[0]
                } else {
                    s[2] * mat.metallic_factor
                }
            } else {
                mat.metallic_factor
            }
            .clamp(0.0, 1.0);

            let nrm = if let Some(t) = nrm_tex {
                let s = t.sample_bilinear(tu, tv);
                [s[0], s[1], s[2]]
            } else {
                [0.5, 0.5, 1.0]
            };

            let ux = x as u32;
            let uy = y as u32;
            out_alb.set_pixel(ux, uy, [(alb[0] * 255.0) as u8, (alb[1] * 255.0) as u8, (alb[2] * 255.0) as u8, 255]);
            let rv = (rgh * 255.0) as u8;
            out_rgh.set_pixel(ux, uy, [rv, rv, rv, 255]);
            let mv = (met * 255.0) as u8;
            out_met.set_pixel(ux, uy, [mv, mv, mv, 255]);
            out_nrm.set_pixel(ux, uy, [(nrm[0] * 255.0) as u8, (nrm[1] * 255.0) as u8, (nrm[2] * 255.0) as u8, 255]);
            mask.covered[uy as usize * size as usize + ux as usize] = 1;
        }
    }
}
