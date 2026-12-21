use std::ffi::c_void;
use std::ptr;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AtlasVertex {
    pub atlas_index: i32,
    pub chart_index: i32,
    pub uv: [f32; 2],
    pub xref: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AtlasChartInfo {
    pub atlas_index: u32,
    pub face_count: u32,
    pub material: u32,
}

#[repr(C)]
struct XatlasMeshDeclC {
    vertex_position_data: *const c_void,
    vertex_normal_data: *const c_void,
    vertex_uv_data: *const c_void,
    index_data: *const u32,
    face_ignore_data: *const bool,
    face_material_data: *const u32,
    vertex_count: u32,
    vertex_position_stride: u32,
    vertex_normal_stride: u32,
    vertex_uv_stride: u32,
    index_count: u32,
}

#[repr(C)]
struct XatlasUvMeshDeclC {
    vertex_uv_data: *const c_void,
    index_data: *const u32,
    face_material_data: *const u32,
    vertex_count: u32,
    vertex_stride: u32,
    index_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct XatlasChartOptionsC {
    max_chart_area: f32,
    max_boundary_length: f32,
    normal_deviation_weight: f32,
    roundness_weight: f32,
    straightness_weight: f32,
    normal_seam_weight: f32,
    texture_seam_weight: f32,
    max_cost: f32,
    max_iterations: u32,
    use_input_mesh_uvs: bool,
    fix_winding: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct XatlasPackOptionsC {
    max_chart_size: u32,
    padding: u32,
    texels_per_unit: f32,
    resolution: u32,
    bilinear: bool,
    block_align: bool,
    brute_force: bool,
    rotate_charts_to_axis: bool,
    rotate_charts: bool,
}

type ProgressFnC = extern "C" fn(category: i32, progress: i32, user_data: *mut c_void) -> bool;

extern "C" {
    fn xa_create() -> *mut c_void;
    fn xa_destroy(atlas: *mut c_void);
    fn xa_add_mesh(atlas: *mut c_void, decl: *const XatlasMeshDeclC, mesh_count_hint: u32) -> i32;
    fn xa_add_uv_mesh(atlas: *mut c_void, decl: *const XatlasUvMeshDeclC) -> i32;
    fn xa_generate(
        atlas: *mut c_void,
        chart_opts: *const XatlasChartOptionsC,
        pack_opts: *const XatlasPackOptionsC,
        progress_fn: Option<ProgressFnC>,
        user_data: *mut c_void,
    );
    fn xa_pack_only(
        atlas: *mut c_void,
        pack_opts: *const XatlasPackOptionsC,
        progress_fn: Option<ProgressFnC>,
        user_data: *mut c_void,
    );
    fn xa_atlas_width(atlas: *const c_void) -> u32;
    fn xa_atlas_height(atlas: *const c_void) -> u32;
    fn xa_atlas_count(atlas: *const c_void) -> u32;
    fn xa_chart_count(atlas: *const c_void) -> u32;
    fn xa_mesh_count(atlas: *const c_void) -> u32;
    fn xa_mesh_vertex_count(atlas: *const c_void, mesh_idx: u32) -> u32;
    fn xa_mesh_copy_vertices(atlas: *const c_void, mesh_idx: u32, out_buf: *mut AtlasVertex);
    fn xa_mesh_index_count(atlas: *const c_void, mesh_idx: u32) -> u32;
    fn xa_mesh_indices(atlas: *const c_void, mesh_idx: u32) -> *const u32;
    fn xa_mesh_chart_count(atlas: *const c_void, mesh_idx: u32) -> u32;
    fn xa_mesh_copy_charts(atlas: *const c_void, mesh_idx: u32, out_buf: *mut AtlasChartInfo);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressCategory {
    AddMesh,
    ComputeCharts,
    PackCharts,
    BuildOutputMeshes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddMeshError {
    Error,
    IndexOutOfRange,
    InvalidFaceVertexCount,
    InvalidIndexCount,
}

impl std::fmt::Display for AddMeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Error => write!(f, "xatlas unspecified mesh error"),
            Self::IndexOutOfRange => write!(f, "xatlas mesh index out of range"),
            Self::InvalidFaceVertexCount => write!(f, "xatlas invalid face vertex count"),
            Self::InvalidIndexCount => write!(f, "xatlas invalid index count"),
        }
    }
}

impl std::error::Error for AddMeshError {}

#[derive(Clone, Debug)]
pub struct MeshDecl<'a> {
    pub positions: &'a [[f32; 3]],
    pub normals: Option<&'a [[f32; 3]]>,
    pub uvs: Option<&'a [[f32; 2]]>,
    pub indices: &'a [u32],
    pub face_materials: Option<&'a [u32]>,
    pub face_ignore: Option<&'a [bool]>,
}

#[derive(Clone, Debug)]
pub struct UvMeshDecl<'a> {
    pub uvs: &'a [[f32; 2]],
    pub indices: &'a [u32],
    pub face_materials: Option<&'a [u32]>,
}

