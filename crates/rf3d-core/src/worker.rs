use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use parking_lot::Mutex;

use crate::atlas::{bake_material_atlas, AtlasBakeResult};
use crate::io::export::{export_scene, ExportOptions};
use crate::io::import::{import_model_file, load_texture_from_path, ImportedScene};
use crate::io::project::{load_project, save_project};
use crate::material::{PaintChannel, TextureData};
use crate::mesh::MeshGeometry;
use crate::scene::{NodeId, Scene};
use crate::uv::{repack_uv_islands, unwrap_and_pack, AutoUnwrapConfig};

pub enum WorkerJob {
    ImportModel { path: PathBuf },
    ExportModel { path: PathBuf, scene: Box<Scene>, options: ExportOptions },
    LoadProject { path: PathBuf },
    SaveProject { path: PathBuf, scene: Box<Scene> },
    AutoUnwrapUv { node_id: NodeId, mesh: Arc<MeshGeometry>, config: AutoUnwrapConfig },
    RepackUv { node_id: NodeId, mesh: Arc<MeshGeometry>, padding: u32, resolution: u32 },
    BakeAtlas { scene: Box<Scene>, nodes: Vec<NodeId>, size: u32, padding: u32 },
    LoadTexture { material_id: u32, slot: TextureSlot, path: PathBuf },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureSlot {
    Albedo,
    Roughness,
    Metallic,
    Normal,
}

impl TextureSlot {
    pub fn channel(&self) -> Option<PaintChannel> {
        match self {
            Self::Albedo => Some(PaintChannel::Albedo),
            Self::Roughness => Some(PaintChannel::Roughness),
            Self::Metallic => Some(PaintChannel::Metallic),
            Self::Normal => None,
        }
    }
}

pub enum WorkerResult {
    ModelImported { name: String, imported: ImportedScene },
    ModelExported { path: PathBuf, summary: String },
    ProjectLoaded { path: PathBuf, scene: Box<Scene> },
    ProjectSaved { path: PathBuf, bytes: usize },
    UvUnwrapped { node_id: NodeId, mesh: MeshGeometry, message: String },
    AtlasBaked { result: Box<AtlasBakeResult> },
    TextureLoaded { material_id: u32, slot: TextureSlot, name: String, texture: TextureData },
    Error { job: String, message: String },
}

pub struct WorkerHandle {
    tx: Sender<WorkerJob>,
    rx: Receiver<WorkerResult>,
    pub busy: Arc<AtomicBool>,
    pub progress_pct: Arc<AtomicU32>,
    pub status_text: Arc<Mutex<String>>,
}

impl Default for WorkerHandle {
    fn default() -> Self {
        Self::spawn()
    }
}

impl WorkerHandle {
    pub fn spawn() -> Self {
        let (job_tx, job_rx) = mpsc::channel::<WorkerJob>();
        let (res_tx, res_rx) = mpsc::channel::<WorkerResult>();
        let busy = Arc::new(AtomicBool::new(false));
        let progress_pct = Arc::new(AtomicU32::new(0));
        let status_text = Arc::new(Mutex::new(String::new()));

        let busy_w = Arc::clone(&busy);
        let pct_w = Arc::clone(&progress_pct);
        let txt_w = Arc::clone(&status_text);

        thread::Builder::new()
            .name("rf3d-worker".to_string())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    busy_w.store(true, Ordering::Release);
                    pct_w.store(10, Ordering::Release);
                    let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run_job(job, &pct_w, &txt_w)
                    })) {
                        Ok(res) => res,
                        Err(payload) => {
                            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                                (*s).to_string()
                            } else if let Some(s) = payload.downcast_ref::<String>() {
                                s.clone()
                            } else {
                                "Unexpected error while processing file".to_string()
                            };
                            WorkerResult::Error {
                                job: "Task".to_string(),
                                message: msg,
                            }
                        }
                    };
                    pct_w.store(100, Ordering::Release);
                    busy_w.store(false, Ordering::Release);
                    if res_tx.send(result).is_err() {
                        break;
                    }
                }
            })
            .expect("Failed to spawn rf3d-worker thread");

        Self {
            tx: job_tx,
            rx: res_rx,
            busy,
            progress_pct,
            status_text,
        }
    }

    pub fn submit(&self, job: WorkerJob) {
        let _ = self.tx.send(job);
    }

    pub fn poll(&self) -> Option<WorkerResult> {
        self.rx.try_recv().ok()
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    pub fn status(&self) -> String {
        self.status_text.lock().clone()
    }
}

fn set_status(pct: &AtomicU32, txt: &Mutex<String>, p: u32, msg: &str) {
    pct.store(p, Ordering::Release);
    *txt.lock() = msg.to_string();
}

