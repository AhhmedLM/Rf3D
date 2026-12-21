pub mod atlas;
pub mod history;
pub mod input;
pub mod io;
pub mod material;
pub mod math;
pub mod mesh;
pub mod paint;
pub mod scene;
pub mod uv;
pub mod worker;

pub use atlas::{bake_material_atlas, AtlasBakeResult};
pub use history::{HistoryManager, UndoCommand};
pub use input::{CanvasAction, InputRouter, PointerAction, RawPointerEvent, ToolType};
pub use io::export::{export_scene, AxisPreset, ExportFormat, ExportOptions};
pub use io::import::{import_model_file, load_texture_from_path, ImportedScene, ImportedTexSlot};
pub use io::project::{load_project, save_project};
pub use material::{dilate_uv_seams, PaintChannel, PaintLayer, PbrMaterial, TextureData, TextureId, TextureStore, UvCoverageMask};
pub use math::{Aabb, MeshBvh, Ray, RayHit, Transform, Vertex};
pub use mesh::{
    assign_faces_to_group, compute_smooth_normals, compute_tangents, grow_face_selection,
    sanitize_mesh, select_faces_by_group, select_linked_faces, shrink_face_selection, FaceGroup,
    MeshGeometry, UvBackup,
};
pub use paint::{BrushSettings, BrushTool, PaintEngine, PaintStrokeDelta};
pub use scene::{Camera, LightSettings, NodeId, Scene, SceneNode, SnapAxis, SnapSettings, ViewportMode};
pub use uv::{
    detect_uv_islands, pick_uv_island, repack_uv_islands, restore_original_uvs,
    transform_uv_islands, unwrap_and_pack, AutoUnwrapConfig, UvIsland,
};
pub use worker::{TextureSlot, WorkerHandle, WorkerJob, WorkerResult};
