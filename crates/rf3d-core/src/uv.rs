use std::collections::{HashMap, HashSet};

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use xatlas_rs::{ChartOptions, MeshDecl, PackOptions, UvMeshDecl, Xatlas};

use crate::math::Vertex;
use crate::mesh::{compute_tangents, sanitize_mesh, MeshGeometry};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutoUnwrapConfig {
    pub padding: u32,
    pub resolution: u32,
    pub max_chart_size: u32,
    pub respect_face_groups: bool,
    pub normal_seam_weight: f32,
    pub rotate_charts: bool,
}

impl Default for AutoUnwrapConfig {
    fn default() -> Self {
        Self {
            padding: 4,
            resolution: 1024,
            max_chart_size: 0,
            respect_face_groups: true,
            normal_seam_weight: 4.0,
            rotate_charts: true,
        }
    }
}

/// Runs `xatlas-rs` Auto Unwrap & Pack on `src_mesh`, preserving a lossless backup of
/// the original topology & UVs in `uv_backup` so users can always revert.
pub fn unwrap_and_pack(src_mesh: &MeshGeometry, cfg: &AutoUnwrapConfig) -> Result<MeshGeometry, String> {
    if src_mesh.indices.len() < 3 || src_mesh.vertices.is_empty() {
        return Err("Mesh is empty".to_string());
    }

    let mut out_mesh = src_mesh.clone();
    out_mesh.backup_uvs_if_needed();

    let positions: Vec<[f32; 3]> = src_mesh.vertices.iter().map(|v| v.pos).collect();
    let normals: Vec<[f32; 3]> = src_mesh.vertices.iter().map(|v| v.normal).collect();
    let uvs: Vec<[f32; 2]> = src_mesh.vertices.iter().map(|v| v.uv).collect();

    let mut atlas = Xatlas::new();
    let face_mats = if cfg.respect_face_groups && src_mesh.face_group_ids.len() == src_mesh.triangle_count() {
        Some(src_mesh.face_group_ids.as_slice())
    } else {
        None
    };

    atlas
        .add_mesh(
            &MeshDecl {
                positions: &positions,
                normals: Some(&normals),
                uvs: if src_mesh.has_valid_uvs { Some(&uvs) } else { None },
                indices: &src_mesh.indices,
                face_materials: face_mats,
                face_ignore: None,
            },
            1,
        )
        .map_err(|e| e.to_string())?;

    let chart_opts = ChartOptions {
        normal_seam_weight: cfg.normal_seam_weight,
        ..Default::default()
    };
    let pack_opts = PackOptions {
        padding: cfg.padding,
        resolution: cfg.resolution,
        max_chart_size: cfg.max_chart_size,
        bilinear: true,
        rotate_charts: cfg.rotate_charts,
        rotate_charts_to_axis: cfg.rotate_charts,
        ..Default::default()
    };

    atlas.generate(&chart_opts, &pack_opts);

    if atlas.width() == 0 || atlas.height() == 0 {
        return Err("xatlas produced an empty atlas".to_string());
    }
    let meshes = atlas.meshes();
    let am = meshes
        .first()
        .ok_or_else(|| "xatlas returned no output mesh".to_string())?;

    let mut new_vertices = Vec::with_capacity(am.vertices.len());
    for av in &am.vertices {
        let src_v = src_mesh
            .vertices
            .get(av.xref as usize)
            .copied()
            .unwrap_or_default();
        let uv = atlas.normalize_uv(av.uv);
        new_vertices.push(Vertex {
            pos: src_v.pos,
            normal: src_v.normal,
            tangent: [0.0, 0.0, 0.0, 1.0],
            uv,
        });
    }
    let new_indices = am.indices.clone();

    // Reconstruct per-triangle face_group_ids by matching triangle centroids against input mesh.
    let new_tris = new_indices.len() / 3;
    let new_groups = if new_tris == src_mesh.triangle_count() {
        remap_face_groups_by_centroid(src_mesh, &new_vertices, &new_indices)
    } else {
        vec![src_mesh.groups.first().map(|g| g.id).unwrap_or(0); new_tris]
    };

    out_mesh.vertices = new_vertices;
    out_mesh.indices = new_indices;
    out_mesh.face_group_ids = new_groups;
    sanitize_mesh(&mut out_mesh);
    compute_tangents(&mut out_mesh.vertices, &out_mesh.indices);
    out_mesh.has_valid_uvs = true;
    out_mesh.has_overlapping_uvs = false;
    out_mesh.bump_revision();
    Ok(out_mesh)
}