fn run_job(job: WorkerJob, pct: &AtomicU32, txt: &Mutex<String>) -> WorkerResult {
    match job {
        WorkerJob::ImportModel { path } => {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("model")
                .to_string();
            set_status(pct, txt, 20, &format!("Importing {name}..."));
            match import_model_file(&path) {
                Ok(imported) => {
                    set_status(pct, txt, 100, &format!("Imported {name}"));
                    WorkerResult::ModelImported { name, imported }
                }
                Err(e) => WorkerResult::Error {
                    job: format!("Import {name}"),
                    message: e,
                },
            }
        }
        WorkerJob::ExportModel {
            path,
            scene,
            options,
        } => {
            set_status(pct, txt, 25, "Baking paint layers & exporting...");
            match export_scene(&scene, &path, &options) {
                Ok(summary) => {
                    set_status(pct, txt, 100, &summary);
                    WorkerResult::ModelExported { path, summary }
                }
                Err(e) => WorkerResult::Error {
                    job: "Export".to_string(),
                    message: e,
                },
            }
        }
        WorkerJob::LoadProject { path } => {
            set_status(pct, txt, 25, "Opening .rf3d project...");
            match load_project(&path) {
                Ok(scene) => {
                    set_status(pct, txt, 100, "Project loaded");
                    WorkerResult::ProjectLoaded {
                        path,
                        scene: Box::new(scene),
                    }
                }
                Err(e) => WorkerResult::Error {
                    job: "Open Project".to_string(),
                    message: e,
                },
            }
        }
        WorkerJob::SaveProject { path, scene } => {
            set_status(pct, txt, 30, "Compressing & saving .rf3d...");
            match save_project(&scene, &path) {
                Ok(bytes) => {
                    set_status(
                        pct,
                        txt,
                        100,
                        &format!("Saved ({:.2} MB)", bytes as f32 / (1024.0 * 1024.0)),
                    );
                    WorkerResult::ProjectSaved { path, bytes }
                }
                Err(e) => WorkerResult::Error {
                    job: "Save Project".to_string(),
                    message: e,
                },
            }
        }
        WorkerJob::AutoUnwrapUv {
            node_id,
            mesh,
            config,
        } => {
            set_status(pct, txt, 20, "xatlas Auto Unwrap & Pack...");
            match unwrap_and_pack(&mesh, &config) {
                Ok(new_mesh) => {
                    let msg = format!(
                        "UV unwrapped ({} verts, {} tris)",
                        new_mesh.vertex_count(),
                        new_mesh.triangle_count()
                    );
                    set_status(pct, txt, 100, &msg);
                    WorkerResult::UvUnwrapped {
                        node_id,
                        mesh: new_mesh,
                        message: msg,
                    }
                }
                Err(e) => WorkerResult::Error {
                    job: "Auto Unwrap".to_string(),
                    message: e,
                },
            }
        }
        WorkerJob::RepackUv {
            node_id,
            mesh,
            padding,
            resolution,
        } => {
            set_status(pct, txt, 30, "Repacking UV islands...");
            match repack_uv_islands(&mesh, padding, resolution) {
                Ok(new_mesh) => WorkerResult::UvUnwrapped {
                    node_id,
                    mesh: new_mesh,
                    message: "UV islands repacked".to_string(),
                },
                Err(e) => WorkerResult::Error {
                    job: "Repack UVs".to_string(),
                    message: e,
                },
            }
        }
        WorkerJob::BakeAtlas {
            mut scene,
            nodes,
            size,
            padding,
        } => {
            set_status(pct, txt, 20, &format!("Baking {size}x{size} Texture Atlas..."));
            match bake_material_atlas(&mut scene, &nodes, size, padding) {
                Ok(result) => {
                    set_status(pct, txt, 100, "Unified atlas baked");
                    WorkerResult::AtlasBaked {
                        result: Box::new(result),
                    }
                }
                Err(e) => WorkerResult::Error {
                    job: "Bake Atlas".to_string(),
                    message: e,
                },
            }
        }
        WorkerJob::LoadTexture {
            material_id,
            slot,
            path,
        } => {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("texture")
                .to_string();
            let srgb = slot == TextureSlot::Albedo;
            set_status(pct, txt, 40, &format!("Loading {name}..."));
            match load_texture_from_path(&path, srgb) {
                Ok(texture) => {
                    set_status(pct, txt, 100, &format!("Loaded {name}"));
                    WorkerResult::TextureLoaded {
                        material_id,
                        slot,
                        name,
                        texture,
                    }
                }
                Err(e) => WorkerResult::Error {
                    job: format!("Load {name}"),
                    message: e,
                },
            }
        }
    }
}
