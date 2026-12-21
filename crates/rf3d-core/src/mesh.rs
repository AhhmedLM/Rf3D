use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

use crate::math::{Aabb, MeshBvh, Vertex};

/// Named group of faces bound to a material slot (e.g., "Helmet", "Armor", "Visor").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceGroup {
    pub id: u32,
    pub name: String,
    pub color: [f32; 3],
    pub material_id: u32,
}

/// Lossless snapshot of original geometry & UVs saved before Auto Unwrap & Pack.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UvBackup {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub face_group_ids: Vec<u32>,
    pub groups: Vec<FaceGroup>,
}

/// Immutable-friendly mesh payload shared via `Arc<MeshGeometry>` so transforms
/// and hierarchy edits never duplicate heavy vertex buffers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeshGeometry {
    pub id: u32,
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Length == `triangle_count()`. Maps each triangle to a `FaceGroup.id`.
    pub face_group_ids: Vec<u32>,
    pub groups: Vec<FaceGroup>,
    pub uv_backup: Option<UvBackup>,
    pub has_valid_uvs: bool,
    pub has_overlapping_uvs: bool,
    pub local_aabb: Aabb,
    pub revision: u64,
    #[serde(skip)]
    pub bvh: Option<Arc<MeshBvh>>,
}

impl MeshGeometry {
    pub fn new(id: u32, name: String, vertices: Vec<Vertex>, indices: Vec<u32>, default_material_id: u32) -> Self {
        let tri_count = indices.len() / 3;
        let groups = vec![FaceGroup {
            id: 0,
            name: "Default".to_string(),
            color: [0.65, 0.72, 0.85],
            material_id: default_material_id,
        }];
        let mut mesh = Self {
            id,
            name,
            vertices,
            indices,
            face_group_ids: vec![0; tri_count],
            groups,
            uv_backup: None,
            has_valid_uvs: false,
            has_overlapping_uvs: false,
            local_aabb: Aabb::empty(),
            revision: 1,
            bvh: None,
        };
        sanitize_mesh(&mut mesh);
        mesh
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    pub fn approx_bytes(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<Vertex>()
            + self.indices.len() * std::mem::size_of::<u32>()
            + self.face_group_ids.len() * std::mem::size_of::<u32>()
            + self
                .uv_backup
                .as_ref()
                .map(|b| {
                    b.vertices.len() * std::mem::size_of::<Vertex>()
                        + b.indices.len() * std::mem::size_of::<u32>()
                })
                .unwrap_or(0)
    }

    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1).max(1);
    }

    pub fn recompute_aabb(&mut self) {
        let mut b = Aabb::empty();
        for v in &self.vertices {
            b.expand_point(Vec3::from(v.pos));
        }
        self.local_aabb = b;
    }

    pub fn ensure_bvh(&mut self) -> Arc<MeshBvh> {
        if let Some(ref b) = self.bvh {
            return Arc::clone(b);
        }
        let positions: Vec<[f32; 3]> = self.vertices.iter().map(|v| v.pos).collect();
        let bvh = Arc::new(MeshBvh::build(&positions, &self.indices));
        self.bvh = Some(Arc::clone(&bvh));
        bvh
    }

    pub fn rebuild_bvh(&mut self) {
        self.bvh = None;
        self.ensure_bvh();
    }

    pub fn backup_uvs_if_needed(&mut self) {
        if self.uv_backup.is_none() {
            self.uv_backup = Some(UvBackup {
                vertices: self.vertices.clone(),
                indices: self.indices.clone(),
                face_group_ids: self.face_group_ids.clone(),
                groups: self.groups.clone(),
            });
        }
    }

    pub fn restore_uvs_from_backup(&mut self) -> bool {
        if let Some(backup) = self.uv_backup.take() {
            self.vertices = backup.vertices;
            self.indices = backup.indices;
            self.face_group_ids = backup.face_group_ids;
            self.groups = backup.groups;
            sanitize_mesh(self);
            self.bump_revision();
            true
        } else {
            false
        }
    }

    pub fn next_group_id(&self) -> u32 {
        self.groups.iter().map(|g| g.id).max().map(|m| m + 1).unwrap_or(0)
    }

    pub fn group_by_id(&self, id: u32) -> Option<&FaceGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn group_by_id_mut(&mut self, id: u32) -> Option<&mut FaceGroup> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    pub fn triangle_normal(&self, tri_idx: usize) -> Vec3 {
        let base = tri_idx * 3;
        if base + 2 >= self.indices.len() {
            return Vec3::Y;
        }
        let p0 = Vec3::from(self.vertices[self.indices[base] as usize].pos);
        let p1 = Vec3::from(self.vertices[self.indices[base + 1] as usize].pos);
        let p2 = Vec3::from(self.vertices[self.indices[base + 2] as usize].pos);
        (p1 - p0).cross(p2 - p0).normalize_or_zero()
    }

    pub fn triangle_uv(&self, tri_idx: usize, bary: [f32; 3]) -> Vec2 {
        let base = tri_idx * 3;
        let uv0 = Vec2::from(self.vertices[self.indices[base] as usize].uv);
        let uv1 = Vec2::from(self.vertices[self.indices[base + 1] as usize].uv);
        let uv2 = Vec2::from(self.vertices[self.indices[base + 2] as usize].uv);
        uv0 * bary[0] + uv1 * bary[1] + uv2 * bary[2]
    }

    /// Creates a procedural shaded UV test cube (used for initial scene or tests).
    pub fn create_box(id: u32, name: &str, half_extents: Vec3, default_material_id: u32) -> Self {
        let hx = half_extents.x;
        let hy = half_extents.y;
        let hz = half_extents.z;
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            ([0.0, 0.0, 1.0], [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]]),
            ([0.0, 0.0, -1.0], [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]]),
            ([1.0, 0.0, 0.0], [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]]),
            ([-1.0, 0.0, 0.0], [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]]),
            ([0.0, 1.0, 0.0], [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]]),
            ([0.0, -1.0, 0.0], [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]]),
        ];
        let uvs_base = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for (fi, (n, corners)) in faces.iter().enumerate() {
            // Arrange 6 faces into a neat 3x2 non-overlapping atlas grid.
            let col = (fi % 3) as f32;
            let row = (fi / 3) as f32;
            let base = vertices.len() as u32;
            for ci in 0..4 {
                let u = (col + 0.06 + uvs_base[ci][0] * 0.88) / 3.0;
                let v = (row + 0.06 + uvs_base[ci][1] * 0.88) / 2.0;
                vertices.push(Vertex {
                    pos: corners[ci],
                    normal: *n,
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [u, v],
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Self::new(id, name.to_string(), vertices, indices, default_material_id)
    }

    /// Creates a clean UV-mapped sphere for starter demo assemblies.
    pub fn create_uv_sphere(id: u32, name: &str, radius: f32, stacks: u32, slices: u32, material_id: u32) -> Self {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for st in 0..=stacks {
            let v = st as f32 / stacks as f32;
            let phi = v * std::f32::consts::PI;
            for sl in 0..=slices {
                let u = sl as f32 / slices as f32;
                let theta = u * std::f32::consts::TAU;
                let n = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin());
                vertices.push(Vertex {
                    pos: (n * radius).to_array(),
                    normal: n.to_array(),
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [u, 1.0 - v],
                });
            }
        }
        let stride = slices + 1;
        for st in 0..stacks {
            for sl in 0..slices {
                let a = st * stride + sl;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                if st != 0 {
                    indices.extend_from_slice(&[a, c, b]);
                }
                if st != stacks - 1 {
                    indices.extend_from_slice(&[b, c, d]);
                }
            }
        }
        Self::new(id, name.to_string(), vertices, indices, material_id)
    }
}

/// Sanitizes messy AI-generated meshes (TRELLIS, Hunyuan3D, etc.):
/// - Replaces NaN/Inf positions/UVs
/// - Drops out-of-range and zero-area degenerate triangles
/// - Computes smooth area-weighted normals when missing or zero-length
/// - Computes orthonormal tangents with handedness (NaN-safe fallback)
/// - Detects missing or overlapping UVs
/// - Rebuilds local AABB and BVH
pub fn sanitize_mesh(mesh: &mut MeshGeometry) {
    let v_count = mesh.vertices.len();
    for v in &mut mesh.vertices {
        for c in &mut v.pos {
            if !c.is_finite() {
                *c = 0.0;
            }
        }
        for c in &mut v.uv {
            if !c.is_finite() {
                *c = 0.0;
            }
        }
        for c in &mut v.normal {
            if !c.is_finite() {
                *c = 0.0;
            }
        }
        for c in &mut v.tangent {
            if !c.is_finite() {
                *c = 0.0;
            }
        }
    }

    // Filter invalid / degenerate triangles while keeping face_group_ids aligned.
    let raw_tris = mesh.indices.len() / 3;
    let mut clean_indices = Vec::with_capacity(mesh.indices.len());
    let mut clean_groups = Vec::with_capacity(raw_tris);
    let default_gid = mesh.groups.first().map(|g| g.id).unwrap_or(0);
    for t in 0..raw_tris {
        let i0 = mesh.indices[t * 3] as usize;
        let i1 = mesh.indices[t * 3 + 1] as usize;
        let i2 = mesh.indices[t * 3 + 2] as usize;
        if i0 >= v_count || i1 >= v_count || i2 >= v_count {
            continue;
        }
        if i0 == i1 || i1 == i2 || i0 == i2 {
            continue;
        }
        let p0 = Vec3::from(mesh.vertices[i0].pos);
        let p1 = Vec3::from(mesh.vertices[i1].pos);
        let p2 = Vec3::from(mesh.vertices[i2].pos);
        let area2 = (p1 - p0).cross(p2 - p0).length_squared();
        if area2 < 1e-16 || !area2.is_finite() {
            continue;
        }
        clean_indices.push(i0 as u32);
        clean_indices.push(i1 as u32);
        clean_indices.push(i2 as u32);
        clean_groups.push(mesh.face_group_ids.get(t).copied().unwrap_or(default_gid));
    }
    mesh.indices = clean_indices;
    mesh.face_group_ids = clean_groups;

    // Ensure at least one group exists.
    if mesh.groups.is_empty() {
        mesh.groups.push(FaceGroup {
            id: 0,
            name: "Default".to_string(),
            color: [0.65, 0.72, 0.85],
            material_id: 0,
        });
    }

    // Check if normals are missing/degenerate.
    let mut bad_normals = 0usize;
    for v in &mesh.vertices {
        let len2 = Vec3::from(v.normal).length_squared();
        if len2 < 1e-5 {
            bad_normals += 1;
        }
    }
    if v_count > 0 && bad_normals * 4 >= v_count {
        compute_smooth_normals(&mut mesh.vertices, &mesh.indices);
    } else {
        // Normalize existing normals and repair isolated zero-length ones.
        let mut fallback = vec![Vec3::ZERO; v_count];
        if bad_normals > 0 {
            for tri in mesh.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                let p0 = Vec3::from(mesh.vertices[i0].pos);
                let p1 = Vec3::from(mesh.vertices[i1].pos);
                let p2 = Vec3::from(mesh.vertices[i2].pos);
                let fn_ = (p1 - p0).cross(p2 - p0);
                fallback[i0] += fn_;
                fallback[i1] += fn_;
                fallback[i2] += fn_;
            }
        }
        for (i, v) in mesh.vertices.iter_mut().enumerate() {
            let n = Vec3::from(v.normal);
            if n.length_squared() < 1e-5 {
                let fn_ = fallback[i].normalize_or_zero();
                v.normal = if fn_.length_squared() > 0.5 {
                    fn_.to_array()
                } else {
                    [0.0, 1.0, 0.0]
                };
            } else {
                v.normal = n.normalize().to_array();
            }
        }
    }

    // Inspect UV validity & overlap heuristic.
    mesh.has_valid_uvs = detect_valid_uvs(&mesh.vertices, &mesh.indices);
    mesh.has_overlapping_uvs = if mesh.has_valid_uvs {
        detect_overlapping_uvs(&mesh.vertices, &mesh.indices)
    } else {
        false
    };

    // Recompute tangents when missing or zero-length.
    let bad_tangents = mesh
        .vertices
        .iter()
        .filter(|v| Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]).length_squared() < 1e-5)
        .count();
    if v_count > 0 && bad_tangents > 0 {
        compute_tangents(&mut mesh.vertices, &mesh.indices);
    }

    mesh.recompute_aabb();
    mesh.rebuild_bvh();
}