#[derive(Clone, Debug)]
pub struct ChartOptions {
    pub max_chart_area: f32,
    pub max_boundary_length: f32,
    pub normal_deviation_weight: f32,
    pub roundness_weight: f32,
    pub straightness_weight: f32,
    pub normal_seam_weight: f32,
    pub texture_seam_weight: f32,
    pub max_cost: f32,
    pub max_iterations: u32,
    pub use_input_mesh_uvs: bool,
    pub fix_winding: bool,
}

impl Default for ChartOptions {
    fn default() -> Self {
        Self {
            max_chart_area: 0.0,
            max_boundary_length: 0.0,
            normal_deviation_weight: 2.0,
            roundness_weight: 0.01,
            straightness_weight: 6.0,
            normal_seam_weight: 4.0,
            texture_seam_weight: 0.5,
            max_cost: 2.0,
            max_iterations: 1,
            use_input_mesh_uvs: false,
            fix_winding: false,
        }
    }
}

impl ChartOptions {
    fn to_c(&self) -> XatlasChartOptionsC {
        XatlasChartOptionsC {
            max_chart_area: self.max_chart_area,
            max_boundary_length: self.max_boundary_length,
            normal_deviation_weight: self.normal_deviation_weight,
            roundness_weight: self.roundness_weight,
            straightness_weight: self.straightness_weight,
            normal_seam_weight: self.normal_seam_weight,
            texture_seam_weight: self.texture_seam_weight,
            max_cost: self.max_cost,
            max_iterations: self.max_iterations,
            use_input_mesh_uvs: self.use_input_mesh_uvs,
            fix_winding: self.fix_winding,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PackOptions {
    pub max_chart_size: u32,
    pub padding: u32,
    pub texels_per_unit: f32,
    pub resolution: u32,
    pub bilinear: bool,
    pub block_align: bool,
    pub brute_force: bool,
    pub rotate_charts_to_axis: bool,
    pub rotate_charts: bool,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self {
            max_chart_size: 0,
            padding: 4,
            texels_per_unit: 0.0,
            resolution: 1024,
            bilinear: true,
            block_align: false,
            brute_force: false,
            rotate_charts_to_axis: true,
            rotate_charts: true,
        }
    }
}

impl PackOptions {
    fn to_c(&self) -> XatlasPackOptionsC {
        XatlasPackOptionsC {
            max_chart_size: self.max_chart_size,
            padding: self.padding,
            texels_per_unit: self.texels_per_unit,
            resolution: self.resolution,
            bilinear: self.bilinear,
            block_align: self.block_align,
            brute_force: self.brute_force,
            rotate_charts_to_axis: self.rotate_charts_to_axis,
            rotate_charts: self.rotate_charts,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AtlasMesh {
    pub vertices: Vec<AtlasVertex>,
    pub indices: Vec<u32>,
    pub charts: Vec<AtlasChartInfo>,
}

pub struct Xatlas {
    ptr: *mut c_void,
}

// xatlas::Atlas is completely self-contained and safe to move across threads
// when not accessed concurrently.
unsafe impl Send for Xatlas {}

impl Default for Xatlas {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Xatlas {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { xa_destroy(self.ptr) };
            self.ptr = ptr::null_mut();
        }
    }
}

extern "C" fn progress_trampoline(category: i32, progress: i32, user_data: *mut c_void) -> bool {
    if user_data.is_null() {
        return true;
    }
    let cat = match category {
        0 => ProgressCategory::AddMesh,
        1 => ProgressCategory::ComputeCharts,
        2 => ProgressCategory::PackCharts,
        _ => ProgressCategory::BuildOutputMeshes,
    };
    let cb = unsafe { &mut *(user_data as *mut &mut dyn FnMut(ProgressCategory, i32) -> bool) };
    cb(cat, progress)
}

impl Xatlas {
    pub fn new() -> Self {
        let ptr = unsafe { xa_create() };
        assert!(!ptr.is_null(), "xatlas::Create returned null");
        Self { ptr }
    }

    pub fn add_mesh(&mut self, decl: &MeshDecl<'_>, mesh_count_hint: u32) -> Result<(), AddMeshError> {
        let face_count = decl.indices.len() / 3;
        let face_mat_ptr = match decl.face_materials {
            Some(m) if m.len() == face_count => m.as_ptr(),
            _ => ptr::null(),
        };
        let face_ign_ptr = match decl.face_ignore {
            Some(f) if f.len() == face_count => f.as_ptr(),
            _ => ptr::null(),
        };
        let c_decl = XatlasMeshDeclC {
            vertex_position_data: decl.positions.as_ptr() as *const c_void,
            vertex_normal_data: decl
                .normals
                .map(|n| n.as_ptr() as *const c_void)
                .unwrap_or(ptr::null()),
            vertex_uv_data: decl
                .uvs
                .map(|u| u.as_ptr() as *const c_void)
                .unwrap_or(ptr::null()),
            index_data: decl.indices.as_ptr(),
            face_ignore_data: face_ign_ptr,
            face_material_data: face_mat_ptr,
            vertex_count: decl.positions.len() as u32,
            vertex_position_stride: std::mem::size_of::<[f32; 3]>() as u32,
            vertex_normal_stride: if decl.normals.is_some() {
                std::mem::size_of::<[f32; 3]>() as u32
            } else {
                0
            },
            vertex_uv_stride: if decl.uvs.is_some() {
                std::mem::size_of::<[f32; 2]>() as u32
            } else {
                0
            },
            index_count: decl.indices.len() as u32,
        };
        let code = unsafe { xa_add_mesh(self.ptr, &c_decl, mesh_count_hint) };
        match code {
            0 => Ok(()),
            2 => Err(AddMeshError::IndexOutOfRange),
            3 => Err(AddMeshError::InvalidFaceVertexCount),
            4 => Err(AddMeshError::InvalidIndexCount),
            _ => Err(AddMeshError::Error),
        }
    }

    pub fn add_uv_mesh(&mut self, decl: &UvMeshDecl<'_>) -> Result<(), AddMeshError> {
        let face_count = decl.indices.len() / 3;
        let face_mat_ptr = match decl.face_materials {
            Some(m) if m.len() == face_count => m.as_ptr(),
            _ => ptr::null(),
        };
        let c_decl = XatlasUvMeshDeclC {
            vertex_uv_data: decl.uvs.as_ptr() as *const c_void,
            index_data: decl.indices.as_ptr(),
            face_material_data: face_mat_ptr,
            vertex_count: decl.uvs.len() as u32,
            vertex_stride: std::mem::size_of::<[f32; 2]>() as u32,
            index_count: decl.indices.len() as u32,
        };
        let code = unsafe { xa_add_uv_mesh(self.ptr, &c_decl) };
        match code {
            0 => Ok(()),
            2 => Err(AddMeshError::IndexOutOfRange),
            3 => Err(AddMeshError::InvalidFaceVertexCount),
            4 => Err(AddMeshError::InvalidIndexCount),
            _ => Err(AddMeshError::Error),
        }
    }

    pub fn generate(&mut self, chart_opts: &ChartOptions, pack_opts: &PackOptions) {
        let co = chart_opts.to_c();
        let po = pack_opts.to_c();
        unsafe { xa_generate(self.ptr, &co, &po, None, ptr::null_mut()) };
    }

    pub fn generate_with_progress<F>(
        &mut self,
        chart_opts: &ChartOptions,
        pack_opts: &PackOptions,
        mut progress: F,
    ) where
        F: FnMut(ProgressCategory, i32) -> bool,
    {
        let co = chart_opts.to_c();
        let po = pack_opts.to_c();
        let mut trait_obj: &mut dyn FnMut(ProgressCategory, i32) -> bool = &mut progress;
        let ud = &mut trait_obj as *mut &mut dyn FnMut(ProgressCategory, i32) -> bool as *mut c_void;
        unsafe { xa_generate(self.ptr, &co, &po, Some(progress_trampoline), ud) };
    }

    pub fn pack_charts(&mut self, pack_opts: &PackOptions) {
        let po = pack_opts.to_c();
        unsafe { xa_pack_only(self.ptr, &po, None, ptr::null_mut()) };
    }

    pub fn width(&self) -> u32 {
        unsafe { xa_atlas_width(self.ptr) }
    }

    pub fn height(&self) -> u32 {
        unsafe { xa_atlas_height(self.ptr) }
    }

    pub fn atlas_count(&self) -> u32 {
        unsafe { xa_atlas_count(self.ptr) }
    }

    pub fn chart_count(&self) -> u32 {
        unsafe { xa_chart_count(self.ptr) }
    }

    pub fn meshes(&self) -> Vec<AtlasMesh> {
        let mesh_count = unsafe { xa_mesh_count(self.ptr) };
        let mut out = Vec::with_capacity(mesh_count as usize);
        for i in 0..mesh_count {
            let v_count = unsafe { xa_mesh_vertex_count(self.ptr, i) } as usize;
            let mut vertices = vec![AtlasVertex::default(); v_count];
            if v_count > 0 {
                unsafe { xa_mesh_copy_vertices(self.ptr, i, vertices.as_mut_ptr()) };
            }
            let i_count = unsafe { xa_mesh_index_count(self.ptr, i) } as usize;
            let indices = if i_count > 0 {
                let ptr = unsafe { xa_mesh_indices(self.ptr, i) };
                unsafe { std::slice::from_raw_parts(ptr, i_count) }.to_vec()
            } else {
                Vec::new()
            };
            let c_count = unsafe { xa_mesh_chart_count(self.ptr, i) } as usize;
            let mut charts = vec![AtlasChartInfo::default(); c_count];
            if c_count > 0 {
                unsafe { xa_mesh_copy_charts(self.ptr, i, charts.as_mut_ptr()) };
            }
            out.push(AtlasMesh {
                vertices,
                indices,
                charts,
            });
        }
        out
    }

    /// Normalize raw xatlas pixel-space UVs into `[0, 1]`.
    pub fn normalize_uv(&self, uv: [f32; 2]) -> [f32; 2] {
        let w = self.width().max(1) as f32;
        let h = self.height().max(1) as f32;
        [
            (uv[0] / w).clamp(0.0, 1.0),
            (uv[1] / h).clamp(0.0, 1.0),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwrap_cube() {
        let positions: [[f32; 3]; 8] = [
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
        ];
        let indices: [u32; 36] = [
            0, 1, 2, 0, 2, 3, 1, 5, 6, 1, 6, 2, 5, 4, 7, 5, 7, 6,
            4, 0, 3, 4, 3, 7, 3, 2, 6, 3, 6, 7, 4, 5, 1, 4, 1, 0,
        ];
        let mut atlas = Xatlas::new();
        atlas
            .add_mesh(
                &MeshDecl {
                    positions: &positions,
                    normals: None,
                    uvs: None,
                    indices: &indices,
                    face_materials: None,
                    face_ignore: None,
                },
                1,
            )
            .expect("add_mesh failed");
        atlas.generate(
            &ChartOptions::default(),
            &PackOptions {
                padding: 4,
                resolution: 256,
                ..Default::default()
            },
        );
        assert!(atlas.width() > 0 && atlas.height() > 0);
        let meshes = atlas.meshes();
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].indices.len(), 36);
        assert!(meshes[0].vertices.len() >= 8);
    }
}
