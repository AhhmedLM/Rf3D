# Rf3D

**Rf3D** is a native Rust Android (`arm64-v8a`) application for assembling AI-generated 3D assets (TRELLIS, Hunyuan3D, etc.), repairing UVs with **`xatlas-rs`**, editing PBR materials, baking multi-material texture atlases, and painting directly on 3D meshes and 2D UV maps with **S Pen** pressure support.

Built specifically for **Samsung Galaxy Tab S10 Lite** (`SM-X400`, Exynos 1380 / Mali-G68, 6GB RAM, S Pen, Android 17).

---

## Features (v0.1.0 MVP)

- **Scene Assembly & Hierarchy**
  - Multi-part import (`.glb`, `.gltf`, `.obj`/`.mtl`) with messy AI mesh sanitization (missing/zero normals, tangents, NaN/Inf vertices, degenerate faces, missing/overlapping UV detection).
  - Outliner with Parent/Child reparenting (cycle-safe, preserves world transform), visibility toggles, inline rename, duplicate (zero-copy `Arc<MeshGeometry>`), and delete.
  - Interactive 3D Transform Gizmo (`Move`, `Rotate`, `Scale`), **Ground to Y=0**, grid snap, bounds-to-part snap, and camera Focus.
- **UV Repair & 2D UV Split View**
  - Auto Unwrap & Pack via Android-NDK-compiled **`xatlas-rs`** (`c++_static`, no `libc++_shared.so` dependency) with configurable padding, resolution, chart rotation, and FaceGroup seam respect.
  - Lossless **Original UV Backup & Restore**.
  - Resizable **2D UV Split View** with textured background, UV wireframe, island selection, Move/Rotate/Scale transforms, and island repacking.
- **Face Selection & Multi-Material Texture Atlas**
  - Single, 3D Sphere Brush, and Linked Flood-Fill face selection (plus All / Invert / Grow / Shrink / Clear).
  - Named Face/Material Groups with material assignment.
  - One-click **Merge Materials to Unified Texture Atlas** baking `Albedo`, `Roughness`, `Metallic`, and `Normal` maps with UV seam dilation padding.
- **PBR Materials**
  - Full `Albedo`, `Roughness`, `Metallic`, and `Normal` map slots & scalar sliders, plus `UV Tiling` (`Scale U/V`, `Offset U/V`).
- **S Pen Direct Painting (3D & 2D UV)**
  - Pressure-sensitive Brush, Eraser (also triggered by stylus eraser tip), and Eyedropper targeting `Albedo`, `Roughness`, or `Metallic`.
  - Non-destructive **Paint Layers & Masks** stack that preserves base textures.
  - **UV Seam Bleeding / Dilation** to prevent visible cracks across chart borders.
  - Partial GPU sub-rectangle uploads (`dirty_rect`) and compact rectangle-delta Undo/Redo (capped at 50 entries / 128 MB).
- **Tablet Input Separation & Palm Rejection**
  - Strict separation via Android `MotionEvent.getToolType()`:
    - `TOOL_TYPE_STYLUS` / `TOOL_TYPE_ERASER`: Select, Gizmo, Face Select, UV Island Edit, Paint.
    - `TOOL_TYPE_FINGER` (2 fingers): Orbit / Pinch Zoom (or Pan via HUD toggle; 3 fingers: Pan). Single finger on canvas never edits the scene.
    - Palm Rejection during active stylus, hover, 300ms post-stroke cooldown, and large `touchMajor`.
- **Rendering & Storage**
  - `wgpu 24.0.5` preferring **Vulkan** with **GLES** fallback; 16KB ELF page alignment (`-Wl,-z,max-page-size=16384`) for Android 15/16/17.
  - **Material Preview** (default lightweight studio HDRI/IBL) and **Full Preview** (single controllable directional light).
  - Dark, distraction-free English-only `egui` UI designed for landscape and split-screen.
  - High-efficiency LZ4-compressed binary **`.rf3d`** project format.
  - External Storage file browser (`MANAGE_EXTERNAL_STORAGE` / All Files Access) + Android System Picker (**SAF**).
  - Flexible export: `.glb` (embedded PNGs + packed metallicRoughness), `.gltf` + `.bin` + separate maps, `.obj` + `.mtl` + maps, with Scale, Axis (`glTF Y-Up`, `Unity Y-Up`, `Blender Z-Up`), Merge/Separate Parts, and **Unity-Ready Preset**.

### Intentionally Excluded
Sculpting, manual retopology, rigging, animation, complex shader node graphs, and raytracing.

---

## Pinned Compatible Stack
| Crate | Version |
| --- | --- |
| `wgpu` | `=24.0.5` |
| `egui` / `egui-wgpu` / `egui-winit` | `=0.31.1` |
| `winit` | `=0.30.13` |
| `android-activity` | `=0.6.2` (`game-activity`, matches `androidx.games:games-activity:4.4.0`) |
| `ndk` | `=0.9.0` |
| `jni` | `=0.22.4` |
| `xatlas-rs` | workspace crate (jpcy/xatlas C ABI shim, NDK `c++_static`) |

---

## Installation (Galaxy Tab S10 Lite / Android 17)
1. Download `Rf3D-v0.1.0-arm64-v8a.apk` from [Releases](https://github.com/AhhmedLM/Rf3D/releases).
2. Install the APK on your `arm64-v8a` tablet.
3. Optional (recommended for unrestricted folder browsing): open **File → Open/Import → Grant All Files Access** to allow reading/saving `.rf3d`, `.glb`, `.gltf`, and `.obj` in any external storage folder. You can also use **System Picker (SAF)** without All Files Access.

---

## Building from Source
```bash
# Host unit & integration tests (xatlas-rs + rf3d-core)
cargo test -p xatlas-rs -p rf3d-core

# Android arm64-v8a Release APK (requires Android SDK 35, NDK r28, cargo-ndk, Gradle 8.8+)
chmod +x scripts/build_android.sh
./scripts/build_android.sh
```
The signed APK will be written to `dist/Rf3D-v0.1.0-arm64-v8a.apk`.

---

## License
MIT License — see [LICENSE](LICENSE).