pub fn compute_smooth_normals(vertices: &mut [Vertex], indices: &[u32]) {
    let mut acc = vec![Vec3::ZERO; vertices.len()];
    for tri in indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = Vec3::from(vertices[i0].pos);
        let p1 = Vec3::from(vertices[i1].pos);
        let p2 = Vec3::from(vertices[i2].pos);
        let fn_ = (p1 - p0).cross(p2 - p0);
        if fn_.is_finite() {
            acc[i0] += fn_;
            acc[i1] += fn_;
            acc[i2] += fn_;
        }
    }
    for (v, a) in vertices.iter_mut().zip(acc.into_iter()) {
        let n = a.normalize_or_zero();
        v.normal = if n.length_squared() > 0.5 {
            n.to_array()
        } else {
            [0.0, 1.0, 0.0]
        };
    }
}

pub fn compute_tangents(vertices: &mut [Vertex], indices: &[u32]) {
    let mut tan1 = vec![Vec3::ZERO; vertices.len()];
    let mut tan2 = vec![Vec3::ZERO; vertices.len()];

    for tri in indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = Vec3::from(vertices[i0].pos);
        let p1 = Vec3::from(vertices[i1].pos);
        let p2 = Vec3::from(vertices[i2].pos);
        let uv0 = Vec2::from(vertices[i0].uv);
        let uv1 = Vec2::from(vertices[i1].uv);
        let uv2 = Vec2::from(vertices[i2].uv);

        let e1 = p1 - p0;
        let e2 = p2 - p0;
        let d1 = uv1 - uv0;
        let d2 = uv2 - uv0;
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.abs() < 1e-8 || !det.is_finite() {
            continue;
        }
        let inv = 1.0 / det;
        let sdir = (e1 * d2.y - e2 * d1.y) * inv;
        let tdir = (e2 * d1.x - e1 * d2.x) * inv;
        if sdir.is_finite() && tdir.is_finite() {
            tan1[i0] += sdir;
            tan1[i1] += sdir;
            tan1[i2] += sdir;
            tan2[i0] += tdir;
            tan2[i1] += tdir;
            tan2[i2] += tdir;
        }
    }

    for (i, v) in vertices.iter_mut().enumerate() {
        let n = Vec3::from(v.normal).normalize_or_zero();
        let n = if n.length_squared() > 0.5 { n } else { Vec3::Y };
        let t = tan1[i];
        let ortho = (t - n * n.dot(t)).normalize_or_zero();
        if ortho.length_squared() > 0.5 {
            let w = if n.cross(t).dot(tan2[i]) < 0.0 { -1.0 } else { 1.0 };
            v.tangent = Vec4::from((ortho, w)).to_array();
        } else {
            let helper = if n.y.abs() < 0.99 { Vec3::Y } else { Vec3::X };
            let fallback = helper.cross(n).normalize();
            v.tangent = Vec4::from((fallback, 1.0)).to_array();
        }
    }
}

