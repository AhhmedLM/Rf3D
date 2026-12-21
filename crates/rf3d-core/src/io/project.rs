use std::fs;
use std::io::Write;
use std::path::Path;

use crate::scene::Scene;

const MAGIC: &[u8; 4] = b"RF3D";
const VERSION: u32 = 1;
const FLAG_LZ4: u32 = 1;

/// Saves the complete Rf3D project (separate parts, hierarchy, transforms, face groups,
/// UV maps + backups, PBR materials, textures, paint layers/masks, camera & lighting)
/// as an LZ4-compressed binary `.rf3d` file.
pub fn save_project(scene: &Scene, path: &Path) -> Result<usize, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create directory: {e}"))?;
        }
    }
    let raw = bincode::serialize(scene).map_err(|e| format!("Project serialize error: {e}"))?;
    let compressed = lz4_flex::compress_prepend_size(&raw);

    let mut out = Vec::with_capacity(20 + compressed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&FLAG_LZ4.to_le_bytes());
    out.extend_from_slice(&(raw.len() as u64).to_le_bytes());
    out.extend_from_slice(&compressed);

    let mut f = fs::File::create(path).map_err(|e| format!("Cannot create file: {e}"))?;
    f.write_all(&out).map_err(|e| format!("Write error: {e}"))?;
    Ok(out.len())
}

/// Loads a `.rf3d` project file and restores runtime caches (BVHs + composited paint stacks).
pub fn load_project(path: &Path) -> Result<Scene, String> {
    let bytes = fs::read(path).map_err(|e| format!("Cannot read project: {e}"))?;
    if bytes.len() < 20 {
        return Err("Corrupt .rf3d file (too short)".to_string());
    }
    if &bytes[0..4] != MAGIC {
        return Err("Not a valid .rf3d project file".to_string());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != VERSION {
        return Err(format!("Unsupported .rf3d version: {version}"));
    }
    let flags = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let payload = &bytes[20..];

    let raw = if flags & FLAG_LZ4 != 0 {
        lz4_flex::decompress_size_prepended(payload)
            .map_err(|e| format!("LZ4 decompression error: {e}"))?
    } else {
        payload.to_vec()
    };

    let mut scene: Scene =
        bincode::deserialize(&raw).map_err(|e| format!("Project deserialize error: {e}"))?;
    scene.rebuild_runtime_caches();
    Ok(scene)
}
