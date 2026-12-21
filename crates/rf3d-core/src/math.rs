use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Local transform stored as TRS (translation, quaternion rotation, scale).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl Transform {
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation.normalize(), self.position)
    }

    pub fn from_matrix(m: Mat4) -> Self {
        let (scale, rotation, position) = m.to_scale_rotation_translation();
        Self {
            position,
            rotation: rotation.normalize(),
            scale,
        }
    }

    pub fn euler_degrees(&self) -> Vec3 {
        let (y, x, z) = self.rotation.normalize().to_euler(glam::EulerRot::YXZ);
        Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
    }

    pub fn set_euler_degrees(&mut self, deg: Vec3) {
        self.rotation = Quat::from_euler(
            glam::EulerRot::YXZ,
            deg.y.to_radians(),
            deg.x.to_radians(),
            deg.z.to_radians(),
        )
        .normalize();
    }
}

/// Axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn empty() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    pub fn from_points<I: IntoIterator<Item = Vec3>>(pts: I) -> Self {
        let mut b = Self::empty();
        for p in pts {
            b.expand_point(p);
        }
        b
    }

    pub fn is_valid(&self) -> bool {
        self.min.x <= self.max.x && self.min.y <= self.max.y && self.min.z <= self.max.z
    }

    pub fn expand_point(&mut self, p: Vec3) {
        if p.is_finite() {
            self.min = self.min.min(p);
            self.max = self.max.max(p);
        }
    }

    pub fn expand_aabb(&mut self, other: &Aabb) {
        if other.is_valid() {
            self.min = self.min.min(other.min);
            self.max = self.max.max(other.max);
        }
    }

    pub fn center(&self) -> Vec3 {
        if self.is_valid() {
            (self.min + self.max) * 0.5
        } else {
            Vec3::ZERO
        }
    }

    pub fn size(&self) -> Vec3 {
        if self.is_valid() {
            (self.max - self.min).max(Vec3::ZERO)
        } else {
            Vec3::ZERO
        }
    }

    pub fn radius(&self) -> f32 {
        (self.size() * 0.5).length()
    }

    pub fn transform(&self, m: Mat4) -> Aabb {
        if !self.is_valid() {
            return *self;
        }
        let mut out = Aabb::empty();
        for xi in 0..2 {
            for yi in 0..2 {
                for zi in 0..2 {
                    let p = Vec3::new(
                        if xi == 0 { self.min.x } else { self.max.x },
                        if yi == 0 { self.min.y } else { self.max.y },
                        if zi == 0 { self.min.z } else { self.max.z },
                    );
                    out.expand_point(m.transform_point3(p));
                }
            }
        }
        out
    }

    pub fn intersect_ray(&self, ray: &Ray, max_t: f32) -> Option<f32> {
        let mut tmin = 0.0_f32;
        let mut tmax = max_t;
        for axis in 0..3 {
            let o = ray.origin[axis];
            let d = ray.dir[axis];
            if d.abs() < 1e-8 {
                if o < self.min[axis] || o > self.max[axis] {
                    return None;
                }
            } else {
                let inv_d = 1.0 / d;
                let mut t0 = (self.min[axis] - o) * inv_d;
                let mut t1 = (self.max[axis] - o) * inv_d;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                tmin = tmin.max(t0);
                tmax = tmax.min(t1);
                if tmin > tmax {
                    return None;
                }
            }
        }
        Some(tmin)
    }

    pub fn longest_axis(&self) -> usize {
        let s = self.size();
        if s.x >= s.y && s.x >= s.z {
            0
        } else if s.y >= s.z {
            1
        } else {
            2
        }
    }
}

/// 3D ray with normalized direction.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl Ray {
    pub fn new(origin: Vec3, dir: Vec3) -> Self {
        Self {
            origin,
            dir: dir.normalize_or_zero(),
        }
    }

    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }

    pub fn transform(&self, inv_mat: Mat4) -> Ray {
        let o = inv_mat.transform_point3(self.origin);
        let d = (inv_mat * Vec4::from((self.dir, 0.0))).truncate();
        Ray { origin: o, dir: d }
    }
}

/// Hit record returned by Möller–Trumbore ray-triangle intersection and BVH queries.
#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub triangle_index: u32,
    pub t: f32,
    /// Barycentric coordinates `(u, v, w)` where `p = u*v0 + v*v1 + w*v2`.
    pub bary: [f32; 3],
}