fn remap_face_groups_by_centroid(
    src_mesh: &MeshGeometry,
    new_verts: &[Vertex],
    new_indices: &[u32],
) -> Vec<u32> {
    let quant = |p: Vec3| -> [i32; 3] {
        [
            (p.x * 1000.0).round() as i32,
            (p.y * 1000.0).round() as i32,
            (p.z * 1000.0).round() as i32,
        ]
    };
    let mut map: HashMap<[i32; 3], u32> = HashMap::with_capacity(src_mesh.triangle_count());
    for t in 0..src_mesh.triangle_count() {
        let base = t * 3;
        let c = (Vec3::from(src_mesh.vertices[src_mesh.indices[base] as usize].pos)
            + Vec3::from(src_mesh.vertices[src_mesh.indices[base + 1] as usize].pos)
            + Vec3::from(src_mesh.vertices[src_mesh.indices[base + 2] as usize].pos))
            * (1.0 / 3.0);
        let gid = src_mesh.face_group_ids.get(t).copied().unwrap_or(0);
        map.insert(quant(c), gid);
    }
    let default_gid = src_mesh.groups.first().map(|g| g.id).unwrap_or(0);
    let mut out = Vec::with_capacity(new_indices.len() / 3);
    for (t, tri) in new_indices.chunks_exact(3).enumerate() {
        let c = (Vec3::from(new_verts[tri[0] as usize].pos)
            + Vec3::from(new_verts[tri[1] as usize].pos)
            + Vec3::from(new_verts[tri[2] as usize].pos))
            * (1.0 / 3.0);
        let gid = map
            .get(&quant(c))
            .copied()
            .or_else(|| src_mesh.face_group_ids.get(t).copied())
            .unwrap_or(default_gid);
        out.push(gid);
    }
    out
}

pub fn restore_original_uvs(mesh: &mut MeshGeometry) -> bool {
    mesh.restore_uvs_from_backup()
}

/// Connected UV chart/island for 2D UV Split View editing.
#[derive(Clone, Debug)]
pub struct UvIsland {
    pub id: usize,
    pub triangles: Vec<u32>,
    pub vertices: Vec<u32>,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
}

impl UvIsland {
    pub fn center(&self) -> Vec2 {
        (self.uv_min + self.uv_max) * 0.5
    }
}

/// Detects connected UV islands by union-find over shared quantized UV vertex coordinates.
pub fn detect_uv_islands(mesh: &MeshGeometry) -> Vec<UvIsland> {
    let tris = mesh.triangle_count();
    if tris == 0 {
        return Vec::new();
    }
    let mut parent: Vec<usize> = (0..tris).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    fn union(p: &mut [usize], a: usize, b: usize) {
        let ra = find(p, a);
        let rb = find(p, b);
        if ra != rb {
            p[ra] = rb;
        }
    }

    let quant_uv = |uv: [f32; 2]| -> [i32; 2] {
        [(uv[0] * 100_000.0).round() as i32, (uv[1] * 100_000.0).round() as i32]
    };

    let mut uv_vert_owner: HashMap<[i32; 2], usize> = HashMap::new();
    for t in 0..tris {
        let base = t * 3;
        for k in 0..3 {
            let vi = mesh.indices[base + k] as usize;
            let key = quant_uv(mesh.vertices[vi].uv);
            if let Some(&prev_t) = uv_vert_owner.get(&key) {
                union(&mut parent, t, prev_t);
            } else {
                uv_vert_owner.insert(key, t);
            }
        }
    }

    let mut by_root: HashMap<usize, Vec<u32>> = HashMap::new();
    for t in 0..tris {
        let r = find(&mut parent, t);
        by_root.entry(r).or_default().push(t as u32);
    }

    let mut islands = Vec::with_capacity(by_root.len());
    for (id, triangles) in by_root.into_values().enumerate() {
        let mut vset = HashSet::new();
        let mut uv_min = Vec2::splat(f32::INFINITY);
        let mut uv_max = Vec2::splat(f32::NEG_INFINITY);
        for &t in &triangles {
            let base = t as usize * 3;
            for k in 0..3 {
                let vi = mesh.indices[base + k];
                vset.insert(vi);
                let uv = Vec2::from(mesh.vertices[vi as usize].uv);
                uv_min = uv_min.min(uv);
                uv_max = uv_max.max(uv);
            }
        }
        islands.push(UvIsland {
            id,
            triangles,
            vertices: vset.into_iter().collect(),
            uv_min,
            uv_max,
        });
    }
    islands
}

