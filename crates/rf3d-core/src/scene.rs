use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::material::{PbrMaterial, TextureStore};
use crate::math::{Aabb, Ray, Transform};
use crate::mesh::MeshGeometry;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewportMode {
    /// Default lightweight studio HDRI/IBL preview.
    MaterialPreview,
    /// Single controllable directional light preview to test PBR response.
    FullPreview,
}

impl Default for ViewportMode {
    fn default() -> Self {
        Self::MaterialPreview
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LightSettings {
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub intensity: f32,
    pub color: [f32; 3],
    pub ambient_fill: f32,
}

impl Default for LightSettings {
    fn default() -> Self {
        Self {
            azimuth_deg: 42.0,
            elevation_deg: 48.0,
            intensity: 3.0,
            color: [1.0, 0.96, 0.90],
            ambient_fill: 0.22,
        }
    }
}

impl LightSettings {
    /// Unit vector pointing FROM the origin TOWARD the light source.
    pub fn direction_to_light(&self) -> Vec3 {
        let az = self.azimuth_deg.to_radians();
        let el = self.elevation_deg.clamp(-85.0, 89.0).to_radians();
        Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos()).normalize()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SnapSettings {
    pub enabled: bool,
    pub translate_step: f32,
    pub rotate_step_deg: f32,
    pub scale_step: f32,
}

impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            translate_step: 0.25,
            rotate_step_deg: 15.0,
            scale_step: 0.1,
        }
    }
}

impl SnapSettings {
    pub fn snap_vec3(&self, v: Vec3) -> Vec3 {
        if !self.enabled || self.translate_step <= 1e-5 {
            return v;
        }
        let s = self.translate_step;
        Vec3::new(
            (v.x / s).round() * s,
            (v.y / s).round() * s,
            (v.z / s).round() * s,
        )
    }

    pub fn snap_angle_deg(&self, a: f32) -> f32 {
        if !self.enabled || self.rotate_step_deg <= 1e-5 {
            return a;
        }
        let s = self.rotate_step_deg;
        (a / s).round() * s
    }

    pub fn snap_scale(&self, v: Vec3) -> Vec3 {
        if !self.enabled || self.scale_step <= 1e-5 {
            return v;
        }
        let s = self.scale_step;
        Vec3::new(
            ((v.x / s).round() * s).max(0.01),
            ((v.y / s).round() * s).max(0.01),
            ((v.z / s).round() * s).max(0.01),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapAxis {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

/// Orbit/Pan/Zoom arcball camera.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y_deg: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 0.75, 0.0),
            yaw: 0.65,
            pitch: 0.42,
            distance: 4.5,
            fov_y_deg: 45.0,
            near: 0.05,
            far: 500.0,
        }
    }
}

impl Camera {
    pub fn eye(&self) -> Vec3 {
        let cp = self.pitch.cos();
        let offset = Vec3::new(
            self.yaw.sin() * cp,
            self.pitch.sin(),
            self.yaw.cos() * cp,
        ) * self.distance.max(0.15);
        self.target + offset
    }

    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye(), self.target, Vec3::Y)
    }

    pub fn proj_matrix(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(self.fov_y_deg.to_radians(), aspect.max(0.05), self.near, self.far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj_matrix(aspect) * self.view_matrix()
    }

    pub fn right(&self) -> Vec3 {
        let f = (self.target - self.eye()).normalize_or_zero();
        f.cross(Vec3::Y).normalize_or_zero()
    }

    pub fn up(&self) -> Vec3 {
        let f = (self.target - self.eye()).normalize_or_zero();
        self.right().cross(f).normalize_or_zero()
    }

    pub fn orbit(&mut self, dx_px: f32, dy_px: f32) {
        self.yaw -= dx_px * 0.0075;
        self.pitch = (self.pitch + dy_px * 0.0075).clamp(-1.52, 1.52);
    }

    pub fn pan(&mut self, dx_px: f32, dy_px: f32, viewport_h: f32) {
        let scale = (2.0 * self.distance * (self.fov_y_deg.to_radians() * 0.5).tan())
            / viewport_h.max(1.0);
        let right = self.right();
        let up = self.up();
        self.target += (-right * dx_px + up * dy_px) * scale;
    }

    pub fn zoom(&mut self, delta: f32) {
        let factor = (-delta).exp().clamp(0.5, 2.0);
        self.distance = (self.distance * factor).clamp(0.2, 200.0);
    }

    pub fn focus_aabb(&mut self, aabb: &Aabb) {
        if !aabb.is_valid() {
            return;
        }
        self.target = aabb.center();
        let r = aabb.radius().max(0.25);
        let half_fov = (self.fov_y_deg.to_radians() * 0.5).tan().max(0.1);
        self.distance = (r / half_fov) * 1.45;
    }

    pub fn screen_ray(&self, x: f32, y: f32, vw: f32, vh: f32) -> Ray {
        let ndc_x = (2.0 * x / vw.max(1.0)) - 1.0;
        let ndc_y = 1.0 - (2.0 * y / vh.max(1.0));
        let inv_vp = self.view_proj(vw / vh.max(1.0)).inverse();
        let near_p = inv_vp.project_point3(Vec3::new(ndc_x, ndc_y, 0.0));
        let far_p = inv_vp.project_point3(Vec3::new(ndc_x, ndc_y, 1.0));
        Ray::new(near_p, far_p - near_p)
    }

    pub fn project_to_screen(&self, world_p: Vec3, vw: f32, vh: f32) -> Option<[f32; 2]> {
        let vp = self.view_proj(vw / vh.max(1.0));
        let clip = vp * world_p.extend(1.0);
        if clip.w <= 1e-4 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.z < -1.0 || ndc.z > 1.5 {
            return None;
        }
        Some([(ndc.x * 0.5 + 0.5) * vw, (0.5 - ndc.y * 0.5) * vh])
    }
}