/// Möller–Trumbore ray-triangle intersection (double-sided for messy AI meshes).
#[inline]
pub fn intersect_ray_triangle(ray: &Ray, v0: Vec3, v1: Vec3, v2: Vec3, max_t: f32) -> Option<(f32, [f32; 3])> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let h = ray.dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-8 {
        return None;
    }
    let f = 1.0 / a;
    let s = ray.origin - v0;
    let v = f * s.dot(h);
    if !(0.0..=1.0).contains(&v) {
        return None;
    }
    let q = s.cross(e1);
    let w = f * ray.dir.dot(q);
    if w < 0.0 || v + w > 1.0 {
        return None;
    }
    let t = f * e2.dot(q);
    if t > 1e-5 && t < max_t {
        let u = 1.0 - v - w;
        Some((t, [u, v, w]))
    } else {
        None
    }
}

/// Distance from a ray to a 3D line segment (for gizmo picking).
pub fn ray_segment_distance(ray: &Ray, a: Vec3, b: Vec3) -> (f32, f32, f32) {
    let u = ray.dir;
    let v = b - a;
    let w = ray.origin - a;
    let aa = u.dot(u);
    let bb = u.dot(v);
    let cc = v.dot(v);
    let dd = u.dot(w);
    let ee = v.dot(w);
    let denom = aa * cc - bb * bb;
    let (sc, tc) = if denom < 1e-7 {
        (0.0, (ee / cc.max(1e-7)).clamp(0.0, 1.0))
    } else {
        let t = ((aa * ee - bb * dd) / denom).clamp(0.0, 1.0);
        let s = ((t * bb - dd) / aa.max(1e-7)).max(0.0);
        (s, t)
    };
    let p_ray = ray.origin + u * sc;
    let p_seg = a + v * tc;
    ((p_ray - p_seg).length(), sc, tc)
}

#[derive(Clone, Copy, Debug)]
struct BvhNode {
    bounds: Aabb,
    /// For internal nodes: left child index (right is left + 1).
    /// For leaf nodes: first triangle offset in `tri_indices`.
    first: u32,
    /// 0 => internal node; >0 => leaf triangle count.
    count: u32,
}

/// Flat-array midpoint BVH over mesh triangles for sub-millisecond picking and S Pen 3D painting.
#[derive(Clone, Debug)]
pub struct MeshBvh {
    nodes: Vec<BvhNode>,
    tri_indices: Vec<u32>,
}

impl MeshBvh {
    pub fn build(positions: &[[f32; 3]], indices: &[u32]) -> Self {
        let tri_count = indices.len() / 3;
        if tri_count == 0 {
            return Self {
                nodes: Vec::new(),
                tri_indices: Vec::new(),
            };
        }
        let mut tri_indices: Vec<u32> = (0..tri_count as u32).collect();
        let mut tri_bounds = Vec::with_capacity(tri_count);
        let mut tri_centroids = Vec::with_capacity(tri_count);
        for t in 0..tri_count {
            let p0 = Vec3::from(positions[indices[t * 3] as usize]);
            let p1 = Vec3::from(positions[indices[t * 3 + 1] as usize]);
            let p2 = Vec3::from(positions[indices[t * 3 + 2] as usize]);
            let mut b = Aabb::empty();
            b.expand_point(p0);
            b.expand_point(p1);
            b.expand_point(p2);
            tri_bounds.push(b);
            tri_centroids.push((p0 + p1 + p2) * (1.0 / 3.0));
        }

        let mut nodes = Vec::with_capacity(tri_count * 2);
        nodes.push(BvhNode {
            bounds: Aabb::empty(),
            first: 0,
            count: tri_count as u32,
        });

        let mut stack = vec![0usize];
        while let Some(node_idx) = stack.pop() {
            let first = nodes[node_idx].first as usize;
            let count = nodes[node_idx].count as usize;
            let mut bounds = Aabb::empty();
            let mut cent_bounds = Aabb::empty();
            for i in first..first + count {
                let tid = tri_indices[i] as usize;
                bounds.expand_aabb(&tri_bounds[tid]);
                cent_bounds.expand_point(tri_centroids[tid]);
            }
            nodes[node_idx].bounds = bounds;

            if count <= 4 {
                continue;
            }
            let axis = cent_bounds.longest_axis();
            let split = 0.5 * (cent_bounds.min[axis] + cent_bounds.max[axis]);
            if (cent_bounds.max[axis] - cent_bounds.min[axis]).abs() < 1e-6 {
                continue;
            }

            let mut mid = first;
            for i in first..first + count {
                let tid = tri_indices[i] as usize;
                if tri_centroids[tid][axis] < split {
                    tri_indices.swap(i, mid);
                    mid += 1;
                }
            }
            if mid == first || mid == first + count {
                mid = first + count / 2;
            }

            let left_idx = nodes.len();
            nodes.push(BvhNode {
                bounds: Aabb::empty(),
                first: first as u32,
                count: (mid - first) as u32,
            });
            nodes.push(BvhNode {
                bounds: Aabb::empty(),
                first: mid as u32,
                count: (first + count - mid) as u32,
            });
            nodes[node_idx].first = left_idx as u32;
            nodes[node_idx].count = 0;

            stack.push(left_idx + 1);
            stack.push(left_idx);
        }

        Self { nodes, tri_indices }
    }