pub fn detect_valid_uvs(vertices: &[Vertex], indices: &[u32]) -> bool {
    if vertices.is_empty() || indices.len() < 3 {
        return false;
    }
    let mut min_u = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for v in vertices {
        if v.uv[0].is_finite() && v.uv[1].is_finite() {
            min_u = min_u.min(v.uv[0]);
            max_u = max_u.max(v.uv[0]);
            min_v = min_v.min(v.uv[1]);
            max_v = max_v.max(v.uv[1]);
        }
    }
    let span = (max_u - min_u).max(max_v - min_v);
    if span < 1e-4 {
        return false;
    }
    // Check that a reasonable fraction of triangles have non-zero UV area.
    let mut valid_tris = 0usize;
    let tris = indices.len() / 3;
    for tri in indices.chunks_exact(3) {
        let uv0 = Vec2::from(vertices[tri[0] as usize].uv);
        let uv1 = Vec2::from(vertices[tri[1] as usize].uv);
        let uv2 = Vec2::from(vertices[tri[2] as usize].uv);
        let area = ((uv1 - uv0).perp_dot(uv2 - uv0)).abs();
        if area > 1e-10 {
            valid_tris += 1;
        }
    }
    valid_tris * 2 >= tris
}

/// Lightweight 64x64 occupancy grid overlap check (O(N), zero GPU, fast even on 200k tris).
pub fn detect_overlapping_uvs(vertices: &[Vertex], indices: &[u32]) -> bool {
    const GRID: usize = 64;
    let mut owner = vec![u32::MAX; GRID * GRID];
    let mut overlapping_cells = 0usize;
    let mut occupied_cells = 0usize;
    let tris = indices.len() / 3;
    // Sample up to 30k triangles deterministically for huge AI meshes.
    let step = (tris / 30_000).max(1);
    for t in (0..tris).step_by(step) {
        let base = t * 3;
        let uv0 = Vec2::from(vertices[indices[base] as usize].uv);
        let uv1 = Vec2::from(vertices[indices[base + 1] as usize].uv);
        let uv2 = Vec2::from(vertices[indices[base + 2] as usize].uv);
        let min_x = (uv0.x.min(uv1.x).min(uv2.x).clamp(0.0, 0.999) * GRID as f32) as usize;
        let max_x = (uv0.x.max(uv1.x).max(uv2.x).clamp(0.0, 0.999) * GRID as f32) as usize;
        let min_y = (uv0.y.min(uv1.y).min(uv2.y).clamp(0.0, 0.999) * GRID as f32) as usize;
        let max_y = (uv0.y.max(uv1.y).max(uv2.y).clamp(0.0, 0.999) * GRID as f32) as usize;
        if min_x == max_x && min_y == max_y {
            continue;
        }
        // Check strictly interior centroid cell.
        let c = (uv0 + uv1 + uv2) * (1.0 / 3.0);
        if (0.0..1.0).contains(&c.x) && (0.0..1.0).contains(&c.y) {
            let cx = (c.x * GRID as f32) as usize;
            let cy = (c.y * GRID as f32) as usize;
            let cell = cy * GRID + cx;
            if owner[cell] == u32::MAX {
                owner[cell] = t as u32;
                occupied_cells += 1;
            } else if owner[cell] != t as u32 {
                overlapping_cells += 1;
            }
        }
    }
    occupied_cells > 8 && overlapping_cells * 12 >= occupied_cells
}