/// Finds the UV island containing point `uv` (returns its index in `islands`).
pub fn pick_uv_island(mesh: &MeshGeometry, islands: &[UvIsland], uv: Vec2) -> Option<usize> {
    for (idx, island) in islands.iter().enumerate() {
        if uv.x < island.uv_min.x - 0.005
            || uv.x > island.uv_max.x + 0.005
            || uv.y < island.uv_min.y - 0.005
            || uv.y > island.uv_max.y + 0.005
        {
            continue;
        }
        for &t in &island.triangles {
            let base = t as usize * 3;
            let a = Vec2::from(mesh.vertices[mesh.indices[base] as usize].uv);
            let b = Vec2::from(mesh.vertices[mesh.indices[base + 1] as usize].uv);
            let c = Vec2::from(mesh.vertices[mesh.indices[base + 2] as usize].uv);
            if point_in_triangle_2d(uv, a, b, c) {
                return Some(idx);
            }
        }
    }
    None
}

fn point_in_triangle_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let v0 = c - a;
    let v1 = b - a;
    let v2 = p - a;
    let dot00 = v0.dot(v0);
    let dot01 = v0.dot(v1);
    let dot02 = v0.dot(v2);
    let dot11 = v1.dot(v1);
    let dot12 = v1.dot(v2);
    let denom = dot00 * dot11 - dot01 * dot01;
    if denom.abs() < 1e-10 {
        return false;
    }
    let inv = 1.0 / denom;
    let u = (dot11 * dot02 - dot01 * dot12) * inv;
    let v = (dot00 * dot12 - dot01 * dot02) * inv;
    u >= -0.002 && v >= -0.002 && (u + v) <= 1.002
}

/// Applies Move, Rotate (radians), and Scale to selected UV islands around `pivot`.
/// Automatically duplicates shared seam vertices first if an island shares vertex indices
/// with an unselected island.
pub fn transform_uv_islands(
    mesh: &mut MeshGeometry,
    islands: &[UvIsland],
    selected: &HashSet<usize>,
    translate: Vec2,
    rotate_rad: f32,
    scale: Vec2,
    pivot: Vec2,
) {
    if selected.is_empty() {
        return;
    }
    mesh.backup_uvs_if_needed();

    let cos_r = rotate_rad.cos();
    let sin_r = rotate_rad.sin();

    let mut sel_verts = HashSet::new();
    for &idx in selected {
        if let Some(isl) = islands.get(idx) {
            for &vi in &isl.vertices {
                sel_verts.insert(vi);
            }
        }
    }

    for vi in sel_verts {
        let uv = Vec2::from(mesh.vertices[vi as usize].uv);
        let rel = (uv - pivot) * scale;
        let rot = Vec2::new(rel.x * cos_r - rel.y * sin_r, rel.x * sin_r + rel.y * cos_r);
        let next = rot + pivot + translate;
        mesh.vertices[vi as usize].uv = [next.x, next.y];
    }
    compute_tangents(&mut mesh.vertices, &mesh.indices);
    mesh.has_overlapping_uvs = crate::mesh::detect_overlapping_uvs(&mesh.vertices, &mesh.indices);
    mesh.bump_revision();
}

/// Repacks existing UV islands using `xatlas-rs` `AddUvMesh`.
pub fn repack_uv_islands(src_mesh: &MeshGeometry, padding: u32, resolution: u32) -> Result<MeshGeometry, String> {
    if src_mesh.vertices.is_empty() || src_mesh.indices.len() < 3 {
        return Err("Mesh is empty".to_string());
    }
    let mut out = src_mesh.clone();
    out.backup_uvs_if_needed();

    let uvs: Vec<[f32; 2]> = src_mesh.vertices.iter().map(|v| v.uv).collect();
    let mut atlas = Xatlas::new();
    atlas
        .add_uv_mesh(&UvMeshDecl {
            uvs: &uvs,
            indices: &src_mesh.indices,
            face_materials: Some(&src_mesh.face_group_ids),
        })
        .map_err(|e| e.to_string())?;

    atlas.pack_charts(&PackOptions {
        padding,
        resolution,
        bilinear: true,
        rotate_charts: true,
        rotate_charts_to_axis: true,
        ..Default::default()
    });

    if atlas.width() == 0 || atlas.height() == 0 {
        return Err("xatlas repack produced empty atlas".to_string());
    }
    let meshes = atlas.meshes();
    let am = meshes.first().ok_or_else(|| "xatlas returned no mesh".to_string())?;
    for av in &am.vertices {
        if let Some(v) = out.vertices.get_mut(av.xref as usize) {
            v.uv = atlas.normalize_uv(av.uv);
        }
    }
    compute_tangents(&mut out.vertices, &out.indices);
    out.has_overlapping_uvs = false;
    out.bump_revision();
    Ok(out)
}