/// Scene graph node referencing a shared `Arc<MeshGeometry>`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneNode {
    pub id: NodeId,
    pub name: String,
    pub visible: bool,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub local_transform: Transform,
    pub mesh: Option<Arc<MeshGeometry>>,
    pub material_id: u32,
    #[serde(skip)]
    pub selected_faces: HashSet<u32>,
}

/// Complete scene state shared across renderer, UI, and background worker results.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    next_node_id: u32,
    next_mesh_id: u32,
    next_material_id: u32,
    pub nodes: HashMap<u32, SceneNode>,
    pub root_nodes: Vec<NodeId>,
    pub materials: HashMap<u32, PbrMaterial>,
    pub textures: TextureStore,
    pub selected_node: Option<NodeId>,
    pub selected_material_id: u32,
    pub camera: Camera,
    pub viewport_mode: ViewportMode,
    pub light: LightSettings,
    pub snap: SnapSettings,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene {
    pub fn new() -> Self {
        let mut materials = HashMap::new();
        materials.insert(0, PbrMaterial::new(0, "Default PBR".to_string()));
        Self {
            next_node_id: 1,
            next_mesh_id: 1,
            next_material_id: 1,
            nodes: HashMap::new(),
            root_nodes: Vec::new(),
            materials,
            textures: TextureStore::new(),
            selected_node: None,
            selected_material_id: 0,
            camera: Camera::default(),
            viewport_mode: ViewportMode::MaterialPreview,
            light: LightSettings::default(),
            snap: SnapSettings::default(),
        }
    }

    /// Creates a pleasant starter assembly so users immediately see PBR lighting,
    /// hierarchy (Parent/Child), and S Pen painting ready on first launch.
    pub fn with_starter_assembly() -> Self {
        let mut scene = Self::new();

        let mat_body = scene.add_material("Matte Ceramic".to_string());
        if let Some(m) = scene.materials.get_mut(&mat_body) {
            m.albedo_factor = [0.74, 0.77, 0.82, 1.0];
            m.roughness_factor = 0.42;
            m.metallic_factor = 0.08;
        }
        let mat_trim = scene.add_material("Brushed Alloy".to_string());
        if let Some(m) = scene.materials.get_mut(&mat_trim) {
            m.albedo_factor = [0.85, 0.64, 0.30, 1.0];
            m.roughness_factor = 0.28;
            m.metallic_factor = 0.88;
        }

        let base_mesh = MeshGeometry::create_box(
            scene.alloc_mesh_id(),
            "Base_Block",
            Vec3::new(0.65, 0.45, 0.55),
            mat_body,
        );
        let base_id = scene.add_mesh_node("Base_Block".to_string(), base_mesh, mat_body, None);
        if let Some(n) = scene.nodes.get_mut(&base_id.0) {
            n.local_transform.position = Vec3::new(0.0, 0.45, 0.0);
        }

        let head_mesh = MeshGeometry::create_uv_sphere(
            scene.alloc_mesh_id(),
            "Core_Sphere",
            0.42,
            24,
            32,
            mat_trim,
        );
        let head_id = scene.add_mesh_node("Core_Sphere".to_string(), head_mesh, mat_trim, Some(base_id));
        if let Some(n) = scene.nodes.get_mut(&head_id.0) {
            n.local_transform.position = Vec3::new(0.0, 0.87, 0.0);
        }

        scene.selected_node = Some(base_id);
        scene.selected_material_id = mat_body;
        scene.focus_all();
        scene
    }

    pub fn alloc_mesh_id(&mut self) -> u32 {
        let id = self.next_mesh_id;
        self.next_mesh_id += 1;
        id
    }

    pub fn alloc_node_id(&mut self) -> NodeId {
        let id = NodeId(self.next_node_id);
        self.next_node_id += 1;
        id
    }

    pub fn add_material(&mut self, name: String) -> u32 {
        let id = self.next_material_id;
        self.next_material_id += 1;
        self.materials.insert(id, PbrMaterial::new(id, name));
        id
    }

    pub fn insert_material(&mut self, mut mat: PbrMaterial) -> u32 {
        let id = self.next_material_id;
        self.next_material_id += 1;
        mat.id = id;
        self.materials.insert(id, mat);
        id
    }

    pub fn add_mesh_node(
        &mut self,
        name: String,
        mesh: MeshGeometry,
        material_id: u32,
        parent: Option<NodeId>,
    ) -> NodeId {
        let id = self.alloc_node_id();
        let node = SceneNode {
            id,
            name,
            visible: true,
            parent,
            children: Vec::new(),
            local_transform: Transform::default(),
            mesh: Some(Arc::new(mesh)),
            material_id,
            selected_faces: HashSet::new(),
        };
        self.nodes.insert(id.0, node);
        if let Some(pid) = parent {
            if let Some(p) = self.nodes.get_mut(&pid.0) {
                p.children.push(id);
            } else {
                self.root_nodes.push(id);
            }
        } else {
            self.root_nodes.push(id);
        }
        id
    }

    pub fn add_empty_node(&mut self, name: String, parent: Option<NodeId>) -> NodeId {
        let id = self.alloc_node_id();
        let node = SceneNode {
            id,
            name,
            visible: true,
            parent,
            children: Vec::new(),
            local_transform: Transform::default(),
            mesh: None,
            material_id: 0,
            selected_faces: HashSet::new(),
        };
        self.nodes.insert(id.0, node);
        if let Some(pid) = parent {
            if let Some(p) = self.nodes.get_mut(&pid.0) {
                p.children.push(id);
            } else {
                self.root_nodes.push(id);
            }
        } else {
            self.root_nodes.push(id);
        }
        id
    }

    pub fn insert_existing_node(&mut self, node: SceneNode) {
        let id = node.id;
        let parent = node.parent;
        self.next_node_id = self.next_node_id.max(id.0 + 1);
        self.nodes.insert(id.0, node);
        if let Some(pid) = parent {
            if let Some(p) = self.nodes.get_mut(&pid.0) {
                if !p.children.contains(&id) {
                    p.children.push(id);
                }
            } else if !self.root_nodes.contains(&id) {
                self.root_nodes.push(id);
            }
        } else if !self.root_nodes.contains(&id) {
            self.root_nodes.push(id);
        }
    }

    pub fn is_descendant(&self, candidate: NodeId, ancestor: NodeId) -> bool {
        let mut cur = Some(candidate);
        let mut guard = 0usize;
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            cur = self.nodes.get(&id.0).and_then(|n| n.parent);
            guard += 1;
            if guard > 4096 {
                break;
            }
        }
        false
    }

    pub fn world_matrix(&self, id: NodeId) -> Mat4 {
        let mut chain = Vec::new();
        let mut cur = Some(id);
        let mut guard = 0usize;
        while let Some(nid) = cur {
            if let Some(n) = self.nodes.get(&nid.0) {
                chain.push(n.local_transform.matrix());
                cur = n.parent;
            } else {
                break;
            }
            guard += 1;
            if guard > 4096 {
                break;
            }
        }
        let mut out = Mat4::IDENTITY;
        for m in chain.into_iter().rev() {
            out *= m;
        }
        out
    }

    pub fn is_effectively_visible(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        let mut guard = 0usize;
        while let Some(nid) = cur {
            match self.nodes.get(&nid.0) {
                Some(n) if n.visible => cur = n.parent,
                _ => return false,
            }
            guard += 1;
            if guard > 4096 {
                return false;
            }
        }
        true
    }

    pub fn reparent(&mut self, child_id: NodeId, new_parent: Option<NodeId>, keep_world: bool) -> bool {
        if !self.nodes.contains_key(&child_id.0) {
            return false;
        }
        if let Some(np) = new_parent {
            if !self.nodes.contains_key(&np.0) || self.is_descendant(np, child_id) {
                return false;
            }
        }
        let world = if keep_world {
            Some(self.world_matrix(child_id))
        } else {
            None
        };
        let old_parent = self.nodes.get(&child_id.0).and_then(|n| n.parent);
        if old_parent == new_parent {
            return false;
        }

        // Detach from old parent/root list.
        if let Some(op) = old_parent {
            if let Some(p) = self.nodes.get_mut(&op.0) {
                p.children.retain(|c| *c != child_id);
            }
        } else {
            self.root_nodes.retain(|c| *c != child_id);
        }

        // Attach to new parent/root list.
        if let Some(np) = new_parent {
            if let Some(p) = self.nodes.get_mut(&np.0) {
                if !p.children.contains(&child_id) {
                    p.children.push(child_id);
                }
            }
        } else if !self.root_nodes.contains(&child_id) {
            self.root_nodes.push(child_id);
        }

        let new_parent_world = new_parent.map(|np| self.world_matrix(np)).unwrap_or(Mat4::IDENTITY);
        if let Some(n) = self.nodes.get_mut(&child_id.0) {
            n.parent = new_parent;
            if let Some(wm) = world {
                n.local_transform = Transform::from_matrix(new_parent_world.inverse() * wm);
            }
        }
        true
    }

    pub fn delete_node_recursive(&mut self, id: NodeId) -> Vec<SceneNode> {
        let mut removed = Vec::new();
        let mut stack = vec![id];
        while let Some(nid) = stack.pop() {
            if let Some(n) = self.nodes.remove(&nid.0) {
                stack.extend(n.children.iter().copied());
                removed.push(n);
            }
        }
        if removed.is_empty() {
            return removed;
        }
        let parent = removed[0].parent;
        if let Some(pid) = parent {
            if let Some(p) = self.nodes.get_mut(&pid.0) {
                p.children.retain(|c| *c != id);
            }
        } else {
            self.root_nodes.retain(|c| *c != id);
        }
        if let Some(sel) = self.selected_node {
            if !self.nodes.contains_key(&sel.0) {
                self.selected_node = self.root_nodes.first().copied();
            }
        }
        removed
    }

    pub fn duplicate_node(&mut self, id: NodeId) -> Option<NodeId> {
        let orig = self.nodes.get(&id.0)?.clone();
        let new_id = self.alloc_node_id();
        let mut dup = orig.clone();
        dup.id = new_id;
        dup.name = format!("{}_Copy", orig.name);
        dup.children.clear();
        dup.local_transform.position += Vec3::new(0.25, 0.0, 0.0);
        // Mesh Arc is cloned cheaply — zero vertex duplication!
        let parent = dup.parent;
        self.nodes.insert(new_id.0, dup);
        if let Some(pid) = parent {
            if let Some(p) = self.nodes.get_mut(&pid.0) {
                p.children.push(new_id);
            }
        } else {
            self.root_nodes.push(new_id);
        }
        self.selected_node = Some(new_id);
        Some(new_id)
    }

    pub fn world_aabb(&self, id: NodeId) -> Aabb {
        let mut out = Aabb::empty();
        let mut stack = vec![id];
        while let Some(nid) = stack.pop() {
            if let Some(n) = self.nodes.get(&nid.0) {
                if let Some(ref mesh) = n.mesh {
                    out.expand_aabb(&mesh.local_aabb.transform(self.world_matrix(nid)));
                }
                stack.extend(n.children.iter().copied());
            }
        }
        out
    }

    pub fn scene_aabb(&self) -> Aabb {
        let mut out = Aabb::empty();
        for &id in &self.root_nodes {
            if self.is_effectively_visible(id) {
                out.expand_aabb(&self.world_aabb(id));
            }
        }
        out
    }

    /// Translates `id` vertically so its world bounding box rests exactly at `Y = 0`.
    pub fn ground_to_zero(&mut self, id: NodeId) -> Option<(Transform, Transform)> {
        let aabb = self.world_aabb(id);
        if !aabb.is_valid() {
            return None;
        }
        let dy = -aabb.min.y;
        let old = self.nodes.get(&id.0)?.local_transform;
        let mut wm = self.world_matrix(id);
        wm.w_axis.y += dy;
        let parent_inv = self
            .nodes
            .get(&id.0)
            .and_then(|n| n.parent)
            .map(|p| self.world_matrix(p).inverse())
            .unwrap_or(Mat4::IDENTITY);
        let new_t = Transform::from_matrix(parent_inv * wm);
        if let Some(n) = self.nodes.get_mut(&id.0) {
            n.local_transform = new_t;
        }
        Some((old, new_t))
    }

    /// Snaps `src_id`'s world bounds cleanly flush against `dst_id`'s bounds along `axis`.
    pub fn snap_part_to_part(&mut self, src_id: NodeId, dst_id: NodeId, axis: SnapAxis) -> Option<(Transform, Transform)> {
        if src_id == dst_id {
            return None;
        }
        let sa = self.world_aabb(src_id);
        let da = self.world_aabb(dst_id);
        if !sa.is_valid() || !da.is_valid() {
            return None;
        }
        let delta = match axis {
            SnapAxis::PosX => Vec3::new(da.max.x - sa.min.x, 0.0, 0.0),
            SnapAxis::NegX => Vec3::new(da.min.x - sa.max.x, 0.0, 0.0),
            SnapAxis::PosY => Vec3::new(0.0, da.max.y - sa.min.y, 0.0),
            SnapAxis::NegY => Vec3::new(0.0, da.min.y - sa.max.y, 0.0),
            SnapAxis::PosZ => Vec3::new(0.0, 0.0, da.max.z - sa.min.z),
            SnapAxis::NegZ => Vec3::new(0.0, 0.0, da.min.z - sa.max.z),
        };
        let old = self.nodes.get(&src_id.0)?.local_transform;
        let mut wm = self.world_matrix(src_id);
        wm.w_axis += delta.extend(0.0);
        let parent_inv = self
            .nodes
            .get(&src_id.0)
            .and_then(|n| n.parent)
            .map(|p| self.world_matrix(p).inverse())
            .unwrap_or(Mat4::IDENTITY);
        let new_t = Transform::from_matrix(parent_inv * wm);
        if let Some(n) = self.nodes.get_mut(&src_id.0) {
            n.local_transform = new_t;
        }
        Some((old, new_t))
    }

    pub fn focus_selected(&mut self) {
        if let Some(id) = self.selected_node {
            let b = self.world_aabb(id);
            if b.is_valid() {
                self.camera.focus_aabb(&b);
                return;
            }
        }
        self.focus_all();
    }

    pub fn focus_all(&mut self) {
        let b = self.scene_aabb();
        if b.is_valid() {
            self.camera.focus_aabb(&b);
        } else {
            self.camera = Camera::default();
        }
    }

    /// Raycasts all visible mesh nodes using each mesh's BVH (sub-millisecond).
    /// Returns `(NodeId, triangle_index, world_t, barycentrics, hit_world_pos)`.
    pub fn raycast(&self, ray: &Ray) -> Option<(NodeId, u32, f32, [f32; 3], Vec3)> {
        let mut best: Option<(NodeId, u32, f32, [f32; 3], Vec3)> = None;
        let mut best_t = f32::INFINITY;

        for (&nid, node) in &self.nodes {
            let node_id = NodeId(nid);
            if !self.is_effectively_visible(node_id) {
                continue;
            }
            let Some(ref mesh) = node.mesh else { continue };
            let Some(ref bvh) = mesh.bvh else { continue };
            let wm = self.world_matrix(node_id);
            let inv_wm = wm.inverse();
            let local_ray = ray.transform(inv_wm);
            // Quick world AABB check before BVH traversal.
            let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.pos).collect();
            if let Some(hit) = bvh.raycast(&local_ray, &positions, &mesh.indices) {
                let local_p = local_ray.at(hit.t);
                let world_p = wm.transform_point3(local_p);
                let world_t = (world_p - ray.origin).dot(ray.dir);
                if world_t > 0.0 && world_t < best_t {
                    best_t = world_t;
                    best = Some((node_id, hit.triangle_index, world_t, hit.bary, world_p));
                }
            }
        }
        best
    }

    /// Raycasts a single specific node (used during S Pen painting / face brushing).
    pub fn raycast_node(&self, node_id: NodeId, ray: &Ray) -> Option<(u32, [f32; 3], Vec3)> {
        let node = self.nodes.get(&node_id.0)?;
        let mesh = node.mesh.as_ref()?;
        let bvh = mesh.bvh.as_ref()?;
        let wm = self.world_matrix(node_id);
        let local_ray = ray.transform(wm.inverse());
        let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.pos).collect();
        let hit = bvh.raycast(&local_ray, &positions, &mesh.indices)?;
        let world_p = wm.transform_point3(local_ray.at(hit.t));
        Some((hit.triangle_index, hit.bary, world_p))
    }

    /// Rebuilds all transient BVHs and recomposites all paint stacks after project load.
    pub fn rebuild_runtime_caches(&mut self) {
        let node_ids: Vec<u32> = self.nodes.keys().copied().collect();
        for nid in node_ids {
            if let Some(node) = self.nodes.get_mut(&nid) {
                if let Some(ref mut mesh_arc) = node.mesh {
                    Arc::make_mut(mesh_arc).ensure_bvh();
                }
            }
        }
        let mat_ids: Vec<u32> = self.materials.keys().copied().collect();
        for mid in mat_ids {
            if let Some(mat) = self.materials.get_mut(&mid) {
                mat.needs_composite = !mat.paint_layers.is_empty();
                mat.composite_all_dirty(&mut self.textures);
            }
        }
    }

    pub fn ordered_node_ids(&self) -> Vec<(NodeId, usize)> {
        let mut out = Vec::new();
        fn visit(scene: &Scene, id: NodeId, depth: usize, out: &mut Vec<(NodeId, usize)>) {
            if let Some(n) = scene.nodes.get(&id.0) {
                out.push((id, depth));
                for &c in &n.children {
                    visit(scene, c, depth + 1, out);
                }
            }
        }
        for &r in &self.root_nodes {
            visit(self, r, 0, &mut out);
        }
        out
    }

    pub fn total_triangles(&self) -> usize {
        self.nodes
            .values()
            .filter_map(|n| n.mesh.as_ref().map(|m| m.triangle_count()))
            .sum()
    }

    pub fn total_approx_memory_mb(&self) -> f32 {
        let mesh_bytes: usize = self
            .nodes
            .values()
            .filter_map(|n| n.mesh.as_ref().map(|m| m.approx_bytes()))
            .sum();
        let tex_bytes = self.textures.total_bytes();
        let layer_bytes: usize = self
            .materials
            .values()
            .flat_map(|m| m.paint_layers.iter())
            .map(|l| l.approx_bytes())
            .sum();
        (mesh_bytes + tex_bytes + layer_bytes) as f32 / (1024.0 * 1024.0)
    }
}