/// Builds triangle adjacency by shared vertex positions (quantized to catch UV seams).
pub fn build_triangle_adjacency(mesh: &MeshGeometry) -> Vec<Vec<u32>> {
    let tris = mesh.triangle_count();
    let mut adj = vec![Vec::new(); tris];
    let mut edge_map: HashMap<([i32; 3], [i32; 3]), Vec<u32>> = HashMap::new();
    let quant = |p: [f32; 3]| -> [i32; 3] {
        [
            (p[0] * 10_000.0).round() as i32,
            (p[1] * 10_000.0).round() as i32,
            (p[2] * 10_000.0).round() as i32,
        ]
    };
    for t in 0..tris {
        let base = t * 3;
        let q = [
            quant(mesh.vertices[mesh.indices[base] as usize].pos),
            quant(mesh.vertices[mesh.indices[base + 1] as usize].pos),
            quant(mesh.vertices[mesh.indices[base + 2] as usize].pos),
        ];
        for e in 0..3 {
            let mut a = q[e];
            let mut b = q[(e + 1) % 3];
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            edge_map.entry((a, b)).or_default().push(t as u32);
        }
    }
    for (_, list) in edge_map {
        if list.len() > 1 {
            for &a in &list {
                for &b in &list {
                    if a != b {
                        adj[a as usize].push(b);
                    }
                }
            }
        }
    }
    adj
}