    pub fn raycast(&self, ray: &Ray, positions: &[[f32; 3]], indices: &[u32]) -> Option<RayHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best: Option<RayHit> = None;
        let mut max_t = f32::INFINITY;
        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp]];
            if n.bounds.intersect_ray(ray, max_t).is_none() {
                continue;
            }
            if n.count > 0 {
                let start = n.first as usize;
                let end = start + n.count as usize;
                for i in start..end {
                    let tid = self.tri_indices[i];
                    let base = tid as usize * 3;
                    let p0 = Vec3::from(positions[indices[base] as usize]);
                    let p1 = Vec3::from(positions[indices[base + 1] as usize]);
                    let p2 = Vec3::from(positions[indices[base + 2] as usize]);
                    if let Some((t, bary)) = intersect_ray_triangle(ray, p0, p1, p2, max_t) {
                        max_t = t;
                        best = Some(RayHit {
                            triangle_index: tid,
                            t,
                            bary,
                        });
                    }
                }
            } else if sp + 2 <= stack.len() {
                let left = n.first as usize;
                let right = left + 1;
                let dl = self.nodes[left].bounds.intersect_ray(ray, max_t);
                let dr = self.nodes[right].bounds.intersect_ray(ray, max_t);
                match (dl, dr) {
                    (Some(tl), Some(tr)) => {
                        if tl < tr {
                            stack[sp] = right;
                            stack[sp + 1] = left;
                        } else {
                            stack[sp] = left;
                            stack[sp + 1] = right;
                        }
                        sp += 2;
                    }
                    (Some(_), None) => {
                        stack[sp] = left;
                        sp += 1;
                    }
                    (None, Some(_)) => {
                        stack[sp] = right;
                        sp += 1;
                    }
                    (None, None) => {}
                }
            }
        }
        best
    }

    pub fn query_sphere(&self, center: Vec3, radius: f32, positions: &[[f32; 3]], indices: &[u32], out: &mut Vec<u32>) {
        if self.nodes.is_empty() {
            return;
        }
        let r2 = radius * radius;
        let query = Aabb {
            min: center - Vec3::splat(radius),
            max: center + Vec3::splat(radius),
        };
        let mut stack = vec![0usize];
        while let Some(idx) = stack.pop() {
            let n = &self.nodes[idx];
            if n.bounds.max.x < query.min.x
                || n.bounds.min.x > query.max.x
                || n.bounds.max.y < query.min.y
                || n.bounds.min.y > query.max.y
                || n.bounds.max.z < query.min.z
                || n.bounds.min.z > query.max.z
            {
                continue;
            }
            if n.count > 0 {
                let start = n.first as usize;
                for i in start..start + n.count as usize {
                    let tid = self.tri_indices[i];
                    let base = tid as usize * 3;
                    let p0 = Vec3::from(positions[indices[base] as usize]);
                    let p1 = Vec3::from(positions[indices[base + 1] as usize]);
                    let p2 = Vec3::from(positions[indices[base + 2] as usize]);
                    let c = (p0 + p1 + p2) * (1.0 / 3.0);
                    if c.distance_squared(center) <= r2
                        || p0.distance_squared(center) <= r2
                        || p1.distance_squared(center) <= r2
                        || p2.distance_squared(center) <= r2
                    {
                        out.push(tid);
                    }
                }
            } else {
                stack.push(n.first as usize);
                stack.push(n.first as usize + 1);
            }
        }
    }
}

/// GPU-ready packed vertex (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable, Serialize, Deserialize)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
}