/// Flood-fills connected faces from `seed_tri` whose normals are within `angle_deg` of the seed.
pub fn select_linked_faces(mesh: &MeshGeometry, seed_tri: u32, max_angle_deg: f32) -> HashSet<u32> {
    let mut out = HashSet::new();
    if seed_tri as usize >= mesh.triangle_count() {
        return out;
    }
    let adj = build_triangle_adjacency(mesh);
    let cos_thresh = max_angle_deg.to_radians().cos();
    let seed_n = mesh.triangle_normal(seed_tri as usize);
    let mut queue = VecDeque::new();
    queue.push_back(seed_tri);
    out.insert(seed_tri);
    while let Some(t) = queue.pop_front() {
        for &nb in &adj[t as usize] {
            if out.contains(&nb) {
                continue;
            }
            let nn = mesh.triangle_normal(nb as usize);
            if seed_n.dot(nn) >= cos_thresh {
                out.insert(nb);
                queue.push_back(nb);
            }
        }
    }
    out
}

/// Expands a face selection by one ring of adjacent triangles.
pub fn grow_face_selection(mesh: &MeshGeometry, selection: &mut HashSet<u32>) {
    let adj = build_triangle_adjacency(mesh);
    let mut to_add = Vec::new();
    for &t in selection.iter() {
        if let Some(nbs) = adj.get(t as usize) {
            to_add.extend(nbs.iter().copied());
        }
    }
    for t in to_add {
        selection.insert(t);
    }
}

/// Shrinks a face selection by removing boundary triangles.
pub fn shrink_face_selection(mesh: &MeshGeometry, selection: &mut HashSet<u32>) {
    let adj = build_triangle_adjacency(mesh);
    let mut to_remove = Vec::new();
    for &t in selection.iter() {
        if let Some(nbs) = adj.get(t as usize) {
            if nbs.len() < 3 || nbs.iter().any(|nb| !selection.contains(nb)) {
                to_remove.push(t);
            }
        }
    }
    for t in to_remove {
        selection.remove(&t);
    }
}

/// Selects all faces belonging to a given `FaceGroup`.
pub fn select_faces_by_group(mesh: &MeshGeometry, group_id: u32) -> HashSet<u32> {
    mesh.face_group_ids
        .iter()
        .enumerate()
        .filter_map(|(t, &g)| if g == group_id { Some(t as u32) } else { None })
        .collect()
}

/// Assigns the selected face indices to an existing `group_id`.
pub fn assign_faces_to_group(mesh: &mut MeshGeometry, faces: &HashSet<u32>, group_id: u32) {
    for &t in faces {
        if let Some(slot) = mesh.face_group_ids.get_mut(t as usize) {
            *slot = group_id;
        }
    }
    mesh.bump_revision();
}
